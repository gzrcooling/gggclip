use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char},
    path::Path,
};

unsafe extern "C" {
    fn ggg_quick_look(window: *mut std::ffi::c_void, path: *const c_char) -> bool;
    fn ggg_apple_extras() -> *mut c_char;
    fn ggg_apple_free(value: *mut c_char);
    fn ggg_apple_thumbnail(path: *const c_char, side: isize, video: bool) -> *mut c_char;
    fn ggg_target_paste(pid: i32) -> bool;
}

// Only Swift's strdup results cross the boundary. Copy and release on the calling thread.
fn take(raw: *mut c_char) -> Option<String> {
    if raw.is_null() {
        return None;
    }
    unsafe {
        let value = CStr::from_ptr(raw).to_str().ok().map(str::to_owned);
        ggg_apple_free(raw);
        value
    }
}

pub fn quick_look(window: tauri::WebviewWindow, path: &Path) -> Result<()> {
    let path = CString::new(path.as_os_str().as_encoded_bytes())?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let owner = window.clone();
    window.run_on_main_thread(move || {
        let opened = owner.ns_window().is_ok_and(|raw| {
            // SAFETY: AppKit owns the window and both pointers live through this call.
            unsafe { ggg_quick_look(raw, path.as_ptr()) }
        });
        let _ = tx.send(opened);
    })?;
    ensure!(
        rx.recv().context("文件预览已关闭")?,
        "快速查看失败，请打开原文件"
    );
    Ok(())
}

pub fn extras() -> HashMap<String, String> {
    take(unsafe { ggg_apple_extras() })
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

pub fn thumbnail(path: &Path, card: bool, video: bool) -> Option<String> {
    let path = CString::new(path.to_str()?).ok()?;
    take(unsafe { ggg_apple_thumbnail(path.as_ptr(), if card { 520 } else { 1400 }, video) })
}

pub fn paste(pid: u64) -> Result<()> {
    ensure!(
        unsafe { ggg_target_paste(i32::try_from(pid)?) },
        "请确认回贴目标和辅助功能权限"
    );
    Ok(())
}
