use anyhow::{Result, ensure};
#[cfg(not(target_os = "macos"))]
use enigo::{Direction, Enigo, Key, Keyboard};
use std::path::Path;

#[cfg(any(not(target_os = "macos"), test))]
#[path = "source_icons.rs"]
mod source_icons;

#[cfg(target_os = "windows")]
#[path = "windows_metadata.rs"]
mod windows_metadata;
#[cfg(any(target_os = "windows", test))]
#[path = "windows_sources.rs"]
pub(crate) mod windows_sources;

#[cfg(not(target_os = "windows"))]
pub use foreground as capture_target;

#[derive(Clone)]
pub struct Target {
    pub id: u64,
    #[cfg(not(target_os = "macos"))]
    pid: u32,
    pub source: Option<String>,
    pub source_id: Option<String>,
}

pub fn wayland() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|session| session == "wayland"))
}

#[cfg(target_os = "macos")]
pub fn clipboard_version() -> Option<u64> {
    use objc2_app_kit::NSPasteboard;
    u64::try_from(NSPasteboard::generalPasteboard().changeCount()).ok()
}

#[cfg(target_os = "windows")]
pub fn clipboard_version() -> Option<u64> {
    use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
    // This call takes no pointers and returns zero if the clipboard is inaccessible.
    let version = unsafe { GetClipboardSequenceNumber() };
    (version != 0).then_some(u64::from(version))
}

#[cfg(target_os = "linux")]
pub fn clipboard_version() -> Option<u64> {
    None
}

#[cfg(target_os = "macos")]
pub fn is_own_foreground() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .is_some_and(|app| app.processIdentifier() as u32 == std::process::id())
}

#[cfg(target_os = "macos")]
pub fn foreground() -> Option<Target> {
    use objc2_app_kit::NSWorkspace;
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let id = app.processIdentifier() as u32;
    if id == 0 || id == std::process::id() {
        return None;
    }
    Some(Target {
        id: u64::from(id),
        source_id: app.bundleIdentifier().map(|value| value.to_string()),
        source: app
            .localizedName()
            .or_else(|| app.bundleIdentifier())
            .map(|name| name.to_string()),
    })
}

#[cfg(target_os = "windows")]
fn window_process(window: windows_sys::Win32::Foundation::HWND) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0;
    // SAFETY: Windows validates the HWND and writes one DWORD into pid.
    if !window.is_null() {
        unsafe {
            GetWindowThreadProcessId(window, &mut pid);
        }
    }
    (pid != 0).then_some(pid)
}

#[cfg(target_os = "windows")]
pub fn is_own_foreground() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    // SAFETY: This borrowed HWND is only used to query its owning process.
    window_process(unsafe { GetForegroundWindow() }) == Some(std::process::id())
}

#[cfg(target_os = "windows")]
pub fn foreground() -> Option<Target> {
    windows_foreground(false)
}

// Do not read version metadata on the foreground polling or paste paths.
#[cfg(target_os = "windows")]
pub fn capture_target() -> Option<Target> {
    windows_foreground(true)
}

#[cfg(target_os = "windows")]
fn windows_foreground(capturing: bool) -> Option<Target> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow},
    };
    // SAFETY: The OS owns this window. No handle is accepted from a client.
    let window = unsafe { GetForegroundWindow() };
    let pid = window_process(window).filter(|pid| *pid != std::process::id())?;
    // Only use the path locally to resolve the display name. It is never
    // persisted or returned to the WebView.
    let (executable, source_id) = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        let mut buffer = [0_u16; 2048];
        let executable = if process.is_null() {
            None
        } else {
            let mut length = buffer.len() as u32;
            let read = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length);
            CloseHandle(process);
            (read != 0).then(|| {
                std::path::PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]))
            })
        };
        let key = executable
            .as_deref()
            .and_then(Path::file_stem)
            .map(|stem| stem.to_string_lossy().into_owned())
            .or_else(|| {
                let length = GetClassNameW(window, buffer.as_mut_ptr(), 256);
                (length > 0).then(|| String::from_utf16_lossy(&buffer[..length as usize]))
            });
        (executable, key)
    };
    let source = match (capturing, source_id.as_deref(), executable.as_deref()) {
        (true, Some(id), Some(path)) => Some(windows_sources::captured(id, || {
            windows_metadata::localized_description(path)
        })),
        _ => source_id.clone(),
    };
    if let Some(key) = source_id.as_deref() {
        source_icons::remember(key, || source_icons::windows_icon(window));
    }
    if window_process(window) != Some(pid) {
        return None;
    }
    Some(Target {
        id: window as usize as u64,
        pid,
        source_id,
        source,
    })
}

#[cfg(target_os = "linux")]
mod x11 {
    use super::{Target, source_icons, wayland};
    use std::cell::RefCell;
    use x11rb::{
        CURRENT_TIME,
        connection::Connection,
        protocol::xproto::{Atom, AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, Window},
        rust_connection::RustConnection,
    };

    struct Desktop {
        connection: RustConnection,
        root: Window,
        active: Atom,
        process: Atom,
        icon: Atom,
        clipboard: Atom,
    }

    impl Desktop {
        fn connect() -> Option<Self> {
            let (connection, screen) = x11rb::connect(None).ok()?;
            let root = connection.setup().roots.get(screen)?.root;
            let atom =
                |name: &[u8]| Some(connection.intern_atom(false, name).ok()?.reply().ok()?.atom);
            Some(Self {
                root,
                active: atom(b"_NET_ACTIVE_WINDOW")?,
                process: atom(b"_NET_WM_PID")?,
                icon: atom(b"_NET_WM_ICON")?,
                clipboard: atom(b"CLIPBOARD")?,
                connection,
            })
        }

        fn word(&self, window: Window, property: Atom, kind: AtomEnum) -> Option<u32> {
            self.connection
                .get_property(false, window, property, kind, 0, 1)
                .ok()?
                .reply()
                .ok()?
                .value32()?
                .next()
        }

        fn active_window(&self) -> Option<(Window, u32)> {
            let window = self.word(self.root, self.active, AtomEnum::WINDOW)?;
            if window == 0 {
                return None;
            }
            let pid = self.word(window, self.process, AtomEnum::CARDINAL)?;
            (pid != 0).then_some((window, pid))
        }

        fn target(&self) -> Option<Target> {
            let (window, pid) = self.active_window()?;
            if pid == std::process::id() {
                return None;
            }
            let class = self
                .connection
                .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 128)
                .ok()?
                .reply()
                .ok()?
                .value;
            let source = String::from_utf8_lossy(&class)
                .split('\0')
                .rev()
                .map(str::trim)
                .find(|name| !name.is_empty() && !name.contains(char::is_control))
                .map(str::to_owned);
            if let Some(key) = source.as_deref() {
                source_icons::remember(key, || {
                    let reply = self
                        .connection
                        .get_property(false, window, self.icon, AtomEnum::CARDINAL, 0, 131072)
                        .ok()?
                        .reply()
                        .ok()?;
                    let words = reply.value32()?.collect::<Vec<_>>();
                    source_icons::x11_pixels(&words)
                });
            }
            Some(Target {
                id: u64::from(window),
                pid,
                source_id: source.clone(),
                source,
            })
        }

        fn activate(&self, target: &Target) -> Option<()> {
            let window = u32::try_from(target.id).ok()?;
            if self.word(window, self.process, AtomEnum::CARDINAL)? != target.pid {
                return None;
            }
            let current = self
                .word(self.root, self.active, AtomEnum::WINDOW)
                .unwrap_or_default();
            if current == window {
                return Some(());
            }
            // Ask the window manager to activate the user-selected destination.
            // Respect its focus policy and let the caller verify the result.
            let event =
                ClientMessageEvent::new(32, window, self.active, [2, CURRENT_TIME, current, 0, 0]);
            self.connection
                .send_event(
                    false,
                    self.root,
                    EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                    event,
                )
                .ok()?
                .check()
                .ok()
        }
    }

    // Foreground tracking polls frequently while a pinned panel is open.
    // Keep one X connection and atom set per worker, reconnecting if lost.
    thread_local! { static DISPLAY: RefCell<Option<Desktop>> = const { RefCell::new(None) }; }

    fn with_desktop<T>(action: impl FnOnce(&Desktop) -> Option<T>) -> Option<T> {
        if wayland() {
            return None;
        }
        DISPLAY.with(|slot| {
            let mut desktop = slot.borrow_mut();
            if desktop.is_none() {
                *desktop = Desktop::connect();
            }
            let desktop_ref = desktop.as_ref()?;
            let value = action(desktop_ref);
            if value.is_none() && desktop_ref.connection.flush().is_err() {
                *desktop = None;
            }
            value
        })
    }

    pub fn x11_window_id(window: &tauri::WebviewWindow) -> usize {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = window.window_handle() else {
            return 0;
        };
        match handle.as_raw() {
            RawWindowHandle::Xlib(x) => x.window as usize,
            RawWindowHandle::Xcb(x) => x.window.get() as usize,
            _ => 0,
        }
    }

    pub fn x11_active(window: &tauri::WebviewWindow) -> Option<bool> {
        let active = with_desktop(|d| d.word(d.root, d.active, AtomEnum::WINDOW))?;
        let id = x11_window_id(window);
        (active != 0 && id != 0).then_some(active as usize == id)
    }

    pub fn clipboard_owner() -> Option<Window> {
        with_desktop(|desktop| {
            Some(
                desktop
                    .connection
                    .get_selection_owner(desktop.clipboard)
                    .ok()?
                    .reply()
                    .ok()?
                    .owner,
            )
        })
    }

    pub fn foreground() -> Option<Target> {
        with_desktop(Desktop::target)
    }
    pub fn is_own_foreground() -> bool {
        with_desktop(Desktop::active_window).is_some_and(|(_, pid)| pid == std::process::id())
    }
    pub fn activate(target: &Target) {
        with_desktop(|desktop| desktop.activate(target));
    }
}

#[cfg(target_os = "linux")]
pub use x11::{
    activate, clipboard_owner, foreground, is_own_foreground, x11_active, x11_window_id,
};

#[cfg(target_os = "windows")]
pub fn activate(target: &Target) {
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindowAsync},
    };
    let window = target.id as usize as HWND;
    if window_process(window) != Some(target.pid) {
        return;
    }
    // SAFETY: Match the process before reusing a cached HWND. Windows may
    // reject activation; no paste is sent until foreground() confirms it.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindowAsync(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
}

#[cfg(target_os = "macos")]
pub fn left_press_count() -> u32 {
    use objc2_core_graphics::{CGEventSource, CGEventSourceStateID, CGEventType};
    CGEventSource::counter_for_event_type(
        CGEventSourceStateID::CombinedSessionState,
        CGEventType::LeftMouseDown,
    )
}

pub fn is_target(target: &Target) -> bool {
    let Some(active) = foreground() else {
        return false;
    };
    #[cfg(not(target_os = "macos"))]
    if active.pid != target.pid {
        return false;
    }
    active.id == target.id
}

pub fn paste(target: &Target) -> Result<()> {
    ensure!(!wayland(), "此 Wayland 会话请使用系统粘贴快捷键");
    ensure!(is_target(target), "无法确认原应用已获得焦点，请手动粘贴");
    #[cfg(target_os = "macos")]
    {
        crate::apple::paste(target.id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let settings = enigo::Settings {
            open_prompt_to_get_permissions: false,
            ..Default::default()
        };
        let mut input = Enigo::new(&settings)?;
        ensure!(is_target(target), "目标窗口已切换，请手动粘贴");
        let modifier = Key::Control;
        input.key(modifier, Direction::Press)?;
        let paste = input.key(Key::Unicode('v'), Direction::Click);
        let release = input.key(modifier, Direction::Release);
        paste?;
        release?;
        Ok(())
    }
}

pub fn reveal(path: &Path) -> Result<()> {
    ensure!(path.exists(), "原文件已移动或删除");
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()?;
    #[cfg(target_os = "windows")]
    std::process::Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn()?;
    #[cfg(target_os = "linux")]
    open::that_detached(path.parent().unwrap_or(path))?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn show_desktop_pin(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use objc2_app_kit::NSWindow;
    unsafe extern "C" {
        fn ggg_prepare_desktop_pin(window: *mut std::ffi::c_void);
    }
    // Tao's show() calls makeKeyAndOrderFront. Order the pin in without
    // changing the key window, and only borrow its NSWindow on the UI thread.
    let pin = window.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    window.run_on_main_thread(move || {
        let _ = tx.send(pin.ns_window().map(|raw| {
            // SAFETY: Tauri owns this NSWindow on the AppKit thread. The
            // Swift drag monitor only keeps weak references to registered pins.
            let native = unsafe {
                ggg_prepare_desktop_pin(raw);
                &*raw.cast::<NSWindow>()
            };
            native.orderFront(None);
        }));
    })?;
    rx.recv().map_err(|_| tauri::Error::WindowNotFound)?
}

#[cfg(target_os = "windows")]
pub fn show_desktop_pin(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetWindowPos,
    };
    let hwnd = window.hwnd()?.0;
    // SAFETY: Use the app-owned handle. SWP_NOACTIVATE also applies when
    // raising a previously created pin, after Tao's initial focus flag expires.
    let shown = unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS,
        )
    };
    if shown == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn show_desktop_pin(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    // GTK keeps accept_focus=false from the non-focusable window builder.
    window.show()
}

#[cfg(target_os = "macos")]
pub fn style_history(window: &tauri::WebviewWindow) -> Result<()> {
    use objc2_app_kit::{NSWindow, NSWindowButton};
    // Tauri supplies this window for the lifetime of the handle. Setup runs on the AppKit thread.
    let native = unsafe { &*window.ns_window()?.cast::<NSWindow>() };
    for kind in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = native.standardWindowButton(kind) {
            button.setHidden(true);
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn source_icon(source: &str) -> Result<Option<Vec<u8>>> {
    use objc2_app_kit::NSWorkspace;
    use std::io::Cursor;
    let workspace = NSWorkspace::sharedWorkspace();
    let apps = workspace.runningApplications();
    let Some(image) = apps
        .iter()
        .find(|app| {
            app.bundleIdentifier()
                .is_some_and(|id| id.to_string().eq_ignore_ascii_case(source))
                || app
                    .localizedName()
                    .is_some_and(|name| name.to_string() == source)
        })
        .and_then(|app| app.icon())
        .or_else(|| {
            workspace
                .URLForApplicationWithBundleIdentifier(&objc2_foundation::NSString::from_str(
                    source,
                ))
                .and_then(|url| url.path())
                .map(|path| workspace.iconForFile(&path))
        })
        .or_else(|| {
            // A history item (or the card preview) can outlive its source app.
            // Only look up bundle names directly inside standard app folders.
            if source.is_empty() || source.contains(['/', '\0']) {
                return None;
            }
            [
                "/Applications",
                "/System/Applications",
                "/System/Applications/Utilities",
            ]
            .into_iter()
            .map(|dir| format!("{dir}/{source}.app"))
            .find(|path| Path::new(path).is_dir())
            .map(|path| workspace.iconForFile(&objc2_foundation::NSString::from_str(&path)))
        })
        .and_then(|icon| icon.TIFFRepresentation())
    else {
        return Ok(None);
    };
    let raster = image::load_from_memory_with_format(&image.to_vec(), image::ImageFormat::Tiff)?;
    let mut png = Cursor::new(Vec::new());
    raster
        .thumbnail(32, 32)
        .write_to(&mut png, image::ImageFormat::Png)?;
    Ok(Some(png.into_inner()))
}

#[cfg(not(target_os = "macos"))]
pub fn source_icon(source: &str) -> Result<Option<Vec<u8>>> {
    Ok(source_icons::get(source))
}

#[cfg(target_os = "macos")]
pub fn activate(target: &Target) {
    use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
    if let Ok(pid) = i32::try_from(target.id)
        && let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
    {
        app.activateWithOptions(NSApplicationActivationOptions::empty());
    }
}
