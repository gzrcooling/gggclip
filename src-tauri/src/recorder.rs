//! Local AppKit input runs only while the settings window is recording.
use anyhow::{Context, Result, ensure};
use std::{
    ffi::{CStr, c_char, c_void},
    sync::{OnceLock, mpsc},
};
use tauri::{AppHandle, Emitter, EventTarget, Manager};

static APP: OnceLock<AppHandle> = OnceLock::new();
unsafe extern "C" {
    fn ggg_begin_recording(
        window: *mut c_void,
        mouse: bool,
        session: u32,
        report: extern "C" fn(u32, bool, *const c_char),
    ) -> bool;
    fn ggg_end_recording();
}

extern "C" fn report(session: u32, mouse: bool, raw: *const c_char) {
    if raw.is_null() {
        return;
    }
    // SAFETY: Swift passes a valid temporary C string for this call.
    let value = unsafe { CStr::from_ptr(raw) }.to_string_lossy();
    let kind = if mouse { "mouse" } else { "keyboard" };
    if let Some(app) = APP.get() {
        let _ = app.emit_to(
            EventTarget::webview_window("settings"),
            "shortcut-recorded",
            serde_json::json!({"kind":kind,"value":value,"session":session}),
        );
    }
}

pub fn begin(app: &AppHandle, mouse: bool, session: u32) -> Result<()> {
    let app = APP.get_or_init(|| app.clone());
    let (tx, rx) = mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let started = app
            .get_webview_window("settings")
            .and_then(|w| w.ns_window().ok())
            .is_some_and(|raw| {
                // SAFETY: The pointer is borrowed on the AppKit thread. The recorder holds a weak reference.
                unsafe { ggg_begin_recording(raw, mouse, session, report) }
            });
        let _ = tx.send(started);
    })?;
    ensure!(
        rx.recv().context("设置窗口已关闭")?,
        "请在设置窗口中重新开始录制"
    );
    Ok(())
}

pub fn end(app: &AppHandle) {
    // SAFETY: The monitor is installed and removed on the same main run loop.
    let _ = app.run_on_main_thread(|| unsafe { ggg_end_recording() });
}
