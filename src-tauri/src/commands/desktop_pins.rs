//! Desktop pins live only for the session. A pin owns a clip ID, never a
//! second copy of a full-size image or another row in the history database.
use super::*;
use crate::{model::Clip, store::PinRevision};
use std::collections::BTreeMap;
use tauri::{EventTarget, Listener, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

const PREFIX: &str = "desktop-pin-";
const HEIGHT: f64 = 124.; // .card in style.css

pub(super) fn item(label: &str) -> Option<i64> {
    let suffix = label.strip_prefix(PREFIX)?;
    let id: i64 = suffix.parse().ok()?;
    (id > 0 && suffix == id.to_string()).then_some(id)
}
fn label(id: i64) -> String {
    format!("{PREFIX}{id}")
}

#[derive(Default)]
pub(super) struct Pins {
    // Only workers take this lock. Never block a window callback on a worker
    // that might itself be waiting for the UI thread to create a window.
    operation: Mutex<()>,
    open: Mutex<PinSet>,
}

#[derive(Default)]
struct PinSet {
    displayed: BTreeMap<i64, (PinRevision, bool)>,
    // Selection order is independent of history order and window placement.
    selected: Vec<i64>,
}

impl PinSet {
    fn deselect(&mut self, id: i64) -> bool {
        let Some(index) = self.selected.iter().position(|&entry| entry == id) else {
            return false;
        };
        self.selected.remove(index);
        true
    }

    fn select(&mut self, owner: i64, action: &str) -> Result<bool> {
        ensure!(
            self.displayed.contains_key(&owner),
            "此操作仅适用于桌面片段"
        );
        match action {
            "get" => return Ok(false),
            "clear" if self.selected.is_empty() => return Ok(false),
            "clear" => self.selected.clear(),
            "toggle" => {
                if !self.deselect(owner) {
                    self.selected.push(owner);
                }
            }
            _ => anyhow::bail!("无效的片段操作"),
        }
        Ok(true)
    }

    fn close(&mut self, id: i64) -> Option<bool> {
        self.displayed.remove(&id)?;
        Some(self.deselect(id))
    }
}

impl Pins {
    pub(super) fn ids(&self) -> Vec<i64> {
        self.open
            .lock()
            .unwrap()
            .displayed
            .keys()
            .copied()
            .collect()
    }
    pub(super) fn count(&self) -> usize {
        self.open.lock().unwrap().displayed.len()
    }

    fn read(&self, store: &Store, id: i64, current: &str) -> Result<Clip> {
        let clip = store.pin_card(id, current)?;
        let revision = store.pin_revision(id)?.context("找不到片段")?;
        if let Some(slot) = self.open.lock().unwrap().displayed.get_mut(&id) {
            *slot = (revision, clip.current);
        }
        Ok(clip)
    }

    pub(crate) fn validate_selection(&self, store: &Store, owner: i64, ids: &[i64]) -> Result<()> {
        let pins = self.open.lock().unwrap();
        ensure!(
            ids.len() >= 2 && ids.contains(&owner) && ids == pins.selected,
            crate::selection::INVALID_SELECTION
        );
        for &id in ids {
            Self::validate_revision(&pins, store, id)?;
        }
        Ok(())
    }

    fn validate_revision(pins: &PinSet, store: &Store, id: i64) -> Result<()> {
        let revision = store.pin_revision(id)?.context("找不到片段")?;
        ensure!(
            pins.displayed
                .get(&id)
                .is_some_and(|(shown, _)| shown == &revision),
            "片段已更新，请确认内容后再点击"
        );
        Ok(())
    }

    pub(super) fn draft(&self, store: &Store, id: i64) -> Result<Draft> {
        Self::validate_revision(&self.open.lock().unwrap(), store, id)?;
        clip_draft(store, id)
    }

    fn notify(&self, app: &AppHandle) {
        let _ = app.emit_to(
            EventTarget::webview_window("main"),
            "desktop-pins-changed",
            self.ids(),
        );
        update_tray(app);
    }

    fn notify_selection(app: &AppHandle) {
        let handle = app.clone();
        // Read the latest order on the UI thread. A pin may close while an
        // earlier toggle is waiting in the queue. Never keep a pin lock while
        // dispatching window operations or JavaScript events.
        let _ = app.run_on_main_thread(move || {
            let state = handle.state::<Arc<AppState>>();
            let selected = state.pins.open.lock().unwrap().selected.clone();
            for id in state.pins.ids() {
                let Some(pin) = handle.get_webview_window(&label(id)) else {
                    continue;
                };
                #[cfg(target_os = "macos")]
                if let Ok(raw) = pin.ns_window() {
                    unsafe extern "C" {
                        fn ggg_set_pin_export(window: *mut std::ffi::c_void, enabled: bool);
                    }
                    // SAFETY: Tauri owns this live NSWindow on the AppKit thread.
                    unsafe {
                        ggg_set_pin_export(raw, selected.len() >= 2 && selected.contains(&id))
                    };
                }
                let _ = pin.emit_to(
                    EventTarget::webview_window(pin.label()),
                    "desktop-pin-selection",
                    &selected,
                );
            }
        });
    }

    pub(super) fn destroyed(&self, app: &AppHandle, id: i64) {
        let changed = self.open.lock().unwrap().close(id);
        if let Some(deselected) = changed {
            if deselected {
                Self::notify_selection(app);
            }
            self.notify(app);
        }
    }
}

pub(super) fn watch(app: &AppHandle) {
    let handle = app.clone();
    app.listen("history-changed", move |_| {
        let state = handle.state::<Arc<AppState>>().inner().clone();
        if state.pins.count() == 0 {
            return;
        }
        let app = handle.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _guard = state.pins.operation.lock().unwrap();
            // Compare only lightweight metadata, even when a large image or
            // rich text clip is pinned. Emit no content on the event bus.
            let changes = {
                let current = state.current.lock().unwrap().clone();
                let store = state.store.lock().unwrap();
                let pins = state.pins.open.lock().unwrap();
                pins.displayed
                    .iter()
                    .filter_map(|(&id, (old, was_current))| {
                        let latest = store.pin_revision(id).ok()?;
                        let changed = latest.as_ref().is_none_or(|rev| {
                            rev != old || rev.current(id, &current) != *was_current
                        });
                        changed.then_some((id, latest.is_some()))
                    })
                    .collect::<Vec<_>>()
            };
            for (id, exists) in changes {
                if let Some(win) = app.get_webview_window(&label(id)) {
                    if exists {
                        let _ = win.emit_to(
                            EventTarget::webview_window(win.label()),
                            "desktop-pin-refresh",
                            (),
                        );
                    } else {
                        let _ = win.destroy();
                    }
                }
            }
        });
    });
}

#[derive(Serialize)]
pub(super) struct PinView {
    clip: Clip,
    settings: Settings,
}

#[tauri::command]
pub(super) async fn desktop_pin_view(
    window: WebviewWindow,
    state: Desktop<'_>,
) -> CommandResult<PinView> {
    let id = item(window.label()).ok_or_else(|| "此操作仅适用于桌面片段".to_owned())?;
    let state = state.inner().clone();
    blocking(move || {
        let current = state.current.lock().unwrap().clone();
        let settings = state.preferences.read().unwrap().settings.clone();
        let clip = state
            .pins
            .read(&state.store.lock().unwrap(), id, &current)?;
        Ok(PinView { clip, settings })
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PinContext {
    categories: Vec<Category>,
    append_id: Option<i64>,
}

#[tauri::command]
pub(super) async fn desktop_pin_context(
    window: WebviewWindow,
    state: Desktop<'_>,
) -> CommandResult<PinContext> {
    item(window.label()).ok_or_else(|| "此操作仅适用于桌面片段".to_owned())?;
    // Opening a native popup can temporarily make its owner the foreground
    // window. Remember the recipient before that happens.
    if let Some(target) = platform::foreground() {
        *state.target.lock().unwrap() = Some(target);
    }
    let store = state.store.clone();
    let categories = blocking(move || store.lock().unwrap().categories()).await?;
    let append_id = state.append.lock().unwrap().and_then(|s| s.entry);
    Ok(PinContext {
        categories,
        append_id,
    })
}

#[tauri::command]
pub(super) async fn desktop_pin_editor(
    app: AppHandle,
    window: WebviewWindow,
    action: String,
) -> CommandResult<()> {
    let id = item(window.label()).ok_or_else(|| "此操作仅适用于桌面片段".to_owned())?;
    if !matches!(action.as_str(), "rename" | "edit") {
        return Err("无效的片段操作".into());
    }
    show_panel(&app, false);
    app.emit_to(
        EventTarget::webview_window("main"),
        "desktop-pin-editor",
        (id, action),
    )
    .map_err(ui_error)
}

#[tauri::command]
pub(super) async fn pin_to_desktop(
    app: AppHandle,
    window: WebviewWindow,
    state: Desktop<'_>,
    id: i64,
    width: u32,
) -> CommandResult<()> {
    if window.label() != "main" || id <= 0 {
        return Err("请选择历史片段".into());
    }
    let state = state.inner().clone();
    blocking(move || {
        let _guard = state.pins.operation.lock().unwrap();
        let revision = state
            .store
            .lock()
            .unwrap()
            .pin_revision(id)?
            .context("找不到片段")?;
        let name = label(id);
        if let Some(pin) = app.get_webview_window(&name) {
            // Preserve a manually dragged position unless the monitor was detached.
            if pin.current_monitor()?.is_none() {
                position(&app, &window, &pin)?;
            }
            if pin.is_minimized()? {
                pin.unminimize()?;
            }
            platform::show_desktop_pin(&pin)?;
            pin.emit_to(
                EventTarget::webview_window(pin.label()),
                "desktop-pin-refresh",
                (),
            )?;
            return Ok(());
        }
        let url = WebviewUrl::App("index.html?pane=desktop-pin".into());
        let builder = WebviewWindowBuilder::new(&app, name, url)
            .title("GGGclip")
            .inner_size(f64::from(width.clamp(180, 1600)), HEIGHT)
            .decorations(false)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            // On Windows Tao adds opaque side and bottom insets to an
            // undecorated window with a native shadow.
            .shadow(!cfg!(target_os = "windows"))
            .always_on_top(true)
            .skip_taskbar(true)
            .focusable(false)
            .focused(false)
            .accept_first_mouse(true)
            .visible(false)
            .disable_drag_drop_handler();
        #[cfg(not(target_os = "macos"))]
        let builder = builder.transparent(true);
        let pin = builder.build()?;
        crate::mouse::reserve_middle(&pin);
        let current = revision.current(id, &state.current.lock().unwrap());
        // A fast WebView can already have read its first (newer) revision.
        state
            .pins
            .open
            .lock()
            .unwrap()
            .displayed
            .entry(id)
            .or_insert((revision, current));
        let show = || -> tauri::Result<()> {
            #[cfg(target_os = "windows")]
            round_pin(&pin)?;
            position(&app, &window, &pin)?;
            platform::show_desktop_pin(&pin)
        };
        if let Err(error) = show() {
            let _ = pin.destroy();
            state.pins.destroyed(&app, id);
            return Err(error.into());
        }
        state.pins.notify(&app);
        Ok(())
    })
    .await
}

// Match the 12px .card radius on the native window as well. This also
// excludes the transparent corners from hit testing on Windows 10 and 11.
#[cfg(target_os = "windows")]
fn pin_region(size: tauri::PhysicalSize<u32>) -> windows_sys::Win32::Graphics::Gdi::HRGN {
    use windows_sys::Win32::Graphics::Gdi::CreateRoundRectRgn;
    // The fixed logical height tracks fractional monitor DPI. Without a
    // frame or shadow the client size is the entire physical window.
    let diameter = (24. * f64::from(size.height) / HEIGHT).round() as i32;
    // SAFETY: Only integer dimensions are passed. The caller owns the HRGN.
    unsafe {
        CreateRoundRectRgn(
            0,
            0,
            size.width as i32 + 1,
            size.height as i32 + 1,
            diameter,
            diameter,
        )
    }
}

#[cfg(target_os = "windows")]
fn round_pin(pin: &WebviewWindow) -> tauri::Result<()> {
    use std::cell::Cell;
    use tauri::{PhysicalSize, WindowEvent};
    use windows_sys::Win32::Graphics::Gdi::{DeleteObject, SetWindowRgn};

    let hwnd = pin.hwnd()?.0 as usize;
    let previous = Cell::new(None);
    let apply = move |size: PhysicalSize<u32>| {
        if size.width == 0 || size.height == 0 || previous.replace(Some(size)) == Some(size) {
            return;
        }
        let region = pin_region(size);
        // SAFETY: This callback is bound to this pin's lifetime. On success
        // Windows takes ownership of the region, including when replacing it.
        if region.is_null() || unsafe { SetWindowRgn(hwnd as _, region, 1) } == 0 {
            if !region.is_null() {
                // SAFETY: A failed SetWindowRgn leaves us owning the region.
                unsafe { DeleteObject(region) };
            }
            // WebView transparency still applies. Retry on the next resize.
            previous.set(None);
        }
    };
    apply(pin.outer_size()?);
    pin.on_window_event(move |event| {
        if let WindowEvent::Resized(size) = event {
            apply(*size);
        }
    });
    Ok(())
}

#[tauri::command]
pub(super) async fn close_desktop_pin(
    app: AppHandle,
    window: WebviewWindow,
    state: Desktop<'_>,
    id: Option<i64>,
) -> CommandResult<()> {
    let id = match (window.label(), id) {
        ("main", Some(id)) if id > 0 => id,
        (name, None) => item(name).ok_or_else(|| "此操作仅适用于桌面片段".to_owned())?,
        _ => return Err("桌面片段不匹配".into()),
    };
    let state = state.inner().clone();
    blocking(move || {
        let _guard = state.pins.operation.lock().unwrap();
        if let Some(pin) = app.get_webview_window(&label(id)) {
            pin.destroy()?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub(super) async fn desktop_pin_selection(
    window: WebviewWindow,
    app: AppHandle,
    state: Desktop<'_>,
    action: String,
) -> CommandResult<Vec<i64>> {
    let id = item(window.label()).ok_or_else(|| "此操作仅适用于桌面片段".to_owned())?;
    let state = state.inner().clone();
    blocking(move || {
        // The first get may arrive while the new window is still being built.
        let _guard = state.pins.operation.lock().unwrap();
        let mut pins = state.pins.open.lock().unwrap();
        let changed = pins.select(id, &action)?;
        let selected = pins.selected.clone();
        drop(pins);
        if changed {
            Pins::notify_selection(&app);
        }
        Ok(selected)
    })
    .await
}

#[tauri::command]
pub(super) async fn recall_selected_pins(
    window: WebviewWindow,
    app: AppHandle,
    state: Desktop<'_>,
    ids: Vec<i64>,
) -> CommandResult<()> {
    let owner = item(window.label()).ok_or_else(|| "此操作仅适用于桌面片段".to_owned())?;
    let state = state.inner().clone();
    blocking(move || {
        let _guard = state.pins.operation.lock().unwrap();
        state
            .pins
            .validate_selection(&state.store.lock().unwrap(), owner, &ids)?;
        let mut failed = false;
        for id in ids {
            if let Some(pin) = app.get_webview_window(&label(id))
                && pin.destroy().is_err()
            {
                failed = true;
            }
        }
        ensure!(!failed, "部分桌面片段未能回收，请重试");
        Ok(())
    })
    .await
}

#[tauri::command]
pub(super) async fn recall_desktop_pins(app: AppHandle) -> CommandResult<()> {
    blocking(move || recall(&app)).await
}

pub(super) fn recall(app: &AppHandle) -> Result<()> {
    let state = app.state::<Arc<AppState>>();
    let _guard = state.pins.operation.lock().unwrap();
    let mut failed = false;
    for (name, pin) in app.webview_windows() {
        if item(&name).is_some() && pin.destroy().is_err() {
            failed = true;
        }
    }
    ensure!(!failed, "部分桌面片段未能回收，请重试");
    Ok(())
}

#[tauri::command]
pub(super) async fn paste_desktop_pin(
    app: AppHandle,
    window: WebviewWindow,
    state: Desktop<'_>,
) -> CommandResult<String> {
    let id = item(window.label()).ok_or_else(|| "此操作仅适用于桌面片段".to_owned())?;
    write_clip(app, window, state.inner().clone(), id, CopyIntent::Desktop).await
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}
impl Rect {
    fn window(win: &WebviewWindow) -> tauri::Result<Self> {
        let pos = win.outer_position()?;
        let size = win.outer_size()?;
        Ok(Self {
            x: pos.x,
            y: pos.y,
            w: size.width as i32,
            h: size.height as i32,
        })
    }
    fn overlaps(self, other: Self, gap: i32) -> bool {
        self.x < other.x + other.w + gap
            && other.x < self.x + self.w + gap
            && self.y < other.y + other.h + gap
            && other.y < self.y + self.h + gap
    }
}

// Prefer a column next to history, then the other side and the remaining
// desktop. Never move earlier pins. Cascade only if there is no empty slot.
fn slot(area: Rect, main: Rect, pins: &[Rect], w: i32, h: i32, gap: i32) -> PhysicalPosition<i32> {
    let right = area.x + (area.w - w).max(0);
    let bottom = area.y + (area.h - h).max(0);
    let start = main.y.clamp(area.y, bottom);
    let x0 = main.x + main.w + gap;
    let x1 = main.x - w - gap;
    let stride = (w + gap) as usize;
    let xs = (x0..=right)
        .step_by(stride)
        .chain((area.x..=x1).rev().step_by(stride))
        .chain((area.x..=right).step_by(stride))
        .chain([right]);
    // A different DPI, window frame or manual move can put an existing
    // pin a pixel beyond a nominal row. Start at its real bottom edge
    // instead of skipping a whole row. Fill downward, then upward.
    let mut ys = vec![start, area.y, bottom];
    for r in pins.iter().chain([&main]) {
        ys.extend([r.y + r.h + gap, r.y - h - gap]);
    }
    ys.retain(|&y| y >= area.y && y <= bottom);
    ys.sort_unstable_by_key(|&y| (y < start, y.abs_diff(start)));
    ys.dedup();
    let mut backup = None;
    for x in xs.filter(|x| *x >= area.x && *x <= right) {
        for &y in &ys {
            let next = Rect { x, y, w, h };
            if pins.iter().any(|p| next.overlaps(*p, gap)) {
                continue;
            }
            let pos = PhysicalPosition::new(x, y);
            if !next.overlaps(main, gap) {
                return pos;
            }
            backup.get_or_insert(pos);
        }
    }
    backup.unwrap_or_else(|| {
        let offset = (pins.len() % 10) as i32 * gap * 3;
        PhysicalPosition::new((area.x + offset).min(right), (area.y + offset).min(bottom))
    })
}

fn position(app: &AppHandle, main: &WebviewWindow, pin: &WebviewWindow) -> tauri::Result<()> {
    if platform::wayland() {
        return Ok(());
    }
    let Some(monitor) = main.current_monitor()?.or(app.primary_monitor()?) else {
        return Ok(());
    };
    let area = monitor.work_area();
    let desktop = Rect {
        x: area.position.x,
        y: area.position.y,
        w: area.size.width as i32,
        h: area.size.height as i32,
    };
    let scale = monitor.scale_factor();
    let size = pin
        .outer_size()?
        .to_logical::<f64>(pin.scale_factor()?)
        .to_physical::<i32>(scale);
    let pins = app
        .webview_windows()
        .into_iter()
        .filter(|(name, _)| item(name).is_some() && name != pin.label())
        .filter_map(|(_, win)| Rect::window(&win).ok())
        .collect::<Vec<_>>();
    pin.set_position(slot(
        desktop,
        Rect::window(main)?,
        &pins,
        size.width,
        size.height,
        (10. * scale).round().max(1.) as i32,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_only_recognizes_desktop_clip_windows() {
        for id in [1, 51, i64::MAX] {
            assert_eq!(item(&label(id)), Some(id));
        }
        for name in [
            "main",
            "preview",
            "settings",
            "sharing",
            "desktop-pin-",
            "desktop-pin-01",
            "desktop-pin--1",
            "desktop-pin-+2",
            "desktop-pin-0",
            "desktop-pin-4/settings",
        ] {
            assert_eq!(item(name), None);
        }
    }

    #[test]
    fn desktop_paste_is_an_explicit_action_independent_of_history_auto_paste() {
        for setting in [false, true] {
            assert!(CopyIntent::Desktop.should_paste(setting));
            assert_eq!(CopyIntent::History.should_paste(setting), setting);
            assert!(!CopyIntent::Copy.should_paste(setting));
        }
    }

    fn display(pins: &Pins, store: &Store, id: i64) -> Result<()> {
        pins.open
            .lock()
            .unwrap()
            .displayed
            .insert(id, (store.pin_revision(id)?.unwrap(), false));
        Ok(())
    }

    #[test]
    fn desktop_selection_tracks_click_order_and_closes_only_selected_pins() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let pins = Pins::default();
        let a = store.capture(&Draft::plain("a".into())?, None)?;
        let b = store.capture(&Draft::plain("b".into())?, None)?;
        let c = store.capture(&Draft::plain("c".into())?, None)?;
        for id in [a, b, c] {
            display(&pins, &store, id)?;
        }
        let select = |id, action| pins.open.lock().unwrap().select(id, action);
        assert!(!select(a, "get")?);
        assert!(select(0, "toggle").is_err());
        assert!(select(a, "unknown").is_err());
        assert!(select(c, "toggle")?);
        assert!(pins.validate_selection(&store, c, &[c]).is_err());
        assert!(select(a, "toggle")?);
        pins.validate_selection(&store, a, &[c, a])?;
        assert!(pins.validate_selection(&store, c, &[a, c]).is_err());
        assert!(pins.validate_selection(&store, b, &[c, a]).is_err());
        assert!(pins.validate_selection(&store, c, &[c, c]).is_err());
        assert!(select(c, "toggle")?);
        assert!(select(c, "toggle")?);
        pins.validate_selection(&store, c, &[a, c])?;
        assert!(select(b, "clear")?);
        assert!(!select(a, "clear")?);
        assert!(select(a, "toggle")?);
        assert!(select(c, "toggle")?);
        for id in [a, c] {
            assert_eq!(pins.open.lock().unwrap().close(id), Some(true));
            assert!(pins.validate_selection(&store, a, &[a, c]).is_err());
            assert!(select(id, "toggle").is_err());
            assert!(store.pin_revision(id)?.is_some());
        }
        assert!(pins.open.lock().unwrap().selected.is_empty());
        assert_eq!(pins.ids(), [b]);
        Ok(())
    }

    #[test]
    fn desktop_group_requires_every_displayed_revision_until_refresh() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let pins = Pins::default();
        let a = store.capture(&Draft::plain("one".into())?, None)?;
        let b = store.capture(&Draft::plain("two".into())?, None)?;
        for id in [a, b] {
            display(&pins, &store, id)?;
            pins.open.lock().unwrap().select(id, "toggle")?;
        }
        assert!(pins.read(&store, b, &format!("id:{b}"))?.current);
        pins.validate_selection(&store, a, &[a, b])?;
        store.pin(b)?;
        assert!(pins.validate_selection(&store, a, &[a, b]).is_err());
        assert!(pins.read(&store, b, "")?.pinned);
        pins.validate_selection(&store, a, &[a, b])?;
        store.edit(b, "changed".into())?;
        assert!(pins.validate_selection(&store, a, &[a, b]).is_err());
        assert_eq!(pins.read(&store, b, "")?.preview, "changed");
        pins.validate_selection(&store, a, &[a, b])?;
        store.delete(b)?;
        assert!(pins.validate_selection(&store, a, &[a, b]).is_err());
        assert_eq!(pins.open.lock().unwrap().close(b), Some(true));
        assert_eq!(pins.open.lock().unwrap().selected, [a]);
        Ok(())
    }

    #[test]
    fn pins_do_not_change_history_order_or_persistent_pin_flags() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let text = "first line\n".repeat(2000);
        let mut rich = Draft::plain(text.clone())?;
        rich.kind = Kind::Html;
        rich.html = Some("<b>first line</b>".into());
        let first = store.capture(&rich, None)?;
        let second = store.capture(&Draft::plain("second".into())?, None)?;
        store.pin(second)?;
        let pins = Pins::default();
        for id in [first, second, first] {
            display(&pins, &store, id)?;
        }
        assert_eq!(pins.ids(), vec![first, second]);
        let view = pins.read(&store, first, &format!("id:{first}"))?;
        assert!(view.current);
        assert!(view.preview.len() < text.len());
        assert_eq!(store.detail(first, "")?.html, rich.html);
        let draft = pins.draft(&store, first)?;
        assert_eq!(draft.text, text);
        assert_eq!(draft.html, rich.html);
        assert_eq!(pins.draft(&store, second)?.text, "second");
        pins.open.lock().unwrap().displayed.clear();
        assert!(pins.draft(&store, first).is_err());
        assert!(!store.detail(first, "")?.clip.pinned);
        assert!(store.detail(second, "")?.clip.pinned);
        assert_eq!(store.detail(first, "")?.text, text);
        Ok(())
    }

    #[test]
    fn stale_or_deleted_contents_cannot_be_pasted_from_a_pin() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let pins = Pins::default();
        let id = store.capture(&Draft::plain("before".into())?, None)?;
        display(&pins, &store, id)?;
        store.edit(id, "after".into())?;
        assert!(pins.draft(&store, id).is_err());
        assert_eq!(pins.read(&store, id, "")?.preview, "after");
        assert_eq!(pins.draft(&store, id)?.text, "after");
        store.rename(id, "new title")?;
        assert!(pins.draft(&store, id).is_err());
        assert_eq!(
            pins.read(&store, id, "")?.title.as_deref(),
            Some("new title")
        );
        store.delete(id)?;
        assert!(store.pin_revision(id)?.is_none());
        assert!(pins.draft(&store, id).is_err());
        Ok(())
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn native_pin_mask_clips_only_the_corners_at_each_dpi() {
        use windows_sys::Win32::Graphics::Gdi::{DeleteObject, PtInRegion};
        for (w, h) in [(261, 124), (326, 155), (392, 186), (522, 248)] {
            let region = pin_region(tauri::PhysicalSize::new(w, h));
            assert!(!region.is_null());
            let (right, bottom) = (w as i32 - 1, h as i32 - 1);
            // SAFETY: The newly created region is owned here until deletion.
            unsafe {
                for x in [0, right] {
                    for y in [0, bottom] {
                        assert_eq!(PtInRegion(region, x, y), 0);
                        assert_ne!(PtInRegion(region, x, bottom / 2), 0);
                        assert_ne!(PtInRegion(region, right / 2, y), 0);
                    }
                }
                DeleteObject(region);
            }
        }
    }

    #[test]
    fn new_pins_pack_against_actual_edges_at_every_scale_and_reuse_gaps() {
        for scale in [1.0, 1.25, 1.5, 1.6, 1.75, 2.0] {
            let px = |points: f64| (points * scale).round() as i32;
            let area = Rect {
                x: 0,
                y: 0,
                w: px(1600.),
                h: px(900.),
            };
            let main = Rect {
                x: px(26.),
                y: px(32.),
                w: px(564.),
                h: px(660.),
            };
            let (w, h, gap) = (px(261.), px(HEIGHT), px(10.));
            let next = |pins: &[Rect]| {
                let pos = slot(area, main, pins, w, h, gap);
                Rect {
                    x: pos.x,
                    y: pos.y,
                    w,
                    h,
                }
            };
            let a = next(&[]);
            assert_eq!((a.x, a.y), (main.x + main.w + gap, main.y));
            // Reproduce both a fractional-DPI rounding difference and an
            // already open pin with the old Windows bottom frame.
            for delta in [0, 1, px(5.)] {
                let a = Rect { h: h + delta, ..a };
                let b = next(&[a]);
                let c = next(&[a, b]);
                assert_eq!((b.x, b.y), (a.x, a.y + a.h + gap));
                assert_eq!((c.x, c.y), (b.x, b.y + b.h + gap));
                assert_eq!(next(&[a, c]), b);
            }
        }
    }

    #[test]
    fn arrangement_avoids_existing_pins_and_handles_left_hand_monitor_and_tiny_work_area() {
        let area = Rect {
            x: -1600,
            y: 22,
            w: 1600,
            h: 900,
        };
        let main = Rect {
            x: -620,
            y: 80,
            w: 564,
            h: 660,
        };
        let mut pins = Vec::new();
        for _ in 0..8 {
            let pos = slot(area, main, &pins, 261, 124, 10);
            let r = Rect {
                x: pos.x,
                y: pos.y,
                w: 261,
                h: 124,
            };
            assert!(r.x >= area.x && r.y >= area.y && r.x + r.w <= 0 && r.y + r.h <= 922);
            assert!(!r.overlaps(main, 0));
            assert!(!pins.iter().any(|p| r.overlaps(*p, 0)));
            pins.push(r);
        }
        let tiny = Rect {
            x: 400,
            y: 900,
            w: 220,
            h: 120,
        };
        assert_eq!(
            slot(tiny, tiny, &pins, 261, 124, 10),
            PhysicalPosition::new(400, 900)
        );
    }
}
