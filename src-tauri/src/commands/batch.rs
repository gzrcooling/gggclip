use super::*;
use crate::selection::{self, INVALID_SELECTION, Part};

fn check_window(state: &AppState, store: &Store, label: &str, ids: &[i64]) -> Result<()> {
    if label != "main" {
        let owner = desktop_pins::item(label).context(INVALID_SELECTION)?;
        state.pins.validate_selection(store, owner, ids)?;
    }
    Ok(())
}

pub(crate) fn read_selection(state: &AppState, label: &str, ids: &[i64]) -> Result<Vec<Part>> {
    let store = state.store.lock().unwrap();
    check_window(state, &store, label, ids)?;
    selection::read(&store, ids)
}

#[tauri::command]
pub(super) async fn existing_selection(
    window: WebviewWindow,
    state: Desktop<'_>,
    ids: Vec<i64>,
) -> CommandResult<Vec<i64>> {
    if window.label() != "main" {
        return Err(INVALID_SELECTION.into());
    }
    let store = state.store.clone();
    blocking(move || store.lock().unwrap().existing_selection(&ids)).await
}

#[tauri::command]
pub(super) async fn selection_action(
    app: AppHandle,
    window: WebviewWindow,
    state: Desktop<'_>,
    ids: Vec<i64>,
    action: String,
    category: Option<i64>,
) -> CommandResult<usize> {
    let task = state.inner().clone();
    let changed = blocking(move || {
        let mut store = task.store.lock().unwrap();
        check_window(&task, &store, window.label(), &ids)?;
        store.selection_action(&ids, &action, category)
    })
    .await?;
    if changed > 0 {
        let _ = app.emit("history-changed", ());
    }
    Ok(changed)
}

#[tauri::command]
pub(super) async fn copy_selection(
    app: AppHandle,
    window: WebviewWindow,
    state: Desktop<'_>,
    ids: Vec<i64>,
) -> CommandResult<String> {
    if state.pasting.swap(true, Ordering::AcqRel) {
        return Err("上一次回贴还未完成".into());
    }
    let guard = PasteGuard(&state.pasting);
    let task = state.inner().clone();
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(ui_error)?
        .join("DraggedImages");
    blocking(move || {
        let parts = read_selection(&task, window.label(), &ids)?;
        crate::drag_out::copy_selection(&task, parts, &cache)
    })
    .await?;
    drop(guard);
    let _ = app.emit("history-changed", ());
    Ok("已复制".into())
}

// Never paste as a side effect of a cancelled drag. The user explicitly
// requests this command from the panel, a context menu or a selected pin.
#[tauri::command]
pub(super) async fn paste_selection(
    app: AppHandle,
    window: WebviewWindow,
    state: Desktop<'_>,
    ids: Vec<i64>,
    automatic: Option<bool>,
) -> CommandResult<String> {
    // A key release can race a settings event in the panel. Respect the
    // current preference before activating any external target.
    if automatic.unwrap_or(false) && !state.preferences.read().unwrap().settings.auto_paste {
        return copy_selection(app, window, state, ids).await;
    }
    if restart_required() {
        return Err("请退出旧进程并重新启动 GGGclip".into());
    }
    if !accessibility_granted() {
        return Err("粘贴所选卡片需要辅助功能权限".into());
    }
    if platform::wayland() {
        return Err("当前 Wayland 会话不支持自动粘贴，请使用合并复制".into());
    }
    if state.pasting.swap(true, Ordering::AcqRel) {
        return Err("上一次回贴还未完成".into());
    }
    let guard = PasteGuard(&state.pasting);
    #[cfg(target_os = "macos")]
    let press = platform::left_press_count();
    let label = window.label().to_owned();
    let panel = label == "main";
    let target = match platform::foreground() {
        Some(active) if !panel => Some(active),
        None if platform::is_own_foreground() => state.target.lock().unwrap().clone(),
        _ => None,
    }
    .ok_or("请先在目标应用中选中输入位置")?;
    let task = state.inner().clone();
    let result = blocking(move || {
        let drafts = selection::paste_plan(read_selection(&task, &label, &ids)?)?;
        let guard_gesture = || -> Result<()> {
            // Switching chats within one Mac app does not change its PID.
            #[cfg(target_os = "macos")]
            ensure!(platform::left_press_count() == press, "回贴目标已改变");
            Ok(())
        };
        guard_gesture()?;
        if platform::is_own_foreground() {
            platform::activate(&target);
        }
        for _ in 0..20 {
            guard_gesture()?;
            if platform::is_target(&target) {
                let mut writer = task.clipboard.lock().unwrap();
                ensure!(platform::is_target(&target), "回贴目标已改变");
                writer.paste_sequence(&drafts, || {
                    guard_gesture()?;
                    platform::paste(&target)
                })?;
                drop(writer);
                let store = task.store.lock().unwrap();
                for id in ids {
                    let _ = store.used(id);
                }
                return Ok("已回贴".to_owned());
            }
            ensure!(platform::foreground().is_none(), "回贴目标已改变");
            std::thread::sleep(Duration::from_millis(25));
        }
        anyhow::bail!("回贴目标未获得焦点")
    })
    .await;
    drop(guard);
    clipboard::refresh(&state);
    if result.is_ok() {
        if panel
            && !state.preferences.read().unwrap().settings.always_on_top
            && !window.is_focused().unwrap_or(false)
        {
            let _ = hide_history(&window);
        }
        let _ = app.emit("history-changed", ());
    }
    result
}

// Only the drop view can authorize this. Use the exact window and the
// payload captured at drag start, never a previously focused application.
#[cfg(target_os = "macos")]
pub(crate) async fn paste_ding_drop(
    state: Arc<AppState>,
    dest: crate::drag_out::Destination,
    press: u32,
    input: Vec<Part>,
) -> CommandResult<()> {
    const CHANGED: &str = "钉钉输入位置已变化，已停止填入";
    if restart_required() {
        return Err("请退出旧进程并重新启动 GGGclip".into());
    }
    if !accessibility_granted() {
        return Err("请允许 GGGclip 使用辅助功能后再拖到钉钉".into());
    }
    if state.pasting.swap(true, Ordering::AcqRel) {
        return Err("上一次回贴还未完成".into());
    }
    let guard = PasteGuard(&state.pasting);
    let task = state.clone();
    let result = blocking(move || {
        let target = Target {
            id: u64::try_from(dest.pid)?,
            source: None,
            source_id: Some("com.alibaba.DingTalkMac".to_owned()),
        };
        let valid = || platform::left_press_count() == press;
        ensure!(valid(), CHANGED);
        if !platform::is_target(&target) {
            platform::activate(&target);
        }
        // Let AppKit finish dismissing the drag before requesting focus.
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(25));
            ensure!(valid(), CHANGED);
            if platform::is_target(&target) {
                break;
            }
        }
        ensure!(platform::is_target(&target) && valid(), CHANGED);
        if !dest.is_editor(true) {
            std::thread::sleep(Duration::from_millis(30));
            ensure!(valid() && dest.is_editor(false), "请拖到钉钉的输入框内");
        }
        let drafts = selection::paste_plan(input)?;
        let mut writer = task.clipboard.lock().unwrap();
        ensure!(valid() && platform::is_target(&target), CHANGED);
        writer.paste_sequence(&drafts, || {
            let version = platform::clipboard_version();
            ensure!(valid() && dest.is_editor(false) && valid(), CHANGED);
            ensure!(
                version.is_some() && version == platform::clipboard_version(),
                "剪贴板已变更，已取消粘贴"
            );
            platform::paste(&target)
        })
    })
    .await;
    drop(guard);
    clipboard::refresh(&state);
    result
}
