//! A separate mouse chord can coexist with the normal registered hotkey.
//! Only mouse button events are subscribed to. Test the optional held key at
//! the instant of a matching mouse press, never by subscribing to keystrokes.
use crate::commands::{AppState, show_panel};
use anyhow::{Context, Result, ensure};
use std::sync::{Arc, OnceLock, atomic::Ordering};
use tauri::{AppHandle, Emitter, Listener, Manager};
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

const CONTROL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const COMMAND: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Chord {
    button: u8,
    modifiers: u8,
    key: Option<u8>,
}

impl Chord {
    fn matches(self, button: u8, modifiers: u8, held: impl FnOnce(u8) -> bool) -> bool {
        self.button == button && self.modifiers == modifiers && self.key.is_none_or(held)
    }
}

fn parse(value: &str) -> Result<Chord> {
    let mut button = None;
    let mut key = None;
    let mut modifiers = 0;
    for part in value.split('+') {
        let flag = match part {
            "Control" | "Ctrl" => CONTROL,
            "Alt" => ALT,
            "Shift" => SHIFT,
            "Command" | "Super" => COMMAND,
            _ if part.starts_with("Mouse") => {
                let digits = &part[5..];
                ensure!(
                    button.is_none()
                        && !digits.is_empty()
                        && digits.bytes().all(|c| c.is_ascii_digit()),
                    "鼠标按键无效"
                );
                let n = digits.parse::<u8>()?;
                ensure!(n <= 31, "鼠标按键超出范围");
                button = Some(n);
                continue;
            }
            _ => {
                let code = match part.as_bytes() {
                    [b'K', b'e', b'y', c] if c.is_ascii_uppercase() => *c,
                    [b'D', b'i', b'g', b'i', b't', c] if c.is_ascii_digit() => *c,
                    _ => anyhow::bail!("鼠标快捷键仅支持一个字母键或数字键"),
                };
                ensure!(
                    key.replace(code).is_none(),
                    "鼠标快捷键只能搭配一个字母键或数字键"
                );
                continue;
            }
        };
        ensure!(modifiers & flag == 0, "请勿重复选择修饰键");
        modifiers |= flag;
    }
    let Some(button) = button else {
        anyhow::bail!("请选择鼠标按键")
    };
    ensure!(
        button >= 2 || modifiers != 0 || key.is_some(),
        "左键或右键需搭配其他按键"
    );
    Ok(Chord {
        button,
        modifiers,
        key,
    })
}

pub fn validate(shortcut: &str) -> Result<()> {
    if !shortcut.is_empty() {
        let chord = parse(shortcut)?;
        ensure!(
            !cfg!(target_os = "windows") || chord.button <= 4,
            "Windows 仅支持左右键、中键和两个侧键"
        );
        ensure!(
            !crate::platform::wayland(),
            "当前 Wayland 会话不支持全局鼠标快捷键"
        );
    }
    Ok(())
}

static CONTEXT: OnceLock<(AppHandle, Arc<AppState>)> = OnceLock::new();

fn configured() -> Option<Chord> {
    let (_, state) = CONTEXT.get()?;
    let preferences = state.preferences.try_read().ok()?;
    let shortcut = &preferences.settings.mouse_shortcut;
    if shortcut.is_empty() {
        return None;
    }
    parse(shortcut).ok()
}

fn active() -> Option<Chord> {
    let (_, state) = CONTEXT.get()?;
    if state.recording.load(Ordering::Acquire) {
        return None;
    }
    configured()
}

// Match the card gestures actually seen by the WebView. MouseEvent exposes
// modifiers but cannot distinguish a held letter or digit. In particular,
// X11 observes the press globally without consuming the local event.
fn card_conflict(chord: Chord, mac: bool) -> Option<&'static str> {
    let multi = if mac { COMMAND } else { CONTROL };
    match chord.button {
        2 if chord.modifiers == 0 => Some("中键已用于钉住和回收卡片"),
        0 if mac && chord.modifiers & CONTROL != 0 => Some("此组合已用于打开右键菜单"),
        0 if chord.modifiers & multi != 0 => Some("此组合已用于多选卡片"),
        _ => None,
    }
}

pub(crate) fn shortcut_conflict(shortcut: &str) -> Result<Option<&'static str>> {
    if shortcut.is_empty() {
        return Ok(None);
    }
    Ok(card_conflict(parse(shortcut)?, cfg!(target_os = "macos")))
}

// Compare physical key codes and exact modifiers, independent of modifier
// order and aliases (e.g. Command/Super or Control/Ctrl).
pub(crate) fn keyboard_prefix(shortcut: &str) -> Option<Shortcut> {
    let chord = parse(shortcut).ok()?;
    let held = chord.key?;
    let mut mods = Modifiers::empty();
    mods.set(Modifiers::CONTROL, chord.modifiers & CONTROL != 0);
    mods.set(Modifiers::ALT, chord.modifiers & ALT != 0);
    mods.set(Modifiers::SHIFT, chord.modifiers & SHIFT != 0);
    mods.set(Modifiers::SUPER, chord.modifiers & COMMAND != 0);
    let prefix = if held.is_ascii_digit() {
        "Digit"
    } else {
        "Key"
    };
    format!("{prefix}{}", char::from(held))
        .parse::<Code>()
        .ok()
        .map(|code| Shortcut::new(Some(mods), code))
}

fn global_at(chord: Chord, over_local: impl FnOnce() -> bool) -> bool {
    card_conflict(chord, cfg!(target_os = "macos")).is_none() || !over_local()
}

fn fire(chord: Chord, over_local: impl FnOnce() -> bool) -> bool {
    if !global_at(chord, over_local) || active() != Some(chord) {
        return false;
    }
    // Never make a system mouse callback wait for window management or SQLite.
    tauri::async_runtime::spawn(async move {
        if let Some((app, _)) = CONTEXT.get()
            && active() == Some(chord)
        {
            show_panel(app, true);
        }
    });
    true
}

fn error(message: &str) {
    if let Some((app, _)) = CONTEXT.get() {
        let _ = app.emit("app-error", message.to_owned());
    }
}

/// Called before persisting a setting. Native installation uses the proposed
/// value, whereas actual mouse presses always use the committed preferences.
pub fn apply(app: &AppHandle, shortcut: &str) -> Result<()> {
    validate(shortcut)?;
    let enabled = !shortcut.is_empty();
    #[cfg(target_os = "macos")]
    {
        native::apply(app, enabled)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        worker::apply(enabled)
    }
}

pub fn registered() -> bool {
    #[cfg(target_os = "macos")]
    {
        native::registered()
    }
    #[cfg(not(target_os = "macos"))]
    {
        worker::registered()
    }
}

pub(crate) fn retry() {
    let Some((app, state)) = CONTEXT.get() else {
        return;
    };
    if registered() || active().is_none() {
        return;
    }
    // Never race a pending save/rollback, or block the main run loop waiting
    // for a settings writer that may itself need the main run loop.
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(_change) = state.settings_change.lock() else {
            return;
        };
        if registered() || state.recording.load(Ordering::Acquire) {
            return;
        }
        let Ok(active) = state.preferences.read() else {
            return;
        };
        let shortcut = active.settings.mouse_shortcut.clone();
        if crate::commands::validate_mouse(&active.settings.shortcut, &shortcut).is_err() {
            return;
        }
        drop(active);
        if !shortcut.is_empty() && apply(app, &shortcut).is_ok() {
            let _ = app.emit("history-changed", ());
        }
    });
}

/// Only the history and desktop pin builders call this. Resolve the native
/// handle ahead of time; a mouse hook must never wait on the WebView thread.
pub(crate) fn reserve_middle(window: &tauri::WebviewWindow) {
    if crate::platform::wayland() {
        return;
    }
    #[cfg(target_os = "macos")]
    native::reserve_middle(window);
    #[cfg(not(target_os = "macos"))]
    local::reserve(window);
}

#[cfg(any(not(target_os = "macos"), test))]
mod local {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    // Each window owns its slot, even if the OS later reuses the same handle.
    // A delayed GTK initialization can only update that original slot.
    pub(super) struct Windows(Mutex<Vec<Arc<AtomicUsize>>>);

    impl Windows {
        pub(super) const fn new() -> Self {
            Self(Mutex::new(Vec::new()))
        }
        pub(super) fn add(&self, id: usize) -> Arc<AtomicUsize> {
            let slot = Arc::new(AtomicUsize::new(id));
            self.0.lock().unwrap().push(slot.clone());
            slot
        }
        pub(super) fn remove(&self, slot: &Arc<AtomicUsize>) {
            self.0
                .lock()
                .unwrap()
                .retain(|other| !Arc::ptr_eq(slot, other));
        }
        pub(super) fn contains(&self, id: usize) -> bool {
            id != 0
                && self
                    .0
                    .try_lock()
                    .is_ok_and(|slots| slots.iter().any(|slot| slot.load(Ordering::Acquire) == id))
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) static WINDOWS: Windows = Windows::new();

    #[cfg(not(target_os = "macos"))]
    pub(super) fn reserve(window: &tauri::WebviewWindow) {
        use tauri::WindowEvent;
        let slot = WINDOWS.add(super::native::window_id(window));
        #[cfg(target_os = "linux")]
        let client = window.clone();
        window.on_window_event(move |event| match event {
            WindowEvent::Destroyed => WINDOWS.remove(&slot),
            // GTK windows built hidden can acquire an XID only at first map.
            #[cfg(target_os = "linux")]
            WindowEvent::Resized(_) | WindowEvent::Focused(true) | WindowEvent::Moved(_)
                if slot.load(Ordering::Acquire) == 0 =>
            {
                let slot = slot.clone();
                let window = client.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let id = super::native::window_id(&window);
                    if id != 0 {
                        slot.store(id, Ordering::Release);
                    }
                });
            }
            _ => {}
        });
    }
}

pub fn start(app: AppHandle, state: Arc<AppState>) {
    if crate::platform::wayland() || CONTEXT.set((app.clone(), state.clone())).is_err() {
        return;
    }
    if let Some(main) = app.get_webview_window("main") {
        reserve_middle(&main);
    }
    let (keyboard, shortcut) = {
        let prefs = state.preferences.read().unwrap();
        (
            prefs.settings.shortcut.clone(),
            prefs.settings.mouse_shortcut.clone(),
        )
    };
    if !shortcut.is_empty()
        && crate::commands::validate_mouse(&keyboard, &shortcut).is_ok()
        && let Err(err) = apply(&app, &shortcut)
    {
        error(&err.to_string());
    }
    app.listen("panel-shown", |_| retry());
    app.listen("settings-changed", |_| retry());
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use std::{
        sync::{atomic::AtomicBool, mpsc},
        time::Duration,
    };

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    unsafe extern "C" {
        fn ggg_reserve_middle(window: *mut std::ffi::c_void);
        fn ggg_mouse_monitor(
            enabled: bool,
            trigger: extern "C" fn(u8, u8, bool) -> bool,
            report: extern "C" fn(bool),
        ) -> i32;
        fn ggg_mouse_held(key: u16) -> bool;
        fn ggg_mouse_allowed() -> bool;
    }

    pub(super) fn reserve_middle(window: &tauri::WebviewWindow) {
        let owner = window.clone();
        let _ = window.run_on_main_thread(move || {
            if let Ok(raw) = owner.ns_window() {
                // SAFETY: AppKit owns the window. Swift keeps a weak reference.
                unsafe { ggg_reserve_middle(raw) };
            }
        });
    }

    extern "C" fn report(ready: bool) {
        INSTALLED.store(ready, Ordering::Release);
    }

    pub(super) fn registered() -> bool {
        // AXIsProcessTrusted is read-only and never prompts the user.
        INSTALLED.load(Ordering::Acquire) && unsafe { ggg_mouse_allowed() }
    }

    pub(super) fn code(key: u8) -> u16 {
        const LETTERS: [u16; 26] = [
            0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7,
            16, 6,
        ];
        const DIGITS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
        if key.is_ascii_digit() {
            DIGITS[(key - b'0') as usize]
        } else {
            LETTERS[(key - b'A') as usize]
        }
    }

    extern "C" fn trigger(button: u8, modifiers: u8, over_local: bool) -> bool {
        let Some(chord) = active() else { return false };
        chord.matches(button, modifiers, |key| unsafe {
            ggg_mouse_held(code(key))
        }) && fire(chord, || over_local)
    }

    pub(super) fn check_status(status: i32) -> Result<()> {
        match status {
            0 => Ok(()),
            1 => anyhow::bail!(
                "鼠标快捷键需要辅助功能权限。请在「系统设置 → 隐私与安全性 → 辅助功能」允许 GGGclip，然后重试"
            ),
            2 => anyhow::bail!(
                "macOS 无法创建鼠标快捷键监听。请检查 GGGclip 的辅助功能权限并重新打开应用"
            ),
            3 | 4 => anyhow::bail!("macOS 未能启用鼠标快捷键监听，请重试"),
            _ => anyhow::bail!("鼠标快捷键未能在系统主线程完成注册，请重试"),
        }
    }

    pub(super) fn apply(app: &AppHandle, enabled: bool) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stale = cancelled.clone();
        app.run_on_main_thread(move || {
            if stale.load(Ordering::Acquire) {
                return;
            }
            // SAFETY: Both callback addresses have process lifetime.
            let status = unsafe { ggg_mouse_monitor(enabled, trigger, report) };
            report(enabled && status == 0);
            let _ = tx.send(status);
        })
        .context("无法在系统主线程注册鼠标快捷键")?;
        let result = rx.recv_timeout(Duration::from_secs(5));
        if result.is_err() {
            cancelled.store(true, Ordering::Release);
        }
        check_status(result.context("等待系统注册鼠标快捷键超时，请重试")?)
    }
}

#[cfg(not(target_os = "macos"))]
mod worker {
    use super::*;
    use std::{
        sync::{Mutex, mpsc},
        thread,
        time::Duration,
    };

    struct Worker {
        control: native::Control,
        thread: thread::JoinHandle<()>,
    }

    static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

    pub(super) fn registered() -> bool {
        WORKER
            .lock()
            .is_ok_and(|worker| worker.as_ref().is_some_and(|w| !w.thread.is_finished()))
    }

    pub(super) fn apply(enabled: bool) -> Result<()> {
        let mut worker = WORKER
            .lock()
            .map_err(|_| anyhow::anyhow!("无法访问鼠标快捷键监听器"))?;
        if let Some(current) = worker.as_ref()
            && !current.thread.is_finished()
        {
            if enabled {
                return Ok(());
            }
            native::stop(&current.control).context("无法停用鼠标快捷键")?;
        }
        if let Some(old) = worker.take() {
            let _ = old.thread.join();
        }
        if !enabled {
            return Ok(());
        }
        // Return only after this thread has actually installed the hook or
        // received the XInput server's reply. No detached failed registrations.
        let (ready, rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("mouse-shortcut".into())
            .spawn(move || match native::open() {
                Err(err) => {
                    let _ = ready.send(Err(err));
                }
                Ok((control, listener)) => {
                    if ready.send(Ok(control)).is_ok() {
                        listener.run();
                    }
                }
            })
            .context("无法启动鼠标快捷键监听线程")?;
        let control = rx
            .recv_timeout(Duration::from_secs(5))
            .context("等待系统注册鼠标快捷键超时，请重试")??;
        *worker = Some(Worker { control, thread });
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
fn scan_code(key: u8) -> u8 {
    const LETTERS: [u8; 26] = [
        30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17,
        45, 21, 44,
    ];
    if key == b'0' {
        11
    } else if key.is_ascii_digit() {
        key - b'1' + 2
    } else {
        LETTERS[(key - b'A') as usize]
    }
}

#[cfg(target_os = "windows")]
mod native {
    use super::*;
    use std::{
        ptr::{null, null_mut},
        sync::atomic::AtomicU8,
    };
    use windows_sys::Win32::{
        Foundation::POINT,
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    };

    static CONSUMED: AtomicU8 = AtomicU8::new(u8::MAX);

    pub(super) fn window_id(window: &tauri::WebviewWindow) -> usize {
        window.hwnd().map_or(0, |handle| handle.0 as usize)
    }

    fn over_local(point: POINT) -> bool {
        // WebView2 child HWNDs and the borderless parent share a root.
        // SAFETY: user32 validates the handle; only its identity is used.
        let root = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
        local::WINDOWS.contains(root as usize)
    }

    fn held(key: u16) -> bool {
        // The high bit represents the current physical state, not prior activity.
        unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
    }

    fn pressed(button: u8, point: POINT) -> bool {
        let Some(chord) = active().filter(|chord| chord.button == button) else {
            return false;
        };
        let modifiers = (CONTROL * u8::from(held(VK_CONTROL)))
            | (ALT * u8::from(held(VK_MENU)))
            | (SHIFT * u8::from(held(VK_SHIFT)))
            | (COMMAND * u8::from(held(VK_LWIN) || held(VK_RWIN)));
        chord.matches(button, modifiers, |key| {
            let vk = unsafe { MapVirtualKeyW(u32::from(scan_code(key)), MAPVK_VSC_TO_VK_EX) };
            vk != 0 && held(vk as u16)
        }) && fire(chord, || over_local(point))
    }

    unsafe extern "system" fn mouse(code: i32, wparam: usize, lparam: isize) -> isize {
        if code >= 0 && lparam != 0 {
            let event = wparam as u32;
            let button = match event {
                WM_LBUTTONDOWN | WM_LBUTTONUP => Some(0),
                WM_RBUTTONDOWN | WM_RBUTTONUP => Some(1),
                WM_MBUTTONDOWN | WM_MBUTTONUP => Some(2),
                WM_XBUTTONDOWN | WM_XBUTTONUP => {
                    // WH_MOUSE_LL supplies an MSLLHOOKSTRUCT for nonnegative codes.
                    xbutton(unsafe { (*(lparam as *const MSLLHOOKSTRUCT)).mouseData })
                }
                _ => None,
            };
            if let Some(button) = button {
                if matches!(
                    event,
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
                ) {
                    // SAFETY: WH_MOUSE_LL supplies the event's screen point.
                    if pressed(button, unsafe { (*(lparam as *const MSLLHOOKSTRUCT)).pt }) {
                        CONSUMED.store(button, Ordering::Relaxed);
                        return 1;
                    }
                } else if CONSUMED
                    .compare_exchange(button, u8::MAX, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
                {
                    return 1;
                }
            }
        }
        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }

    pub(super) type Control = u32;
    pub(super) struct Listener(HHOOK);

    pub(super) fn open() -> Result<(Control, Listener)> {
        unsafe {
            // A dedicated queue keeps the low-level mouse hook off the webview thread.
            let mut msg = MSG::default();
            PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
            let handle = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), GetModuleHandleW(null()), 0);
            if handle.is_null() {
                return Err(std::io::Error::last_os_error()).context("Windows 无法启用鼠标快捷键");
            }
            Ok((GetCurrentThreadId(), Listener(handle)))
        }
    }

    impl Listener {
        pub(super) fn run(self) {
            let mut msg = MSG::default();
            // The WM_QUIT posted by stop() ends the loop and drops this hook.
            while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {}
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            unsafe {
                UnhookWindowsHookEx(self.0);
            }
            CONSUMED.store(u8::MAX, Ordering::Release);
        }
    }

    pub(super) fn stop(thread: &Control) -> Result<()> {
        if unsafe { PostThreadMessageW(*thread, WM_QUIT, 0, 0) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

// Windows XBUTTON1/2 arrive in the high word of MSLLHOOKSTRUCT.mouseData.
// The low word is unrelated to the button identity.
#[cfg(any(target_os = "windows", test))]
fn xbutton(data: u32) -> Option<u8> {
    match data >> 16 {
        1 => Some(3),
        2 => Some(4),
        _ => None,
    }
}

// X11 numbers the first button 1 and assigns 4..7 to wheel directions.
#[cfg(any(target_os = "linux", test))]
fn x11_button(detail: u32) -> Option<u8> {
    match detail {
        1 => Some(0),
        3 => Some(1),
        2 => Some(2),
        8..=36 => Some((detail - 5) as u8),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    pub(super) use crate::platform::x11_window_id as window_id;
    use x11rb::rust_connection::RustConnection;
    use x11rb::{
        connection::Connection,
        protocol::{
            Event,
            xinput::{self, ConnectionExt as _},
            xproto::ConnectionExt as _,
        },
    };

    pub(super) type Control = Arc<RustConnection>;
    pub(super) struct Listener {
        connection: Control,
        root: u32,
    }

    pub(super) fn open() -> Result<(Control, Listener)> {
        let (connection, screen) = x11rb::connect(None).context("无法连接 X11 显示服务")?;
        let root = connection.setup().roots[screen].root;
        let version = connection
            .xinput_xi_query_version(2, 0)
            .context("X11 不支持 XInput2 鼠标快捷键")?
            .reply()
            .context("无法确认 XInput2 版本")?;
        ensure!(
            version.major_version >= 2,
            "当前 X11 会话需要 XInput2 才能使用鼠标快捷键"
        );
        connection
            .xinput_xi_select_events(
                root,
                &[xinput::EventMask {
                    deviceid: xinput::Device::ALL_MASTER.into(),
                    mask: vec![xinput::XIEventMask::RAW_BUTTON_PRESS],
                }],
            )
            .context("无法向 X11 注册鼠标快捷键")?
            .check()
            .context("X11 拒绝了鼠标快捷键注册")?;
        let connection = Arc::new(connection);
        Ok((connection.clone(), Listener { connection, root }))
    }

    pub(super) fn stop(connection: &Control) -> Result<()> {
        // Wake a blocking wait immediately when the user clears the shortcut.
        socket2::SockRef::from(connection.stream()).shutdown(std::net::Shutdown::Both)?;
        Ok(())
    }

    impl Listener {
        pub(super) fn run(self) {
            let connection = &self.connection;
            while let Ok(event) = connection.wait_for_event() {
                let Event::XinputRawButtonPress(event) = event else {
                    continue;
                };
                let Some(button) = x11_button(event.detail) else {
                    continue;
                };
                // A device can disappear while processing a click. Its failure
                // must not silently end registration for all remaining mice.
                let _ = self.press(button, event.deviceid);
            }
        }

        fn press(&self, button: u8, device: u16) -> Result<()> {
            let connection = &self.connection;
            let Some(chord) = active().filter(|chord| chord.button == button) else {
                return Ok(());
            };
            let pointer = connection
                .xinput_xi_query_pointer(self.root, device)?
                .reply()?;
            let state = pointer.mods.effective;
            let mods = (CONTROL * u8::from(state & 4 != 0))
                | (ALT * u8::from(state & 8 != 0))
                | (SHIFT * u8::from(state & 1 != 0))
                | (COMMAND * u8::from(state & 64 != 0));
            if chord.matches(button, mods, |key| {
                // X11 returns a fixed bitmap. Only inspect the configured physical
                // key and discard the reply immediately. No key events are selected.
                let code = usize::from(scan_code(key)) + 8;
                connection
                    .query_keymap()
                    .ok()
                    .and_then(|query| query.reply().ok())
                    .is_some_and(|reply| reply.keys[code / 8] & (1 << (code % 8)) != 0)
            }) {
                fire(chord, || {
                    // Reparenting window managers put a frame above the client.
                    // Follow only the child under the original click, so an
                    // overlapping application never counts as a local hit.
                    x11_local_hit(&local::WINDOWS, pointer.child, |parent| {
                        connection
                            .translate_coordinates(
                                self.root,
                                parent,
                                (pointer.root_x >> 16) as i16,
                                (pointer.root_y >> 16) as i16,
                            )
                            .ok()?
                            .reply()
                            .ok()
                            .map(|reply| reply.child)
                    })
                });
            }
            Ok(())
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn x11_local_hit(
    windows: &local::Windows,
    mut hit: u32,
    mut child: impl FnMut(u32) -> Option<u32>,
) -> bool {
    // A malformed reply or changing tree must never trap the event worker.
    for _ in 0..8 {
        if hit == 0 {
            return false;
        }
        if windows.contains(hit as usize) {
            return true;
        }
        let Some(next) = child(hit) else { return false };
        hit = next;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_shortcuts_only_defer_to_local_windows_under_the_pointer() {
        assert_eq!(shortcut_conflict("").unwrap(), None);
        assert!(shortcut_conflict("Mouse32").is_err());
        for value in ["Mouse2", "KeyD+Mouse2", "Digit5+Mouse2"] {
            let middle = parse(value).unwrap();
            assert_eq!(
                shortcut_conflict(value).unwrap(),
                Some("中键已用于钉住和回收卡片")
            );
            assert!(!global_at(middle, || true));
            assert!(global_at(middle, || false));
        }
        for value in [
            "Mouse3",
            "Mouse4",
            "Control+Mouse2",
            "Shift+Mouse2",
            "Alt+KeyD+Mouse2",
            "Shift+Mouse0",
        ] {
            assert_eq!(shortcut_conflict(value).unwrap(), None);
            assert!(global_at(parse(value).unwrap(), || panic!(
                "unexpected hit test"
            )));
        }
        let local = if cfg!(target_os = "macos") {
            "Command+Mouse0"
        } else {
            "Ctrl+Mouse0"
        };
        assert!(!global_at(parse(local).unwrap(), || true));
        assert!(global_at(parse(local).unwrap(), || false));
    }

    #[test]
    fn card_chords_follow_platform_selection_and_context_menu_modifiers() {
        for value in [
            "Command+Mouse0",
            "Super+Shift+Mouse0",
            "Command+KeyA+Mouse0",
        ] {
            let chord = parse(value).unwrap();
            assert_eq!(card_conflict(chord, true), Some("此组合已用于多选卡片"));
            assert_eq!(card_conflict(chord, false), None);
        }
        for value in ["Control+Mouse0", "Ctrl+Shift+Mouse0", "Ctrl+Command+Mouse0"] {
            let chord = parse(value).unwrap();
            assert_eq!(card_conflict(chord, true), Some("此组合已用于打开右键菜单"));
            assert_eq!(card_conflict(chord, false), Some("此组合已用于多选卡片"));
        }
    }

    #[test]
    fn mouse_chord_overlaps_only_when_the_keyboard_prefix_is_identical() {
        let overlaps_keyboard = |value: &str, key: Shortcut| keyboard_prefix(value) == Some(key);
        let keyboard = "Control+KeyK".parse().unwrap();
        for value in [
            "Ctrl+KeyK+Mouse3",
            "Control+KeyK+Mouse2",
            "KeyK+Control+Mouse4",
        ] {
            assert!(overlaps_keyboard(value, keyboard));
        }
        for value in [
            "",
            "Mouse3",
            "Control+Mouse3",
            "KeyK+Mouse3",
            "Shift+Ctrl+KeyK+Mouse3",
            "Command+KeyK+Mouse3",
            "Control+KeyL+Mouse3",
            "Control+KeyK+Mouse32",
        ] {
            assert!(!overlaps_keyboard(value, keyboard));
        }
        assert!(overlaps_keyboard(
            "Command+Alt+Digit1+Mouse4",
            "Alt+Super+Digit1".parse().unwrap()
        ));
        assert!(!overlaps_keyboard(
            "Command+Alt+Digit1+Mouse4",
            "Alt+Super+Numpad1".parse().unwrap()
        ));
    }

    #[test]
    fn closing_one_pin_or_reusing_a_handle_does_not_affect_others() {
        let windows = local::Windows::new();
        let _history = windows.add(7);
        let first = windows.add(12);
        let second = windows.add(20);
        let middle = parse("Mouse2").unwrap();
        for id in [7, 12, 20] {
            assert!(!global_at(middle, || windows.contains(id)));
        }
        for id in [0, 8, 16] {
            assert!(global_at(middle, || windows.contains(id)));
        }
        windows.remove(&first);
        assert!(global_at(middle, || windows.contains(12)));
        assert!(!global_at(middle, || windows.contains(20)));
        let replacement = windows.add(20);
        windows.remove(&second);
        assert!(windows.contains(20));
        windows.remove(&replacement);
        assert!(!windows.contains(20));
        assert!(windows.contains(7));
    }

    #[test]
    fn x11_recognizes_nested_history_and_deferred_pins_without_reviving_closed_ones() {
        let windows = local::Windows::new();
        let _history = windows.add(5);
        let pending = windows.add(0);
        assert!(x11_local_hit(&windows, 5, |_| panic!("direct hit")));
        assert!(x11_local_hit(&windows, 3, |id| Some(id + 1)));
        assert!(!x11_local_hit(&windows, 0, |_| panic!("root background")));
        assert!(!x11_local_hit(&windows, 7, |_| Some(0)));
        assert!(!x11_local_hit(&windows, 7, |_| None));
        assert!(!x11_local_hit(&windows, 7, Some));
        pending.store(8, Ordering::Release);
        assert!(x11_local_hit(&windows, 7, |id| Some(id + 1)));
        windows.remove(&pending);
        pending.store(9, Ordering::Release);
        assert!(!x11_local_hit(&windows, 9, |_| Some(0)));
    }

    #[test]
    fn native_mouse_buttons_agree_for_middle_and_side_keys() {
        for (native, x11) in [(0, 1), (1, 3), (2, 2), (3, 8), (4, 9), (5, 10), (31, 36)] {
            assert_eq!(x11_button(x11), Some(native));
        }
        for ignored in [0, 4, 5, 6, 7, 37, u32::MAX] {
            assert_eq!(x11_button(ignored), None);
        }
        assert_eq!(xbutton(0x0001_0000), Some(3));
        assert_eq!(xbutton(0x0002_ffff), Some(4));
        for ignored in [0, 1, 2, 0x0003_0000, u32::MAX] {
            assert_eq!(xbutton(ignored), None);
        }
    }

    #[test]
    fn side_buttons_require_exact_modifiers_and_only_probe_the_chosen_key() {
        for button in 2..=4 {
            let chord = parse(&format!("Mouse{button}")).unwrap();
            assert!(chord.matches(button, 0, |_| panic!("no key requested")));
            assert!(!chord.matches(button, SHIFT, |_| panic!("unexpected key query")));
        }
        let chord = parse("Shift+KeyD+Mouse3").unwrap();
        assert!(!chord.matches(4, SHIFT, |_| panic!("wrong button")));
        assert!(!chord.matches(3, SHIFT | ALT, |_| panic!("extra modifier")));
        assert!(!chord.matches(3, 0, |_| panic!("missing modifier")));
        assert!(!chord.matches(3, SHIFT, |_| false));
        assert!(chord.matches(3, SHIFT, |key| key == b'D'));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_propagates_system_failures_and_maps_physical_keys() {
        assert!(native::check_status(0).is_ok());
        assert!(
            native::check_status(1)
                .unwrap_err()
                .to_string()
                .contains("辅助功能")
        );
        for status in [2, 3, 4, 5, -1] {
            assert!(native::check_status(status).is_err());
        }
        assert_eq!(native::code(b'A'), 0);
        assert_eq!(native::code(b'V'), 9);
        assert_eq!(native::code(b'1'), 18);
        assert_eq!(native::code(b'0'), 29);
    }

    #[test]
    fn parse_mouse_chords_without_recording_other_keys() {
        assert_eq!(
            parse("Command+Shift+KeyA+Mouse3").unwrap(),
            Chord {
                button: 3,
                modifiers: COMMAND | SHIFT,
                key: Some(b'A')
            }
        );
        assert_eq!(
            parse("Ctrl+Mouse2").unwrap(),
            Chord {
                button: 2,
                modifiers: CONTROL,
                key: None
            }
        );
        assert_eq!(parse("Alt+Digit1+Mouse0").unwrap().key, Some(b'1'));
        assert_eq!(parse("Mouse31").unwrap().button, 31);
        assert!(validate("").is_ok());
        for invalid in [
            "Mouse0",
            "Mouse1",
            "Mouse32",
            "Mouse2+Mouse3",
            "Shift+Shift+Mouse2",
            "KeyA+KeyB+Mouse2",
            "Control+Ctrl+Mouse1",
            "Alt+Mouse-1",
            "KeyL",
            "KeyL+Mouse2+",
            "Digit10+Mouse2",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }
}
