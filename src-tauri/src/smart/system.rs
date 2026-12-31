use serde::Serialize;
use tauri::WebviewWindow;

#[derive(Serialize)]
pub struct TranslationInfo {
    system: bool,
    source: String,
}

#[tauri::command]
pub fn translation_info(text: String) -> TranslationInfo {
    #[cfg(target_os = "macos")]
    {
        TranslationInfo {
            system: objc2::available!(macos = 14.4),
            source: apple::language(&text),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = text;
        TranslationInfo {
            system: false,
            source: String::new(),
        }
    }
}

#[tauri::command]
pub async fn system_translate(
    window: WebviewWindow,
    text: String,
    anchor: [f64; 4],
) -> Result<(), String> {
    if window.label() != "preview"
        || !text.chars().any(char::is_alphabetic)
        || !anchor
            .iter()
            .all(|x| x.is_finite() && x.abs() < 1_000_000.0)
    {
        return Err("无法打开当前翻译面板".into());
    }
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let preview = window.clone();
        window
            .run_on_main_thread(move || {
                let _ = tx.send(apple::present(&preview, &text, anchor));
            })
            .map_err(|_| "无法打开系统翻译")?;
        if rx.await.unwrap_or(false) {
            return Ok(());
        }
    }
    Err("系统翻译需要 macOS 14.4 或更高版本".into())
}

#[cfg(target_os = "macos")]
mod apple {
    use std::{ffi::c_void, sync::OnceLock};
    use tauri::{AppHandle, Emitter, EventTarget, Manager, WebviewWindow};

    static APP: OnceLock<AppHandle> = OnceLock::new();
    unsafe extern "C" {
        fn ggg_translation_language(
            bytes: *const u8,
            count: usize,
            result: *mut u8,
            capacity: usize,
        ) -> usize;
        fn ggg_translation_show(
            window: *mut c_void,
            bytes: *const u8,
            count: usize,
            x: f64,
            y: f64,
            w: f64,
            h: f64,
            copy: extern "C" fn(*const u8, usize),
        ) -> bool;
    }

    pub(super) fn language(text: &str) -> String {
        let mut code = [0_u8; 64];
        let text = super::super::prefix(text, 16384);
        // SAFETY: The Swift recognizer consumes the input and fills at most
        // capacity bytes synchronously. It retains neither buffer.
        let len = unsafe {
            ggg_translation_language(text.as_ptr(), text.len(), code.as_mut_ptr(), code.len())
        };
        String::from_utf8_lossy(code.get(..len).unwrap_or_default()).into_owned()
    }

    extern "C" fn copy(bytes: *const u8, length: usize) {
        if bytes.is_null() || length == 0 {
            return;
        }
        // SAFETY: Swift supplies a UTF-8 array alive for this callback only.
        let text = unsafe { std::slice::from_raw_parts(bytes, length) };
        if let Some(app) = APP.get()
            && let Ok(text) = std::str::from_utf8(text)
        {
            let _ = app.emit_to(
                EventTarget::webview_window("preview"),
                "system-translation-copy",
                text,
            );
        }
    }

    pub(super) fn present(window: &WebviewWindow, text: &str, [x, y, w, h]: [f64; 4]) -> bool {
        if !objc2::available!(macos = 14.4) {
            return false;
        }
        let Ok(handle) = window.ns_window() else {
            return false;
        };
        APP.get_or_init(|| window.app_handle().clone());
        // SAFETY: The window belongs to the calling main thread. Swift makes
        // its own String and only retains the static callback past this call.
        unsafe { ggg_translation_show(handle, text.as_ptr(), text.len(), x, y, w, h, copy) }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn natural_language_bridge_uses_generated_samples() {
        let english =
            super::translation_info("This is a sentence about a meeting tomorrow morning.".into());
        assert_eq!(english.source, "en");
        let chinese = super::translation_info("明天下午三点我们在会议室讨论下周的计划。".into());
        assert!(chinese.source.starts_with("zh"));
        assert!(super::translation_info("123".into()).source.is_empty());
    }
}
