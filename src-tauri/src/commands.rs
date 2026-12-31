use crate::{
    clipboard::{self, Writer},
    credentials::{self, Preferences},
    model::{self, Category, Detail, Draft, Filter, Kind, ModelSettings, Page, Settings},
    platform::{self, Target},
    preview,
    share::{Share, Shares},
    smart,
    store::Store,
};
use anyhow::{Context, Result, anyhow, ensure};
use serde::Serialize;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};
use tauri::{
    AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent,
    ipc::Response,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

mod autostart;
mod batch;
mod desktop_pins;
mod placement;
mod shortcuts;
#[cfg(target_os = "macos")]
pub(crate) use batch::paste_ding_drop;
pub(crate) use batch::read_selection;
pub(crate) use shortcuts::validate_mouse;

pub struct AppState {
    pins: desktop_pins::Pins,
    placement: Mutex<placement::Memory>,
    guide_pending: AtomicBool,
    pub store: Arc<Mutex<Store>>,
    pub preferences: RwLock<Preferences>,
    pub(crate) settings_change: Mutex<()>,
    pub capture_epoch: std::sync::atomic::AtomicU64,
    pub poll: std::sync::OnceLock<std::sync::mpsc::SyncSender<u64>>,
    pub panel_visible: AtomicBool,
    pub pasting: AtomicBool,
    pub(crate) recording: AtomicBool,
    hidden: Mutex<Vec<String>>,
    custom_share: AtomicI64,
    tray: std::sync::OnceLock<TrayControls>,
    pub current: Mutex<String>,
    preview_item: AtomicI64,
    preview_dirty: AtomicBool,
    pub clipboard: Mutex<Writer>,
    pub capture_error: Mutex<Option<String>>,
    pub append: Mutex<Option<clipboard::Append>>,
    pub smart_status: Mutex<smart::Status>,
    pub client: reqwest::Client,
    pub intelligence: smart::Runtime,
    shortcut: Mutex<Option<Shortcut>>,
    shortcut_error: Mutex<Option<String>>,
    pub(crate) target: Mutex<Option<Target>>,
    pub shares: Shares,
}

type Desktop<'a> = State<'a, Arc<AppState>>;
type CommandResult<T> = std::result::Result<T, String>;

fn ui_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(ui_error)?
        .map_err(ui_error)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    guide_pending: bool,
    settings: Settings,
    categories: Vec<Category>,
    capture_error: Option<String>,
    appending: bool,
    append_id: Option<i64>,
    append_until: Option<i64>,
    accessibility: bool,
    restart_required: bool,
    desktop_pins: Vec<i64>,
    shortcut_error: Option<String>,
    mouse_registered: bool,
    mouse_shortcut_error: Option<String>,
    wayland: bool,
    smart: smart::Status,
    has_api_key: bool,
    credential_error: Option<&'static str>,
}

#[tauri::command]
async fn snapshot(state: Desktop<'_>) -> CommandResult<Snapshot> {
    let store = state.store.clone();
    let categories = blocking(move || store.lock().unwrap().categories()).await?;
    let preferences = state.preferences.read().unwrap().clone();
    let append = *state.append.lock().unwrap();
    Ok(Snapshot {
        guide_pending: state.guide_pending.load(Ordering::Acquire),
        mouse_shortcut_error: validate_mouse(
            &preferences.settings.shortcut,
            &preferences.settings.mouse_shortcut,
        )
        .err()
        .map(ui_error),
        settings: preferences.settings,
        categories,
        capture_error: state.capture_error.lock().unwrap().clone(),
        appending: append.is_some(),
        append_id: append.and_then(|item| item.entry),
        append_until: append.map(|item| {
            model::now()
                + item
                    .expires
                    .saturating_duration_since(std::time::Instant::now())
                    .as_millis() as i64
        }),
        accessibility: accessibility_granted(),
        restart_required: restart_required(),
        desktop_pins: state.pins.ids(),
        shortcut_error: state.shortcut_error.lock().unwrap().clone(),
        mouse_registered: crate::mouse::registered(),
        wayland: platform::wayland(),
        smart: state.smart_status.lock().unwrap().clone(),
        has_api_key: preferences.credential.as_ref().is_ok_and(|k| !k.is_empty()),
        credential_error: preferences.credential.err(),
    })
}

#[tauri::command]
async fn list(state: Desktop<'_>, filter: Filter, related: Vec<String>) -> CommandResult<Page> {
    let state = state.inner().clone();
    let ticket = Store::begin_query();
    blocking(move || {
        ensure!(filter.query.len() <= model::MAX_TEXT, "搜索词过长");
        let related = related
            .into_iter()
            .filter(|word| (2..=65).contains(&word.chars().count()))
            .take(8)
            .collect::<Vec<_>>();
        let settings = state.preferences.read().unwrap().settings.clone();
        let current = state.current.lock().unwrap().clone();
        state.store.lock().unwrap().page_latest(
            filter,
            settings.recent_use,
            settings.ocr,
            &current,
            &related,
            ticket,
        )
    })
    .await
}

#[tauri::command]
async fn ai_categories(state: Desktop<'_>, category: i64) -> CommandResult<Vec<String>> {
    let store = state.store.clone();
    blocking(move || store.lock().unwrap().ai_categories(category)).await
}

#[tauri::command]
async fn sources(state: Desktop<'_>, category: i64) -> CommandResult<Vec<(String, String)>> {
    let store = state.store.clone();
    blocking(move || store.lock().unwrap().sources(category)).await
}

#[tauri::command]
async fn detail(window: WebviewWindow, state: Desktop<'_>, id: i64) -> CommandResult<Detail> {
    let state = state.inner().clone();
    blocking(move || {
        if let Some(pin) = desktop_pins::item(window.label()) {
            ensure!(pin == id, "桌面片段不匹配");
        }
        let current = state.current.lock().unwrap().clone();
        state.store.lock().unwrap().detail(id, &current)
    })
    .await
}

#[tauri::command]
async fn clip_image(state: Desktop<'_>, id: i64, thumbnail: bool) -> CommandResult<Response> {
    let state = state.inner().clone();
    blocking(move || {
        let data = state.store.lock().unwrap().image(id)?;
        let data = if thumbnail {
            clipboard::thumbnail(&data, 380)?
        } else {
            data
        };
        Ok(Response::new(data))
    })
    .await
}

#[tauri::command]
async fn app_icon(source: String) -> CommandResult<Response> {
    blocking(move || {
        if source.chars().count() > 256 {
            return Ok(Response::new(Vec::<u8>::new()));
        }
        Ok(Response::new(
            platform::source_icon(&source)?.unwrap_or_default(),
        ))
    })
    .await
}

#[tauri::command]
async fn category_save(
    state: Desktop<'_>,
    id: Option<i64>,
    name: String,
    color: String,
    icon: String,
) -> CommandResult<i64> {
    let state = state.inner().clone();
    blocking(move || {
        state
            .store
            .lock()
            .unwrap()
            .category(id, &name, &color, &icon)
    })
    .await
}

#[tauri::command]
async fn category_suggest(
    app: AppHandle,
    state: Desktop<'_>,
    id: i64,
    name: String,
    symbol: String,
) -> CommandResult<()> {
    let state = state.inner().clone();
    if blocking(move || state.store.lock().unwrap().suggest_icon(id, &name, &symbol)).await? {
        let _ = app.emit("history-changed", ());
    }
    Ok(())
}

#[tauri::command]
async fn category_delete(app: AppHandle, state: Desktop<'_>, id: i64) -> CommandResult<()> {
    let state = state.inner().clone();
    blocking(move || state.store.lock().unwrap().delete_category(id)).await?;
    let _ = app.emit("history-changed", ());
    Ok(())
}

#[tauri::command]
async fn clip_action(
    app: AppHandle,
    state: Desktop<'_>,
    id: i64,
    action: String,
    category: Option<i64>,
    value: Option<String>,
) -> CommandResult<Option<i64>> {
    let state = state.inner().clone();
    if action == "edit" {
        let edited = blocking(move || {
            // Same lock order as capture. A preview must never overwrite an active append.
            let append = state.append.lock().unwrap();
            ensure!(
                append.and_then(|session| session.entry) != Some(id),
                "正在追加复制，结束后再编辑"
            );
            state
                .store
                .lock()
                .unwrap()
                .edit(id, value.context("缺少编辑内容")?)
        })
        .await?;
        let _ = app.emit("history-changed", ());
        let _ = app.emit("edited-clip", (id, edited));
        return Ok(Some(edited));
    }
    let changed = blocking(move || {
        let mut store = state.store.lock().unwrap();
        match action.as_str() {
            "pin" => store.pin(id),
            "delete" => store.delete(id),
            "rename" => store.rename(id, &value.unwrap_or_default()),
            "category" => return store.save_to(id, category.context("缺少分类")?),
            _ => Err(anyhow!("无效的片段操作")),
        }?;
        Ok(Some(id))
    })
    .await?;
    if changed.is_some() {
        let _ = app.emit("history-changed", ());
    }
    Ok(changed)
}

fn clip_draft(store: &Store, id: i64) -> Result<Draft> {
    let detail = store.detail(id, "")?;
    let kind = match detail.clip.kind.as_str() {
        "file" => Kind::File,
        "image" => Kind::Image,
        "link" => Kind::Link,
        "color" => Kind::Color,
        "html" => Kind::Html,
        _ => Kind::Text,
    };
    let image = if kind == Kind::Image {
        Some(clipboard::paste_image(store.image_bytes(id)?)?)
    } else {
        None
    };
    Ok(Draft {
        kind,
        text: detail.text,
        html: detail.html,
        rtf: detail.rtf,
        image,
    })
}

#[tauri::command]
async fn clip_copy(
    app: AppHandle,
    window: WebviewWindow,
    state: Desktop<'_>,
    id: i64,
    paste: bool,
) -> CommandResult<String> {
    let intent = if paste {
        CopyIntent::History
    } else {
        CopyIntent::Copy
    };
    write_clip(app, window, state.inner().clone(), id, intent).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyIntent {
    Copy,
    History,
    Desktop,
}

impl CopyIntent {
    fn should_paste(self, auto: bool) -> bool {
        self == Self::Desktop || self == Self::History && auto
    }
}

async fn write_clip(
    app: AppHandle,
    window: WebviewWindow,
    state: Arc<AppState>,
    id: i64,
    intent: CopyIntent,
) -> CommandResult<String> {
    if state.pasting.swap(true, Ordering::AcqRel) {
        return Err("上一次回贴还未完成".into());
    }
    let _guard = PasteGuard(&state.pasting);
    // Snapshot before decoding a large image or waiting for the database.
    // A focus change during that work must not select another paste recipient.
    let desktop = intent == CopyIntent::Desktop;
    let (target, restore) = if desktop {
        // A desktop pin may outlive its original recipient. Only restore a
        // previous app if GGGclip had the focus at the time of the click.
        match platform::foreground() {
            Some(active) => (Some(active), false),
            None if platform::is_own_foreground() => (state.target.lock().unwrap().clone(), true),
            None => (None, false),
        }
    } else {
        (state.target.lock().unwrap().clone(), true)
    };
    let settings = state.preferences.read().unwrap().settings.clone();
    if desktop && settings.desktop_restore_clipboard {
        if restart_required() {
            return Err("请退出旧进程并重新启动 GGGclip".into());
        }
        if !accessibility_granted() {
            return Err("桌面卡片粘贴需要辅助功能权限".into());
        }
        if platform::wayland() {
            return Err("当前 Wayland 会话不支持自动粘贴，请右键复制".into());
        }
        let target = target.ok_or("请先在目标应用中选中输入位置")?;
        let task = state.clone();
        let result = blocking(move || {
            let draft = task.pins.draft(&task.store.lock().unwrap(), id)?;
            if restore && platform::is_own_foreground() {
                platform::activate(&target);
            }
            for _ in 0..16 {
                match platform::foreground() {
                    Some(active) if active.id == target.id => {
                        let mut writer = task.clipboard.lock().unwrap();
                        writer.paste_preserving(&draft, || platform::paste(&target))?;
                        drop(writer);
                        let _ = task.store.lock().unwrap().used(id);
                        return Ok("已回贴".to_owned());
                    }
                    Some(_) => anyhow::bail!("回贴目标已改变"),
                    None => std::thread::sleep(Duration::from_millis(25)),
                }
            }
            anyhow::bail!("回贴目标未获得焦点")
        })
        .await;
        drop(_guard);
        clipboard::refresh(&state);
        let _ = app.emit("history-changed", ());
        return result;
    }
    let task = state.clone();
    let (version, expected) = blocking(move || {
        let draft = {
            let store = task.store.lock().unwrap();
            if desktop {
                task.pins.draft(&store, id)?
            } else {
                clip_draft(&store, id)?
            }
        };
        let mut writer = task.clipboard.lock().unwrap();
        let expected = writer.write(&draft)?;
        *task.current.lock().unwrap() = format!("id:{id}");
        Ok((writer.serial(), expected))
    })
    .await?;
    let _ = app.emit("history-changed", ());
    if !intent.should_paste(settings.auto_paste) {
        return Ok("已复制".into());
    }
    if restart_required() {
        return Ok("已复制，请退出旧进程并重新启动 GGGclip".into());
    }
    if !accessibility_granted() {
        return Ok("已复制，自动回贴需要辅助功能权限".into());
    }
    let Some(target) = target else {
        return Ok("已复制，请切回原应用粘贴".into());
    };
    if !desktop && !settings.always_on_top {
        hide_history(&window).map_err(ui_error)?;
    }
    let task = state.clone();
    let result = blocking(move || {
        if restore && (!desktop || platform::is_own_foreground()) {
            platform::activate(&target);
        }
        for _ in 0..16 {
            std::thread::sleep(Duration::from_millis(25));
            if version.is_some() && version != platform::clipboard_version() {
                return Ok(false);
            }
            match platform::foreground() {
                Some(app) if app.id == target.id => {}
                Some(_) if desktop => anyhow::bail!("回贴目标已改变"),
                _ => continue,
            }
            let _writer = task.clipboard.lock().unwrap();
            if !paste_matches(version, platform::clipboard_version(), || {
                clipboard::matches(&expected)
            }) {
                return Ok(false);
            }
            platform::paste(&target)?;
            let _ = task.store.lock().unwrap().used(id);
            return Ok(true);
        }
        Err(anyhow!("回贴目标未获得焦点"))
    })
    .await;
    if matches!(result, Ok(true)) {
        let _ = app.emit("history-changed", ());
        Ok("已回贴".into())
    } else {
        if !desktop {
            state.panel_visible.store(true, Ordering::Release);
            let _ = window.show();
            let _ = window.set_focus();
        }
        Ok(if matches!(result, Ok(false)) {
            "剪贴板已变更或无法确认，已取消回贴"
        } else {
            "已复制，请切回原应用粘贴"
        }
        .into())
    }
}
fn paste_matches(
    version: Option<u64>,
    observed: Option<u64>,
    compare: impl FnOnce() -> Result<bool>,
) -> bool {
    match version {
        Some(_) => version == observed,
        None => compare().unwrap_or(false),
    }
}
struct PasteGuard<'a>(&'a AtomicBool);
impl Drop for PasteGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[tauri::command]
async fn copy_text(
    app: AppHandle,
    state: Desktop<'_>,
    text: String,
    capture: Option<bool>,
) -> CommandResult<()> {
    let state = state.inner().clone();
    blocking(move || write_text(&state, text, capture.unwrap_or(false))).await?;
    let _ = app.emit("history-changed", ());
    Ok(())
}

pub(crate) fn write_text(state: &AppState, text: String, capture: bool) -> Result<()> {
    write_with_source(state, text, capture, None)
}
fn write_with_source(
    state: &AppState,
    text: String,
    capture: bool,
    share_path: Option<&str>,
) -> Result<()> {
    ensure!(!state.pasting.load(Ordering::Acquire), "请等待回贴完成");
    let draft = Draft::plain(text)?;
    let mut writer = state.clipboard.lock().unwrap();
    let result = writer.write(&draft);
    let hash = if share_path.is_some() {
        result.context("无法复制分享链接，请稍后重试")?
    } else {
        result?
    };
    *state.current.lock().unwrap() = hash;
    if capture && state.preferences.read().unwrap().settings.capture {
        let stored = state.store.lock().unwrap().capture_with(
            &draft,
            Some("GGGclip"),
            Some("com.ggzrcooling.gggclipboard"),
            share_path,
        );
        let id = if share_path.is_some() {
            stored.context("分享链接已复制，但未能保存到历史")?
        } else {
            stored?
        };
        *state.current.lock().unwrap() = format!("id:{id}");
    }
    Ok(())
}

#[tauri::command]
async fn open_clip(state: Desktop<'_>, id: i64, reveal: bool) -> CommandResult<()> {
    let state = state.inner().clone();
    blocking(move || {
        let detail = state.store.lock().unwrap().detail(id, "")?;
        match detail.clip.kind.as_str() {
            "link" if reveal => {
                let source = detail
                    .clip
                    .share_path
                    .as_deref()
                    .context("没有关联的原文件")?;
                ensure!(Path::new(source).is_absolute(), "原文件路径无效");
                platform::reveal(Path::new(source))?;
            }
            "link" if !reveal => {
                let url = model::web_url(detail.text.trim()).context("链接地址无效")?;
                open::that_detached(url.as_str())?;
            }
            "file" => {
                let path = Path::new(&detail.text);
                ensure!(path.is_absolute() && path.exists(), "原文件已移动或删除");
                if reveal {
                    platform::reveal(path)?;
                } else {
                    open::that_detached(path)?;
                }
            }
            _ => return Err(anyhow!("此片段没有可打开的地址")),
        }
        Ok(())
    })
    .await
}

#[tauri::command]
fn toggle_append(app: AppHandle, state: Desktop<'_>) -> CommandResult<()> {
    change_append(&app, &state);
    Ok(())
}

fn change_append(app: &AppHandle, state: &AppState) {
    let mut append = state.append.lock().unwrap();
    *append = if append.is_some() {
        None
    } else {
        Some(clipboard::Append::new())
    };
    drop(append);
    let _ = app.emit("history-changed", ());
    update_tray(app);
}

#[tauri::command]
async fn open_auxiliary(
    app: AppHandle,
    pane: String,
    item: Option<i64>,
    share: Option<String>,
    toggle: Option<bool>,
) -> CommandResult<()> {
    auxiliary(
        &app,
        &pane,
        item,
        share.as_deref(),
        toggle.unwrap_or_default(),
    )
    .map_err(ui_error)
}

#[tauri::command]
async fn finish_guide(window: WebviewWindow, state: Desktop<'_>) -> CommandResult<()> {
    if window.label() != "settings" {
        return Err("此操作仅适用于设置窗口".into());
    }
    let state = state.inner().clone();
    blocking(move || {
        let app = window.app_handle().clone();
        state
            .store
            .lock()
            .unwrap()
            .set_local_value("guide_pending", None)?;
        if state.guide_pending.swap(false, Ordering::AcqRel) {
            clipboard::start(app.clone(), state);
            update_tray(&app);
        }
        window.close()?;
        show_panel(&app, false);
        Ok(())
    })
    .await
}

#[tauri::command]
fn close_auxiliary(window: WebviewWindow) -> CommandResult<()> {
    if window.label() == "main" {
        return Err("此操作只适用于附属窗口".into());
    }
    window.close().map_err(ui_error)
}

// Finder may replace a bundle while a menu bar process is still running.
// In that case reauthorizing the old process won't fix the disk mismatch.
fn restart_required() -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt;
        static ORIGINAL: std::sync::OnceLock<Option<(PathBuf, u64, u64)>> =
            std::sync::OnceLock::new();
        let Some((path, dev, ino)) = ORIGINAL.get_or_init(|| {
            let path = std::env::current_exe().ok()?;
            let stat = path.metadata().ok()?;
            Some((path, stat.dev(), stat.ino()))
        }) else {
            return false;
        };
        !path
            .metadata()
            .is_ok_and(|stat| stat.dev() == *dev && stat.ino() == *ino)
    }
    #[cfg(not(target_os = "macos"))]
    false
}

#[tauri::command]
fn accessibility_granted() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            fn AXIsProcessTrusted() -> u8;
        }
        // This read-only check does not prompt or change system permissions.
        unsafe { AXIsProcessTrusted() != 0 }
    }
    #[cfg(not(target_os = "macos"))]
    true
}

#[tauri::command]
fn open_accessibility() -> CommandResult<()> {
    if restart_required() {
        return Err("应用已更新，请从菜单栏退出后重新打开 GGGclip".into());
    }
    #[cfg(target_os = "macos")]
    open::that_detached(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
    )
    .map_err(ui_error)?;
    Ok(())
}

fn auxiliary(
    app: &AppHandle,
    pane: &str,
    item: Option<i64>,
    share: Option<&str>,
    toggle: bool,
) -> Result<()> {
    let state = app.state::<Arc<AppState>>();
    if pane == "sharing" {
        ensure!(
            state.preferences.read().unwrap().settings.sharing,
            "文件共享已关闭"
        );
    }
    if pane == "settings"
        && !state.preview_dirty.load(Ordering::Acquire)
        && let Some(window) = app.get_webview_window("preview")
    {
        let _ = window.close();
    }
    if pane == "preview" {
        state.custom_share.store(
            if share == Some("custom") {
                item.unwrap_or(0)
            } else {
                0
            },
            Ordering::Release,
        );
    }
    let preview = if pane == "preview" {
        let id = item.context("缺少预览片段")?;
        Some(state.store.lock().unwrap().detail(id, "")?)
    } else {
        None
    };
    let is_markdown = preview.as_ref().is_some_and(|detail| {
        detail.clip.kind == "file" && preview::markdown(Path::new(&detail.text))
    });
    if pane == "preview"
        && let Some(id) = item
    {
        state.preview_item.store(id, Ordering::Release);
    }
    let (title, width, height, min_width, min_height) = match pane {
        "help" => ("GGGclip 使用说明", 860.0, 670.0, 500.0, 420.0),
        "settings" => ("GGGclip 设置", 570.0, 540.0, 470.0, 380.0),
        "sharing" => ("文件共享管理", 720.0, 480.0, 490.0, 260.0),
        "preview" if is_markdown => ("片段预览", 1024.0, 740.0, 600.0, 480.0),
        "preview" => ("片段预览", 680.0, 560.0, 360.0, 180.0),
        _ => return Err(anyhow!("无效的窗口")),
    };
    let english = state
        .tray
        .get()
        .is_some_and(|tray| tray.english.load(Ordering::Acquire));
    let title = if english {
        match pane {
            "help" => "GGGclip User Guide",
            "settings" => "GGGclip Settings",
            "sharing" => "File Sharing",
            _ => "Item Preview",
        }
    } else {
        title
    };
    let title = preview
        .as_ref()
        .and_then(|detail| detail.clip.title.as_deref())
        .unwrap_or_else(|| {
            if preview
                .as_ref()
                .is_some_and(|detail| detail.clip.kind == "image")
            {
                if english {
                    "Image Preview"
                } else {
                    "图片预览"
                }
            } else {
                title
            }
        });
    if let Some(window) = app.get_webview_window(pane) {
        if pane != "preview" {
            window.set_title(title)?;
        }
        if toggle && window.is_visible()? {
            window.hide()?;
            return Ok(());
        }
        if let Some(id) = item {
            window.emit("preview-item", id)?;
        }
        if let Some(id) = share {
            window.emit("share-item", id)?;
        }
        window.unminimize()?;
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }
    let url = format!(
        "index.html?pane={pane}&item={}&share={}",
        item.unwrap_or(0),
        share
            .filter(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .unwrap_or_default()
    );
    let pinned = state.preferences.read().unwrap().settings.always_on_top;
    let window = tauri::WebviewWindowBuilder::new(app, pane, tauri::WebviewUrl::App(url.into()))
        .title(title)
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .visible(false)
        .always_on_top(pinned)
        .center()
        .build()?;
    if let Some(main) = app.get_webview_window("main")
        && main.is_visible()?
    {
        let panel = window.clone();
        on_ui(app, move || {
            if let Err(e) = placement::beside(&panel, &main) {
                eprintln!("Cannot place auxiliary window: {e}");
            }
            Ok(())
        })?;
    }
    window.show()?;
    window.set_focus()?;
    Ok(())
}

#[tauri::command]
fn hide_panel(window: WebviewWindow) -> CommandResult<()> {
    hide_history(&window).map_err(ui_error)
}

#[tauri::command]
async fn open_link(url: String) -> CommandResult<()> {
    blocking(move || {
        let url = model::web_url(&url).context("仅支持 HTTP 或 HTTPS 链接")?;
        open::that_detached(url.as_str())?;
        Ok(())
    })
    .await
}

#[tauri::command]
async fn export_image(state: Desktop<'_>, id: i64, path: PathBuf) -> CommandResult<()> {
    let state = state.inner().clone();
    blocking(move || {
        let image = state.store.lock().unwrap().image(id)?;
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png")),
            "请选择 .png 文件"
        );
        atomic_file(&path, &image)
    })
    .await
}

#[tauri::command]
fn pending_preview(state: Desktop<'_>) -> i64 {
    state.preview_item.load(Ordering::Acquire)
}

#[tauri::command]
fn preview_dirty(state: Desktop<'_>, dirty: bool) {
    state.preview_dirty.store(dirty, Ordering::Release);
}

#[tauri::command]
fn quit_after_preview(app: AppHandle, state: Desktop<'_>, window: WebviewWindow) {
    if window.label() == "preview" {
        state.preview_dirty.store(false, Ordering::Release);
        app.exit(0);
    }
}

#[tauri::command]
async fn file_preview(
    state: Desktop<'_>,
    id: i64,
    card: Option<bool>,
) -> CommandResult<preview::Preview> {
    let store = state.store.clone();
    blocking(move || {
        let path = preview::file_path(&store.lock().unwrap(), id)?;
        if card == Some(true) {
            preview::card(&path)
        } else {
            preview::load(&path)
        }
    })
    .await
}

#[tauri::command]
async fn recognize_image(state: Desktop<'_>, id: i64) -> CommandResult<String> {
    let store = state.store.clone();
    let language = state
        .preferences
        .read()
        .unwrap()
        .settings
        .ocr_language
        .clone();
    blocking(move || {
        let png = store.lock().unwrap().image(id)?;
        smart::recognize_preview(&png, &language)
    })
    .await
}

#[tauri::command]
async fn quick_look(window: WebviewWindow, state: Desktop<'_>, id: i64) -> CommandResult<()> {
    if window.label() != "preview" {
        return Err("请从文件预览中快速查看".to_owned());
    }
    let store = state.store.clone();
    blocking(move || {
        let path = preview::file_path(&store.lock().unwrap(), id)?;
        ensure!(
            path.is_file() && std::fs::File::open(&path).is_ok(),
            "原文件已移动、删除或无法读取"
        );
        #[cfg(target_os = "macos")]
        crate::apple::quick_look(window, &path)?;
        #[cfg(not(target_os = "macos"))]
        anyhow::bail!("当前平台不支持快速查看");
        #[cfg(target_os = "macos")]
        Ok(())
    })
    .await
}

#[tauri::command]
async fn markdown_save(
    state: Desktop<'_>,
    id: i64,
    text: String,
    stamp: String,
) -> CommandResult<String> {
    let store = state.store.clone();
    blocking(move || {
        let path = preview::file_path(&store.lock().unwrap(), id)?;
        preview::save(&path, &text, &stamp)
    })
    .await
}

pub(crate) fn atomic_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("无效的目标路径")?)?;
    file.write_all(bytes)?;
    if let Ok(metadata) = std::fs::metadata(path) {
        file.as_file().set_permissions(metadata.permissions())?;
    }
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn updated_settings(
    previous: &Settings,
    patch: serde_json::Map<String, serde_json::Value>,
) -> Result<Settings> {
    let mut current = serde_json::to_value(previous)?;
    let fields = current.as_object_mut().context("无法读取配置")?;
    ensure!(
        patch.keys().all(|key| fields.contains_key(key)),
        "无效的设置项"
    );
    fields.extend(patch);
    Ok(serde_json::from_value(current)?)
}

#[tauri::command]
async fn save_settings(
    app: AppHandle,
    state: Desktop<'_>,
    settings: serde_json::Map<String, serde_json::Value>,
    api_key: Option<String>,
) -> CommandResult<()> {
    let state = state.inner().clone();
    blocking(move || apply_settings(app, state, settings, api_key)).await
}

fn apply_settings(
    app: AppHandle,
    state: Arc<AppState>,
    patch: serde_json::Map<String, serde_json::Value>,
    api_key: Option<String>,
) -> Result<()> {
    // A password-store unlock can wait on user interaction. Serialize writers
    // without holding the preferences or clipboard database lock while waiting.
    let _change = state.settings_change.lock().unwrap();
    let active = state.preferences.read().unwrap().clone();
    let previous = &active.settings;
    let apply_keyboard = patch.contains_key("shortcut");
    let apply_mouse = patch.contains_key("mouseShortcut");
    let mut settings = updated_settings(previous, patch)?;
    let model_changed = settings.model.url != previous.model.url
        || settings.model.model != previous.model.model
        || settings.model.send_images != previous.model.send_images
        || api_key
            .as_deref()
            .is_some_and(|key| active.credential.as_deref().ok() != Some(key));
    if model_changed
        && previous.model.cloud_consent
        && settings.model.cloud_consent
        && settings.model.enabled
    {
        anyhow::bail!("模型配置已变化，请先保存并重新确认云端授权");
    }
    if model_changed && !settings.model.enabled {
        settings.model.cloud_consent = false;
    }
    if !settings.model.cloud_consent {
        settings.model.allow_search = false;
    }
    settings.validate()?;
    if !settings.model.url.is_empty() && settings.model.url != previous.model.url {
        settings.model.service_url()?;
    }
    if settings.share_port != previous.share_port && settings.share_port != 0 {
        state.shares.check_port(settings.share_port)?;
    }
    shortcuts::validate(
        &settings.shortcut,
        &settings.mouse_shortcut,
        apply_keyboard,
        apply_mouse,
    )?;
    if apply_keyboard {
        set_shortcut(&app, &state, &settings.shortcut)?;
    }
    if apply_mouse && let Err(error) = crate::mouse::apply(&app, &settings.mouse_shortcut) {
        if apply_keyboard {
            let _ = restore_keyboard(&app, &state, &previous.shortcut);
        }
        return Err(error);
    }
    let next = active.save(&settings, api_key.as_deref(), |value| {
        state.store.lock().unwrap().save_settings(value)
    });
    match next {
        Ok(next) => {
            let mut active = state.preferences.write().unwrap();
            if model_changed || active.settings.model != next.settings.model {
                state.intelligence.invalidate();
            }
            if previous.capture != settings.capture {
                state.capture_epoch.fetch_add(1, Ordering::AcqRel);
            }
            *active = next;
        }
        Err(error) => {
            if apply_keyboard {
                let _ = restore_keyboard(&app, &state, &previous.shortcut);
            }
            if apply_mouse {
                // Legacy bindings blocked at startup must stay inactive on rollback.
                let old = if validate_mouse(&previous.shortcut, &previous.mouse_shortcut).is_ok() {
                    &previous.mouse_shortcut
                } else {
                    ""
                };
                let _ = crate::mouse::apply(&app, old);
            }
            return Err(error);
        }
    }
    if previous.capture != settings.capture {
        state.clipboard.lock().unwrap().reset();
    }
    state.shares.apply(&settings);
    update_tray(&app);
    let _ = app.emit("settings-changed", &settings);
    for window in app.webview_windows().values() {
        if desktop_pins::item(window.label()).is_none() {
            let _ = window.set_always_on_top(settings.always_on_top);
        }
    }
    if previous.retention_days != settings.retention_days {
        let task = state.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = task.store.lock().unwrap().prune(settings.retention_days);
            let _ = app.emit("history-changed", ());
        });
    } else {
        let _ = app.emit("history-changed", ());
    }
    Ok(())
}

#[tauri::command]
async fn backup_export(state: Desktop<'_>, path: PathBuf) -> CommandResult<()> {
    let state = state.inner().clone();
    blocking(move || state.store.lock().unwrap().export(&path)).await
}

#[tauri::command]
async fn backup_import(
    app: AppHandle,
    state: Desktop<'_>,
    path: PathBuf,
) -> CommandResult<(usize, usize)> {
    let state = state.inner().clone();
    let result = blocking(move || {
        let _change = state.settings_change.lock().unwrap();
        let (count, settings) = {
            let mut store = state.store.lock().unwrap();
            (store.import(&path)?, store.settings()?)
        };
        state.preferences.write().unwrap().settings.retention_days = settings.retention_days;
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        crate::trim_after_large_operation();
        Ok(count)
    })
    .await?;
    let _ = app.emit("history-changed", ());
    Ok(result)
}

#[tauri::command]
async fn dropped_files(
    app: AppHandle,
    state: Desktop<'_>,
    paths: Vec<PathBuf>,
) -> CommandResult<usize> {
    let state = state.inner().clone();
    let count = blocking(move || {
        ensure!(paths.len() <= 256, "一次最多添加 256 个文件");
        let mut store = state.store.lock().unwrap();
        let mut count = 0;
        for path in paths {
            if path.is_file() && std::fs::File::open(&path).is_ok() {
                store.capture(&Draft::file(&path)?, None)?;
                count += 1;
            }
        }
        Ok(count)
    })
    .await?;
    let _ = app.emit("history-changed", ());
    Ok(count)
}

#[tauri::command]
async fn share_create(
    app: AppHandle,
    state: Desktop<'_>,
    id: Option<i64>,
    paths: Vec<PathBuf>,
    minutes: u32,
) -> CommandResult<Vec<Share>> {
    let state = state.inner().clone();
    let records = blocking(move || {
        let mut paths = paths;
        if let Some(id) = id {
            let detail = state.store.lock().unwrap().detail(id, "")?;
            ensure!(detail.clip.kind == "file", "请选择文件片段");
            paths.push(PathBuf::from(detail.text));
        }
        let mut seen = std::collections::HashSet::new();
        paths.retain(|path| seen.insert(path.clone()));
        ensure!(
            !paths.is_empty() && paths.len() <= 128,
            "请选择 1 至 128 个文件"
        );
        let settings = state.preferences.read().unwrap().settings.clone();
        let records = state.shares.create_batch(&paths, minutes, &settings)?;
        if settings.share_copy && records.len() == 1 && records[0].status == "active" {
            copy_link(&state, &records[0].id)?;
        }
        Ok(records)
    })
    .await?;
    let _ = app.emit("history-changed", ());
    Ok(records)
}

fn copy_link(state: &AppState, id: &str) -> Result<()> {
    let record = state.shares.active_link(id)?;
    write_with_source(state, record.url, true, Some(&record.path))
}

#[tauri::command]
fn share_list(state: Desktop<'_>) -> Vec<Share> {
    state.shares.list()
}

#[tauri::command]
async fn share_action(
    app: AppHandle,
    state: Desktop<'_>,
    id: String,
    action: String,
) -> CommandResult<()> {
    let state = state.inner().clone();
    blocking(move || match action.as_str() {
        "pause" => state.shares.pause(&id),
        "resume" => {
            let next = state.shares.resume(&id)?;
            if next.id != id
                && next.status == "active"
                && state.preferences.read().unwrap().settings.share_copy
            {
                copy_link(&state, &next.id)?;
            }
            Ok(())
        }
        "remove" => state.shares.remove(&id),
        "clear" => state.shares.clear_finished(),
        "stop_all" => state.shares.stop_all(),
        "retry" => {
            let record = state
                .shares
                .list()
                .into_iter()
                .find(|record| record.id == id)
                .context("找不到共享记录")?;
            let settings = state.preferences.read().unwrap().settings.clone();
            let next = state
                .shares
                .create(Path::new(&record.path), record.minutes, &settings)?;
            if settings.share_copy && next.status == "active" {
                copy_link(&state, &next.id)?;
            }
            Ok(())
        }
        "copy" => copy_link(&state, &id),
        "reveal" => {
            let record = state
                .shares
                .list()
                .into_iter()
                .find(|record| record.id == id)
                .context("找不到共享记录")?;
            platform::reveal(Path::new(&record.path))
        }
        _ => Err(anyhow!("无效的共享操作")),
    })
    .await?;
    let _ = app.emit("history-changed", ());
    Ok(())
}

#[tauri::command]
fn share_network(state: Desktop<'_>) -> CommandResult<String> {
    state.shares.network().map_err(ui_error)
}

#[tauri::command]
fn share_port(state: Desktop<'_>, port: u16) -> CommandResult<(u16, bool)> {
    Ok((
        state.shares.check_port(port).map_err(ui_error)?,
        state.shares.using_port(port),
    ))
}

#[tauri::command]
async fn model_test(
    state: Desktop<'_>,
    model: ModelSettings,
    api_key: Option<String>,
) -> CommandResult<()> {
    let existing = api_key.is_none();
    let task = state.inner().clone();
    let (model, key) = blocking(move || {
        let _change = task.settings_change.lock().unwrap();
        let key = credentials::connection_test_key(&model, api_key.as_deref())?;
        Ok((model, key))
    })
    .await?;
    smart::test(&state.client, &model, &key)
        .await
        .map_err(ui_error)?;
    if existing {
        credentials::accept_test_key(&state, &model, key);
    }
    Ok(())
}

#[tauri::command]
async fn model_translate(
    state: Desktop<'_>,
    text: String,
    language: String,
    model: ModelSettings,
) -> CommandResult<String> {
    smart::translate(&state, &model, &text, &language)
        .await
        .map_err(ui_error)
}
#[tauri::command]
async fn model_related(state: Desktop<'_>, query: String) -> CommandResult<Vec<String>> {
    smart::related(&state, &query).await.map_err(ui_error)
}
#[tauri::command]
async fn model_category_icon(
    state: Desktop<'_>,
    name: String,
    symbols: Vec<String>,
) -> CommandResult<Option<String>> {
    smart::category_icon(&state, &name, &symbols)
        .await
        .map_err(ui_error)
}
// Only the settings view can ask for interactive access to the saved service.
// There is no address, model request or secret in either direction over IPC.
#[tauri::command]
async fn recover_credential(
    window: WebviewWindow,
    state: Desktop<'_>,
    interactive: bool,
) -> CommandResult<bool> {
    if window.label() != "settings" {
        return Err("请在设置中读取已存密钥".into());
    }
    if restart_required() {
        return Err("应用已更新，请从菜单栏退出后重新打开 GGGclip".into());
    }
    let state = state.inner().clone();
    blocking(move || credentials::recover(&state, interactive)).await
}

#[tauri::command]
async fn model_retry(state: Desktop<'_>, rebuild: bool) -> CommandResult<()> {
    let state = state.inner().clone();
    blocking(move || smart::retry(&state, rebuild)).await
}

struct TrayControls {
    english: AtomicBool,
    history: MenuItem<tauri::Wry>,
    preferences: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
    menu: Menu<tauri::Wry>,
    capture: MenuItem<tauri::Wry>,
    append: MenuItem<tauri::Wry>,
    sharing: MenuItem<tauri::Wry>,
    stop: MenuItem<tauri::Wry>,
    recall: MenuItem<tauri::Wry>,
    has_pins: AtomicBool,
    has_share: AtomicBool,
    has_stop: AtomicBool,
}

#[tauri::command]
fn english_menu(app: AppHandle, state: Desktop<'_>) {
    if let Some(tray) = state.tray.get() {
        tray.english.store(true, Ordering::Release);
        // A first-run window may already be visible when the main webview
        // reports the UI language. Never overwrite a preview's custom title.
        for (label, title) in [
            ("settings", "GGGclip Settings"),
            ("help", "GGGclip User Guide"),
            ("sharing", "File Sharing"),
        ] {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.set_title(title);
            }
        }
        let _ = tray.preferences.set_text("Settings…");
        let _ = tray.quit.set_text("Quit GGGclip");
        let _ = tray.sharing.set_text("File Sharing");
        let _ = tray.stop.set_text("Stop All Shares");
        update_tray(&app);
    }
}

pub(crate) fn update_tray(handle: &AppHandle) {
    let app = handle.clone();
    let _ = handle.run_on_main_thread(move || {
        let Some(state) = app.try_state::<Arc<AppState>>() else {
            return;
        };
        let Some(tray) = state.tray.get() else { return };
        let settings = state.preferences.read().unwrap().settings.clone();
        let append = state.append.lock().unwrap().is_some();
        let ongoing = settings.sharing && state.shares.ongoing();
        let english = tray.english.load(Ordering::Acquire);
        // Until setup is complete, the history action opens the guide and
        // the clipboard monitor has not started, even if capture is selected.
        let pending = state.guide_pending.load(Ordering::Acquire);
        let (history, capture, append) = match (english, pending) {
            (true, true) => (
                "Finish or Skip Setup First…",
                "Clipboard Capture",
                "Append Copy",
            ),
            (false, true) => ("请先完成或跳过引导…", "捕获剪贴板", "追加复制"),
            (true, false) => (
                "Open History",
                if settings.capture {
                    "Pause Capture"
                } else {
                    "Resume Capture"
                },
                if append {
                    "Stop Append Copy"
                } else {
                    "Append Copy"
                },
            ),
            (false, false) => (
                "打开历史",
                if settings.capture {
                    "暂停捕获"
                } else {
                    "恢复捕获"
                },
                if append {
                    "结束追加复制"
                } else {
                    "开始追加复制"
                },
            ),
        };
        let _ = tray.history.set_text(history);
        let _ = tray.capture.set_enabled(!pending);
        let _ = tray.append.set_enabled(!pending);
        let _ = tray.capture.set_text(capture);
        let _ = tray.append.set_text(append);
        let pins = state.pins.count();
        let show = pins > 0;
        if show {
            let text = if english {
                format!("Recall All Desktop Clips ({pins})")
            } else {
                format!("全部回收桌面片段（{pins}）")
            };
            let _ = tray.recall.set_text(text);
        }
        if tray.has_pins.swap(show, Ordering::Relaxed) != show {
            if show {
                let _ = tray.menu.insert(&tray.recall, 3);
            } else {
                let _ = tray.menu.remove(&tray.recall);
            }
        }
        if tray.has_share.swap(settings.sharing, Ordering::Relaxed) != settings.sharing {
            if settings.sharing {
                let _ = tray.menu.insert(&tray.sharing, 3);
            } else {
                let _ = tray.menu.remove(&tray.sharing);
            }
        }
        if tray.has_stop.swap(ongoing, Ordering::Relaxed) != ongoing {
            if ongoing {
                let _ = tray.menu.insert(&tray.stop, 4);
            } else {
                let _ = tray.menu.remove(&tray.stop);
            }
        }
    });
}
#[tauri::command]
fn open_model_privacy() -> CommandResult<()> {
    open::that_detached(
        "https://cdn.deepseek.com/policies/zh-CN/deepseek-open-platform-privacy-policy.html",
    )
    .map_err(ui_error)
}
#[tauri::command]
fn take_custom_share(state: Desktop<'_>, id: i64) -> bool {
    state
        .custom_share
        .compare_exchange(id, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

// Mouse hooks, shortcut handlers and IPC commands can enter on different
// threads. Keep native sampling, positioning and visibility changes in one
// ordered UI task. The caller (notably paste) must wait until hiding finishes.
fn on_ui(
    app: &AppHandle,
    task: impl FnOnce() -> tauri::Result<()> + Send + 'static,
) -> tauri::Result<()> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(task());
    })?;
    rx.recv().map_err(|_| tauri::Error::WindowNotFound)?
}

fn hide_history(window: &WebviewWindow) -> tauri::Result<()> {
    let panel = window.clone();
    on_ui(window.app_handle(), move || {
        if let Err(e) = placement::remember(&panel) {
            eprintln!("Cannot remember history panel: {e}");
        }
        panel.hide()?;
        panel
            .state::<Arc<AppState>>()
            .panel_visible
            .store(false, Ordering::Release);
        Ok(())
    })
}

fn panel_focused(window: &WebviewWindow) -> bool {
    // A hidden or minimized window can still be reported as the last
    // focused one. The next shortcut must reopen it, not hide it again.
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return false;
    }
    // A global key grab can temporarily clear GTK's active flag. Consult
    // the WM's actual top-level window before toggling or hiding on blur.
    #[cfg(target_os = "linux")]
    {
        if let Some(active) = platform::x11_active(window) {
            return active;
        }
    }
    window.is_focused().unwrap_or(false)
}

pub(crate) fn show_panel(app: &AppHandle, toggle: bool) {
    let handle = app.clone();
    if let Err(e) = on_ui(app, move || {
        show_panel_on_ui(&handle, toggle);
        Ok(())
    }) {
        eprintln!("Cannot show history panel: {e}");
    }
}

fn show_panel_on_ui(app: &AppHandle, toggle: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        return;
    };
    if state.guide_pending.load(Ordering::Acquire) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = auxiliary(&app, "settings", None, None, false) {
                eprintln!("Cannot open first-run settings: {error}");
            }
        });
        return;
    }
    if toggle
        && app
            .webview_windows()
            .values()
            .any(|w| desktop_pins::item(w.label()).is_none() && panel_focused(w))
    {
        let mut group = Vec::new();
        for (label, w) in app.webview_windows() {
            if desktop_pins::item(&label).is_some() {
                continue;
            }
            if w.is_visible().unwrap_or(false) {
                let is_panel = label == "main";
                if panel_focused(&w) {
                    group.push(label)
                } else {
                    group.insert(0, label)
                }
                if is_panel {
                    let _ = hide_history(&w);
                } else {
                    let _ = w.hide();
                }
            }
        }
        *state.hidden.lock().unwrap() = group;
        state.panel_visible.store(false, Ordering::Release);
        return;
    }
    if let Some(target) = platform::foreground() {
        *state.target.lock().unwrap() = Some(target);
    }
    let mut group = std::mem::take(&mut *state.hidden.lock().unwrap());
    group.retain(|label| app.get_webview_window(label).is_some());
    if group.is_empty() || !toggle {
        group = vec!["main".into()];
    }
    if group.iter().any(|s| s == "main") {
        state.panel_visible.store(true, Ordering::Release);
        if platform::clipboard_version().is_some() {
            clipboard::refresh(&state);
        }
        let minimized = window.is_minimized().unwrap_or(false);
        let visible = window.is_visible().unwrap_or(false) && !minimized;
        if minimized {
            let _ = window.unminimize();
        }
        // A pinned panel may still be visible on another display. A fresh
        // shortcut from the active app must follow the current pointer.
        if !visible || toggle || !panel_focused(&window) {
            if visible && let Err(e) = placement::remember(&window) {
                eprintln!("Cannot remember visible panel: {e}");
            }
            let mode = state.preferences.read().unwrap().settings.placement.clone();
            if let Err(e) = placement::position(&window, &state, &mode) {
                eprintln!("Cannot position history panel: {e}");
            }
        }
        let _ = window.emit("panel-shown", ());
    }
    for label in group {
        if let Some(w) = app.get_webview_window(&label) {
            if label != "main" {
                let _ = w.unminimize();
            }
            // A Linux window created hidden and unfocused rejects focus until
            // its first draw. Allow focus before mapping it on a manual open.
            #[cfg(target_os = "linux")]
            let _ = w.set_focusable(true);
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}

#[tauri::command]
async fn set_recording(
    app: AppHandle,
    state: Desktop<'_>,
    window: WebviewWindow,
    active: bool,
    kind: Option<String>,
    session: Option<u32>,
) -> CommandResult<bool> {
    if window.label() != "settings" {
        return Err("请在设置中录制快捷键".into());
    }
    let state = state.inner().clone();
    blocking(move || {
        let _change = state.settings_change.lock().unwrap();
        if !active {
            return end_recording(&app, &state).map(|_| false);
        }
        ensure!(!platform::wayland(), "当前 Wayland 会话不支持全局快捷键");
        ensure!(
            matches!(kind.as_deref(), Some("keyboard" | "mouse")),
            "未知快捷键类型"
        );
        ensure!(
            app.get_webview_window("settings").is_some(),
            "设置窗口已关闭"
        );
        state.recording.store(true, Ordering::Release);
        let result = (|| -> Result<()> {
            set_shortcut(&app, &state, "")?;
            #[cfg(target_os = "macos")]
            crate::recorder::begin(
                &app,
                kind.as_deref() == Some("mouse"),
                session.unwrap_or_default(),
            )?;
            #[cfg(not(target_os = "macos"))]
            let _ = session;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = end_recording(&app, &state);
            return Err(error);
        }
        Ok(cfg!(target_os = "macos"))
    })
    .await
}

// Called with settings_change held on a worker. Registration itself synchronously
// dispatches to the main thread on macOS, so a window event must never wait here.
fn end_recording(app: &AppHandle, state: &AppState) -> Result<()> {
    if !state.recording.load(Ordering::Acquire) {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    crate::recorder::end(app);
    let saved = state.preferences.read().unwrap().settings.shortcut.clone();
    let result = restore_keyboard(app, state, &saved);
    state.recording.store(false, Ordering::Release);
    // A keyboard change may have made a previously blocked mouse binding valid.
    crate::mouse::retry();
    result
}

fn restore_keyboard(app: &AppHandle, state: &AppState, shortcut: &str) -> Result<()> {
    let result = set_shortcut(app, state, shortcut);
    if let Err(error) = &result {
        *state.shortcut_error.lock().unwrap() = Some(error.to_string());
        let _ = app.emit("history-changed", ());
    }
    result
}

fn parse_keyboard(hotkey: &str) -> Result<Option<Shortcut>> {
    use tauri_plugin_global_shortcut::Modifiers;
    if hotkey.trim().is_empty() {
        return Ok(None);
    }
    let key = hotkey
        .parse::<Shortcut>()
        .map_err(|_| anyhow!("不支持这个快捷键，请换一个组合"))?;
    ensure!(
        key.mods
            .intersects(Modifiers::CONTROL | Modifiers::SUPER | Modifiers::ALT),
        "请同时按住 Command、Control 或 Alt"
    );
    Ok(Some(key))
}

fn set_shortcut(app: &AppHandle, state: &AppState, hotkey: &str) -> Result<()> {
    if platform::wayland() {
        *state.shortcut_error.lock().unwrap() =
            Some("Wayland 会话使用桌面快捷键或应用入口打开历史".into());
        return Ok(());
    }
    let new = parse_keyboard(hotkey)?;
    if let Some(key) = new {
        shortcuts::check_key(key)?;
    }
    let mut previous = state.shortcut.lock().unwrap();
    if *previous == new {
        *state.shortcut_error.lock().unwrap() = None;
        return Ok(());
    }
    if let Some(shortcut) = new {
        app.global_shortcut()
            .register(shortcut)
            .context("键盘快捷键无法注册，可能已被占用，请换一个组合")?;
    }
    if let Some(shortcut) = *previous
        && let Err(error) = app.global_shortcut().unregister(shortcut)
    {
        if let Some(new) = new {
            let _ = app.global_shortcut().unregister(new);
        }
        return Err(error.into());
    }
    *previous = new;
    *state.shortcut_error.lock().unwrap() = None;
    Ok(())
}

fn app_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

pub fn run() {
    let background = autostart::at_login(std::env::args_os());
    let mut builder = tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("gggmedia", |ctx, request, responder| {
            let preview_window = matches!(ctx.webview_label(), "main" | "preview")
                || desktop_pins::item(ctx.webview_label()).is_some_and(|id| {
                    request.uri().path().strip_prefix('/') == Some(id.to_string().as_str())
                });
            let store = ctx.app_handle().state::<Arc<AppState>>().store.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let response = preview_window
                    .then(|| preview::media(&store, &request).ok())
                    .flatten()
                    .unwrap_or_else(|| {
                        tauri::http::Response::builder()
                            .status(404)
                            .body(Vec::new())
                            .unwrap()
                    });
                responder.respond(response);
            });
        })
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !autostart::at_login(args) {
                show_panel(app, false);
            }
        }))
        .plugin(tauri_plugin_dialog::init());
    // Native Wayland does not expose global pointer or window coordinates.
    // Let its compositor place the window and retain the size-only fallback.
    if platform::wayland() {
        builder = builder.plugin(
            tauri_plugin_window_state::Builder::default()
                .with_filename("panel-window-state.json")
                .with_filter(|label| label == "main")
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        );
    } else {
        builder = builder.plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state() == ShortcutState::Pressed
                        && !app
                            .state::<Arc<AppState>>()
                            .recording
                            .load(Ordering::Acquire)
                    {
                        show_panel(app, true);
                    }
                })
                .build(),
        );
    }
    #[cfg(target_os = "macos")]
    if background {
        builder = builder.activate_ignoring_other_apps(false);
    }
    let app = builder
        .setup(move |app| {
            let _ = restart_required();
            let data = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))?;
            }
            let history_path = data.join("history.sqlite3");
            let store = match Store::open(&history_path) {
                Ok(store) => Arc::new(Mutex::new(store)),
                Err(error) => {
                    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
                    let handle = app.handle().clone();
                    app.dialog()
                        .message(format!(
                            "无法打开历史记录。请检查可用空间和读写权限。\n{}\n{error}",
                            history_path.display()
                        ))
                        .title("GGGclip")
                        .kind(MessageDialogKind::Error)
                        .show(move |_| handle.exit(1));
                    return Ok(());
                }
            };
            let guide_pending = store
                .lock()
                .unwrap()
                .local_value("guide_pending")?
                .is_some();
            if let Err(error) = autostart::initialize(app.handle(), &store.lock().unwrap()) {
                eprintln!("Could not enable launch at login: {error}");
            }
            let settings = store.lock().unwrap().settings()?;
            store.lock().unwrap().prune(settings.retention_days)?;
            let window_visible = app
                .get_webview_window("main")
                .is_some_and(|w| w.is_visible().unwrap_or(false));
            let panel_position = placement::load(app.handle(), &store.lock().unwrap());
            let state = Arc::new(AppState {
                placement: Mutex::new(panel_position),
                pins: Default::default(),
                guide_pending: AtomicBool::new(guide_pending),
                shares: Shares::new(store.clone())?,
                store,
                preferences: RwLock::new(Preferences::load(settings.clone())),
                settings_change: Mutex::new(()),
                current: Mutex::new(String::new()),
                preview_item: AtomicI64::new(0),
                preview_dirty: AtomicBool::new(false),
                clipboard: Mutex::new(Writer::default()),
                capture_error: Mutex::new(None),
                append: Mutex::new(None),
                shortcut_error: Mutex::new(None),
                shortcut: Mutex::new(None),
                target: Mutex::new(platform::foreground()),
                smart_status: Mutex::new(smart::Status::default()),
                client: smart::client()?,
                intelligence: smart::Runtime::default(),
                capture_epoch: Default::default(),
                poll: Default::default(),
                pasting: Default::default(),
                panel_visible: AtomicBool::new(window_visible),
                recording: Default::default(),
                hidden: Default::default(),
                custom_share: Default::default(),
                tray: Default::default(),
            });
            app.manage(state.clone());
            desktop_pins::watch(app.handle());
            // At login the Keychain can become available after the app. Retry
            // briefly without dialogs, a model request or a settings rewrite.
            #[cfg(target_os = "macos")]
            if state.preferences.read().unwrap().credential.is_err() {
                let task = state.clone();
                tauri::async_runtime::spawn(async move {
                    for delay in [3, 12, 45] {
                        tokio::time::sleep(Duration::from_secs(delay)).await;
                        if task.preferences.read().unwrap().credential.is_ok() || restart_required()
                        {
                            break;
                        }
                        let state = task.clone();
                        if blocking(move || credentials::recover(&state, false))
                            .await
                            .is_ok()
                        {
                            break;
                        }
                    }
                });
            }
            state.shares.apply(&settings);
            let handle = app.handle().clone();
            state.shares.set_notifier(move || {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    let _ = app.emit("shares-changed", ());
                    update_tray(&app);
                });
            });
            if let Err(error) = set_shortcut(app.handle(), &state, &settings.shortcut) {
                *state.shortcut_error.lock().unwrap() = Some(format!("全局快捷键不可用：{error}"));
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_always_on_top(settings.always_on_top);
                #[cfg(target_os = "macos")]
                platform::style_history(&window)?;
            }
            let history = MenuItem::with_id(app, "history", "打开历史", true, None::<&str>)?;
            let sharing = MenuItem::with_id(app, "sharing", "共享管理", true, None::<&str>)?;
            let preferences = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出 GGGclip", true, None::<&str>)?;
            let capture =
                MenuItem::with_id(app, "capture", "捕获剪贴板", !guide_pending, None::<&str>)?;
            let append =
                MenuItem::with_id(app, "append", "追加复制", !guide_pending, None::<&str>)?;
            let recall =
                MenuItem::with_id(app, "recall-pins", "全部回收桌面片段", true, None::<&str>)?;
            let stop = MenuItem::with_id(app, "stop", "停止全部共享", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&history, &capture, &append, &preferences, &quit])?;
            let _ = state.tray.set(TrayControls {
                english: AtomicBool::default(),
                history,
                preferences,
                quit,
                menu: menu.clone(),
                capture,
                append,
                sharing,
                stop,
                recall,
                has_pins: AtomicBool::new(false),
                has_share: AtomicBool::new(false),
                has_stop: AtomicBool::new(false),
            });
            update_tray(app.handle());
            let mut tray = TrayIconBuilder::with_id("main-tray")
                .menu(&menu)
                .tooltip("GGGclip")
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => app.exit(0),
                    "settings" | "sharing" => {
                        let pane = event.id.as_ref().to_owned();
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = auxiliary(&app, &pane, None, None, false);
                        });
                    }
                    "history" => show_panel(app, false),
                    "capture" | "append"
                        if app
                            .state::<Arc<AppState>>()
                            .guide_pending
                            .load(Ordering::Acquire) =>
                    {
                        show_panel(app, false);
                    }
                    "recall-pins" => {
                        let app = app.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            if let Err(error) = desktop_pins::recall(&app) {
                                let _ = app.emit("app-error", error.to_string());
                            }
                        });
                    }
                    "append" => change_append(app, &app.state::<Arc<AppState>>()),
                    "capture" | "stop" => {
                        let capture = event.id.as_ref() == "capture";
                        let state = app.state::<Arc<AppState>>().inner().clone();
                        let app = app.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let result = if capture {
                                let enabled = state.preferences.read().unwrap().settings.capture;
                                let patch = serde_json::Map::from_iter([(
                                    "capture".into(),
                                    (!enabled).into(),
                                )]);
                                apply_settings(app.clone(), state, patch, None)
                            } else {
                                state.shares.stop_all()
                            };
                            if let Err(error) = result {
                                let _ = app.emit("app-error", error.to_string());
                            }
                        });
                    }
                    _ => {}
                });
            #[cfg(target_os = "macos")]
            {
                let status =
                    tauri::image::Image::from_bytes(include_bytes!("../icons/status.png"))?;
                tray = tray.icon_templated(status);
            }
            #[cfg(not(target_os = "macos"))]
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            if let Err(error) = tray.build(app) {
                eprintln!("Tray unavailable: {error}");
            } else {
                #[cfg(target_os = "macos")]
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
            crate::mouse::start(app.handle().clone(), state.clone());
            if !guide_pending {
                clipboard::start(app.handle().clone(), state.clone());
            }
            // Even an unavailable tray or shortcut must not steal focus at login.
            if !background {
                show_panel(app.handle(), false);
            }
            smart::start(app.handle().clone(), state.clone());
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(86400)).await;
                    let days = state.preferences.read().unwrap().settings.retention_days;
                    let _ = state.store.lock().unwrap().prune(days);
                    let _ = handle.emit("history-changed", ());
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let Some(id) = desktop_pins::item(window.label()) {
                if matches!(event, WindowEvent::Destroyed)
                    && let Some(state) = window.try_state::<Arc<AppState>>()
                {
                    state.pins.destroyed(window.app_handle(), id);
                }
                return;
            }
            if window.label() == "settings" && matches!(event, WindowEvent::Destroyed) {
                let app = window.app_handle().clone();
                let state = window.state::<Arc<AppState>>().inner().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let _change = state.settings_change.lock().unwrap();
                    let _ = end_recording(&app, &state);
                });
            }
            if window.label() == "preview" && matches!(event, WindowEvent::Destroyed) {
                window
                    .state::<Arc<AppState>>()
                    .preview_dirty
                    .store(false, Ordering::Release);
            }
            if window.label() == "main"
                && let WindowEvent::CloseRequested { api, .. } = event
            {
                api.prevent_close();
                if let Some(panel) = window.app_handle().get_webview_window("main") {
                    let _ = hide_history(&panel);
                }
            }
            if let WindowEvent::Focused(focused) = event
                && let Some(state) = window.try_state::<Arc<AppState>>()
            {
                if window.label() == "settings" {
                    let pinned = state.preferences.read().unwrap().settings.always_on_top;
                    let _ = window.set_always_on_top(*focused && pinned);
                }
                if !focused {
                    let app = window.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        let state = app.state::<Arc<AppState>>();
                        if !state.preferences.read().unwrap().settings.always_on_top
                            && !app.webview_windows().values().any(|w| {
                                desktop_pins::item(w.label()).is_none() && panel_focused(w)
                            })
                            && let Some(main) = app.get_webview_window("main")
                        {
                            let _ = hide_history(&main);
                        }
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            set_recording,
            english_menu,
            list,
            sources,
            detail,
            clip_image,
            app_icon,
            category_save,
            category_suggest,
            category_delete,
            clip_action,
            clip_copy,
            batch::paste_selection,
            batch::copy_selection,
            batch::selection_action,
            batch::existing_selection,
            desktop_pins::desktop_pin_selection,
            desktop_pins::recall_selected_pins,
            desktop_pins::desktop_pin_view,
            desktop_pins::desktop_pin_context,
            desktop_pins::desktop_pin_editor,
            desktop_pins::pin_to_desktop,
            desktop_pins::close_desktop_pin,
            desktop_pins::recall_desktop_pins,
            desktop_pins::paste_desktop_pin,
            copy_text,
            open_clip,
            toggle_append,
            open_auxiliary,
            close_auxiliary,
            finish_guide,
            open_accessibility,
            accessibility_granted,
            hide_panel,
            open_link,
            export_image,
            pending_preview,
            preview_dirty,
            quit_after_preview,
            file_preview,
            quick_look,
            recognize_image,
            markdown_save,
            save_settings,
            shortcuts::check_shortcut,
            autostart::autostart_enabled,
            autostart::set_autostart,
            backup_export,
            backup_import,
            dropped_files,
            crate::drag_out::start_drag,
            share_create,
            share_list,
            share_action,
            share_network,
            share_port,
            ai_categories,
            open_model_privacy,
            take_custom_share,
            model_category_icon,
            smart::system_translate,
            smart::translation_info,
            model_test,
            model_translate,
            model_related,
            model_retry,
            recover_credential,
        ])
        .build(app_context())
        .expect("GGGclip failed to start");
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        if background {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        }
        app
    };
    app.run(|app, event| {
        if let tauri::RunEvent::ExitRequested { ref api, .. } = event
            && app
                .try_state::<Arc<AppState>>()
                .is_some_and(|state| state.preview_dirty.load(Ordering::Acquire))
            && let Some(preview) = app.get_webview_window("preview")
            && preview.emit("preview-quit", ()).is_ok()
        {
            api.prevent_exit();
            let _ = preview.show();
            let _ = preview.set_focus();
        }
        if matches!(event, tauri::RunEvent::ExitRequested { .. })
            && let Some(panel) = app.get_webview_window("main")
            && app.try_state::<Arc<AppState>>().is_some()
        {
            let _ = placement::remember(&panel);
        }
        if matches!(event, tauri::RunEvent::Exit)
            && let Some(state) = app.try_state::<Arc<AppState>>()
            && let Err(e) = placement::persist(&state)
        {
            eprintln!("Cannot save history panel on exit: {e}");
        }
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event {
            show_panel(app, false);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_settings_preview_and_card_windows_can_show_confirmation_dialogs() {
        use tauri::ipc::Origin;
        // Use Tauri's compiled ACL, not a mock that accepts every invocation.
        let mut context = app_context();
        let acl = context.runtime_authority_mut();
        let can_confirm = |label: &str, origin: &Origin| {
            acl.resolve_access("plugin:dialog|message", label, label, origin)
                .is_some()
        };
        for label in ["settings", "preview", "main", "desktop-pin-1"] {
            assert!(can_confirm(label, &Origin::Local), "{label}");
        }
        assert!(!can_confirm("sharing", &Origin::Local));
        assert!(!can_confirm(
            "settings",
            &Origin::Remote {
                url: "https://example.invalid".parse().unwrap(),
            }
        ));
    }

    #[test]
    fn desktop_clip_can_open_and_dispose_native_context_menus() {
        let mut context = app_context();
        let acl = context.runtime_authority_mut();
        let pin = "desktop-pin-42";
        for command in [
            "plugin:menu|new",
            "plugin:menu|popup",
            "plugin:resources|close",
        ] {
            assert!(
                acl.resolve_access(command, pin, pin, &tauri::ipc::Origin::Local)
                    .is_some(),
                "{command}"
            );
        }
    }

    #[test]
    fn keyboard_shortcuts_accept_legacy_and_native_names() {
        assert_eq!(
            parse_keyboard("Super+Shift+V").unwrap(),
            parse_keyboard("Shift+Command+KeyV").unwrap()
        );
        for chord in [
            "Control+Shift+Tab",
            "Command+Comma",
            "Alt+Backspace",
            "Control+Digit7",
            "Command+Space",
        ] {
            assert!(parse_keyboard(chord).unwrap().is_some());
        }
        for chord in ["KeyX", "Shift+KeyV", "Mouse3", "Command+Mouse4", "Command+"] {
            assert!(parse_keyboard(chord).is_err());
        }
        assert!(parse_keyboard("").unwrap().is_none());
    }
    #[test]
    fn shortcut_updates_only_change_the_requested_slot() -> Result<()> {
        let mut old = Settings::default();
        for (key, button) in [("Alt+KeyR", "Mouse3"), ("Control+KeyD", "Mouse4")] {
            let kb = updated_settings(
                &old,
                serde_json::from_value(serde_json::json!({"shortcut":key}))?,
            )?;
            assert_eq!(kb.mouse_shortcut, old.mouse_shortcut);
            let both = updated_settings(
                &kb,
                serde_json::from_value(serde_json::json!({"mouseShortcut":button}))?,
            )?;
            assert_eq!(both.shortcut, key);
            let reloaded: Settings = serde_json::from_str(&serde_json::to_string(&both)?)?;
            assert_eq!(reloaded.mouse_shortcut, button);
            assert_eq!(reloaded.shortcut, key);
            old = reloaded;
        }
        Ok(())
    }
    #[test]
    fn paste_cancels_on_new_identical_copy_or_failed_read() {
        assert!(!paste_matches(Some(11), Some(12), || Ok(true)));
        assert!(!paste_matches(Some(11), None, || Ok(true)));
        assert!(paste_matches(Some(11), Some(11), || panic!(
            "unnecessary payload read"
        )));
        assert!(!paste_matches(None, None, || Err(anyhow!(
            "clipboard unavailable"
        ))));
        assert!(!paste_matches(None, None, || Ok(false)));
        assert!(paste_matches(None, None, || Ok(true)));
    }

    #[test]
    fn paste_guard_releases_on_early_exit() {
        let busy = AtomicBool::new(true);
        let guard = PasteGuard(&busy);
        assert!(busy.swap(true, Ordering::AcqRel));
        drop(guard);
        assert!(!busy.load(Ordering::Acquire));
    }

    #[test]
    fn settings_updates_preserve_changes_from_other_windows() -> Result<()> {
        let mut settings = Settings {
            capture: false,
            always_on_top: true,
            ..Settings::default()
        };
        settings.model.model = "custom".into();
        let updated = updated_settings(&settings, serde_json::from_str(r#"{"cardTime":false}"#)?)?;
        assert!(!updated.card_time && !updated.capture && updated.always_on_top);
        assert_eq!(updated.model, settings.model);
        assert!(updated_settings(&settings, serde_json::from_str(r#"{"typo":false}"#)?).is_err());
        Ok(())
    }
}
