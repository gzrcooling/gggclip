use crate::{
    commands::AppState,
    model::{Draft, Image, Kind, MAX_IMAGE, MAX_TEXT},
    platform,
};
use anyhow::{Context, Result, anyhow, ensure};
use clipboard_rs::common::RustImage;
use clipboard_rs::{
    Clipboard, ClipboardContext, ClipboardHandler, ClipboardWatcher, ClipboardWatcherContext,
    ContentFormat,
};
use image::{DynamicImage, ImageFormat, ImageReader};
use std::{
    io::Cursor,
    path::Path,
    sync::{Arc, atomic::Ordering, mpsc::sync_channel},
    time::Duration,
};
use tauri::{AppHandle, Emitter};
use url::Url;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::Snapshot;
#[cfg(target_os = "windows")]
mod windows_restore;
#[cfg(target_os = "windows")]
use windows_restore::Snapshot;
#[cfg(target_os = "linux")]
mod x11_capture;
#[cfg(target_os = "linux")]
mod x11_restore;

#[cfg(not(target_os = "macos"))]
use clipboard_rs::{ClipboardContent, RustImageData};

#[derive(Clone, Copy)]
pub struct Append {
    pub entry: Option<i64>,
    pub expires: std::time::Instant,
}
impl Append {
    pub fn new() -> Self {
        Self {
            entry: None,
            expires: std::time::Instant::now() + Duration::from_secs(60),
        }
    }
}

pub fn refresh(state: &AppState) {
    if let Some(channel) = state.poll.get() {
        let _ = channel.try_send(state.capture_epoch.load(Ordering::Acquire));
    }
}

struct Change(Arc<AppState>);
impl ClipboardHandler for Change {
    fn on_clipboard_change(&mut self) {
        refresh(&self.0);
    }
}

fn watch(state: &Arc<AppState>) -> Result<()> {
    #[cfg(target_os = "linux")]
    if !platform::wayland() {
        return x11_capture::watch(|| refresh(state));
    }
    let mut watcher = ClipboardWatcherContext::new_with_interval(Duration::from_millis(250))
        .map_err(|error| anyhow!("{error}"))?;
    watcher.add_handler(Change(state.clone()));
    watcher.start_watch();
    Ok(())
}

pub fn start(app: AppHandle, state: Arc<AppState>) {
    let (notify, changes) = sync_channel(2);
    let _ = state.poll.set(notify);
    // Systems with a native serial can be polled without reading the payload.
    // X11 and Wayland use the clipboard provider's change notifications.
    if platform::clipboard_version().is_none() {
        let st = state.clone();
        let handle = app.clone();
        std::thread::spawn(move || {
            loop {
                *st.capture_error.lock().unwrap() = Some(match watch(&st) {
                    Ok(()) => "系统剪贴板监听已停止，正在重试".into(),
                    Err(error) => format!("系统剪贴板监听不可用：{error}"),
                });
                let _ = handle.emit("history-changed", ());
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
    std::thread::spawn(move || {
        let mut reader = None;
        let mut initial = true;
        let mut retry = false;
        let mut last_foreground = None;
        loop {
            // Back off on a failing selection, but don't block a newer copy.
            let event = changes.recv_timeout(if retry {
                Duration::from_secs(2)
            } else if initial {
                Duration::ZERO
            } else {
                Duration::from_millis(250)
            });
            let now = std::time::Instant::now();
            let mut notify = false;
            {
                let mut append = state.append.lock().unwrap();
                if append.is_some_and(|session| session.expires <= now) {
                    *append = None;
                    notify = true;
                }
            }
            if (!platform::wayland() || event.is_ok())
                && let Some(target) = platform::foreground()
                && last_foreground != Some(target.id)
            {
                last_foreground = Some(target.id);
                *state.target.lock().unwrap() = Some(target);
            }
            if initial || retry || event.is_ok() || platform::clipboard_version().is_some() {
                let result = (|| {
                    if reader.is_none() {
                        reader = Some(context()?);
                    }
                    #[cfg(target_os = "linux")]
                    if event.is_ok() {
                        initial = false;
                    }
                    let epoch =
                        event.unwrap_or_else(|_| state.capture_epoch.load(Ordering::Acquire));
                    capture(reader.as_ref().unwrap(), &state, epoch, initial)
                })();
                match result {
                    Ok(changed) => {
                        if retry {
                            state.capture_error.lock().unwrap().take();
                        }
                        notify |= changed || retry;
                        initial = false;
                        retry = false;
                    }
                    Err(error) => {
                        reader = None;
                        retry = true;
                        *state.capture_error.lock().unwrap() =
                            Some(format!("捕获失败，2 秒后重试：{error}"));
                        notify = true;
                    }
                }
            }
            if notify {
                let _ = app.emit("history-changed", ());
                crate::commands::update_tray(&app);
            }
        }
    });
}

pub fn context() -> Result<ClipboardContext> {
    ClipboardContext::new().map_err(|error| anyhow!("{error}"))
}

fn capture(
    context: &ClipboardContext,
    state: &AppState,
    epoch: u64,
    initial: bool,
) -> Result<bool> {
    let serial = platform::clipboard_version();
    let enabled = state.preferences.read().unwrap().settings.capture;
    {
        let writer = state.clipboard.lock().unwrap();
        #[cfg(target_os = "linux")]
        if writer
            .restored_owner
            .is_some_and(|id| platform::clipboard_owner() == Some(id))
        {
            return Ok(false);
        }
        if serial.is_some() && writer.observed == serial {
            return Ok(false);
        }
    }
    if !enabled && !state.panel_visible.load(Ordering::Acquire) {
        return Ok(false);
    }
    let mut metadata = std::collections::HashMap::new();
    let draft = read(context, &mut metadata)?;
    let mut writer = state.clipboard.lock().unwrap();
    #[cfg(target_os = "linux")]
    if writer
        .restored_owner
        .is_some_and(|id| platform::clipboard_owner() == Some(id))
    {
        return Ok(false);
    }
    if epoch != state.capture_epoch.load(Ordering::Acquire)
        || serial != platform::clipboard_version()
        || serial.is_some() && writer.observed == serial
    {
        return Ok(false);
    }
    let Some(draft) = draft else {
        writer.observed = serial;
        writer.suppress = None;
        return Ok(!std::mem::take(&mut *state.current.lock().unwrap()).is_empty());
    };
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if draft.text.len() >= 256 * 1024
        || draft
            .image
            .as_ref()
            .is_some_and(|image| image.data.len() >= 256 * 1024)
    {
        crate::trim_after_large_operation();
    }
    let hash = draft.hash();
    if serial.is_none()
        && writer.suppress.take().is_some_and(|(expected, written)| {
            expected == hash && written.elapsed() < Duration::from_secs(2)
        })
    {
        return Ok(false);
    }
    let mut indicator = hash.clone();
    if !initial
        && enabled
        && state.preferences.read().unwrap().settings.capture
        && !state.pasting.load(Ordering::Acquire)
    {
        let target = platform::capture_target();
        let source_id = metadata
            .get("bundle")
            .map(String::as_str)
            .or_else(|| target.as_ref()?.source_id.as_deref());
        let source = metadata
            .get("name")
            .or_else(|| metadata.get("bundle"))
            .map(String::as_str)
            .or_else(|| target.as_ref()?.source.as_deref());
        let mut append = state.append.lock().unwrap();
        let mut store = state.store.lock().unwrap();
        if let Some(session) = append.as_mut()
            && session.expires > std::time::Instant::now()
            && !matches!(draft.kind, Kind::Image | Kind::File)
            && !draft.text.trim().is_empty()
        {
            let id = store.append_with(session.entry, &draft.text, source, source_id)?;
            session.entry = Some(id);
            let combined = store.detail(id, "")?.text;
            drop(store);
            // The row is committed. Do not append it twice if the system refuses the write.
            writer.observed = serial;
            if unchanged(context, serial, &hash)?
                && !state.pasting.load(Ordering::Acquire)
                && epoch == state.capture_epoch.load(Ordering::Acquire)
                && writer.write_checked(&Draft::plain(combined)?, serial)?
            {
                indicator = format!("id:{id}");
            }
        } else {
            let id = store.capture_with(&draft, source, source_id, None)?;
            writer.observed = serial;
            indicator = format!("id:{id}");
        }
    } else {
        if state.pasting.load(Ordering::Acquire) && enabled && !initial {
            if serial.is_none() {
                drop(writer);
                std::thread::sleep(Duration::from_millis(25));
                refresh(state);
            }
            return Ok(false);
        }
        writer.observed = serial;
    }
    *state.current.lock().unwrap() = indicator;
    Ok(true)
}

fn unchanged(context: &ClipboardContext, serial: Option<u64>, hash: &str) -> Result<bool> {
    if let Some(before) = serial {
        return Ok(platform::clipboard_version() == Some(before));
    }
    Ok(read(context, &mut Default::default())?.is_some_and(|draft| draft.hash() == hash))
}

pub fn matches(expected: &str) -> Result<bool> {
    unchanged(&context()?, None, expected)
}

fn local_file(path: &Path) -> Result<Option<Draft>> {
    if !path.is_absolute() || !path.is_file() || std::fs::File::open(path).is_err() {
        return Ok(None);
    }
    Draft::file(path).map(Some)
}

fn read(
    context: &ClipboardContext,
    _metadata: &mut std::collections::HashMap<String, String>,
) -> Result<Option<Draft>> {
    // An empty X11 selection has no TARGETS responder. Treating it as a failed
    // read would retry startup over and over and discard the first real copy.
    #[cfg(target_os = "linux")]
    if !platform::wayland() {
        if platform::clipboard_owner() == Some(0) {
            return Ok(None);
        }
        if let Ok(Some(text)) = x11_capture::plain_text() {
            return if text.trim().is_empty() {
                Ok(None)
            } else {
                Draft::plain(text).map(Some)
            };
        }
        return x11_capture::stable(|| read_formats(context, _metadata));
    }
    read_formats(context, _metadata)
}

fn read_formats(
    context: &ClipboardContext,
    _metadata: &mut std::collections::HashMap<String, String>,
) -> Result<Option<Draft>> {
    let formats = context
        .available_formats()
        .map_err(|error| anyhow!("{error}"))?;
    let private = formats.iter().any(|format| {
        matches!(
            format.to_ascii_lowercase().as_str(),
            "org.nspasteboard.concealedtype"
                | "org.nspasteboard.transienttype"
                | "org.nspasteboard.autogeneratedtype"
                | "excludeclipboardcontentfrommonitorprocessing"
                | "application/x-kde-passwordmanagerhint"
                | "x-kde-passwordmanagerhint"
        )
    });
    if private {
        return Ok(None);
    }
    if formats
        .iter()
        .any(|name| name == "CanIncludeInClipboardHistory")
        && context
            .get_buffer("CanIncludeInClipboardHistory")
            .is_ok_and(|bytes| bytes.starts_with(&[0, 0, 0, 0]))
    {
        return Ok(None);
    }
    #[cfg(target_os = "macos")]
    {
        *_metadata = crate::apple::extras();
        if _metadata.contains_key("skip") {
            return Ok(None);
        }
        if let Some(file) = _metadata.get("file") {
            return local_file(Path::new(file));
        }
        if let Some(hex) = _metadata.get("color") {
            let text = context
                .get_text()
                .ok()
                .filter(|v| crate::model::color_value(v).is_some())
                .unwrap_or_else(|| hex.clone());
            let mut draft = Draft::plain(text)?;
            draft.html = context.get_html().ok().filter(|h| h.len() <= MAX_TEXT);
            return Ok(Some(draft));
        }
    }
    if context.has(ContentFormat::Files)
        && let Ok(paths) = context.get_files()
    {
        if paths.len() != 1 {
            return Ok(None);
        }
        let path = &paths[0];
        let local = if path.starts_with("file://") {
            Url::parse(path)
                .ok()
                .and_then(|url| url.to_file_path().ok())
        } else {
            Some(path.into())
        };
        return local.map_or(Ok(None), |path| local_file(&path));
    }
    // Prefer original representations before the OS bitmap fallback. The
    // previous PNG conversion discarded animation, metadata and TIFF precision.
    #[cfg(target_os = "macos")]
    const IMAGE_FORMATS: &[&str] = &[
        "public.png",
        "public.tiff",
        "public.jpeg",
        "com.compuserve.gif",
    ];
    #[cfg(target_os = "linux")]
    const IMAGE_FORMATS: &[&str] = &["image/png", "image/tiff", "image/jpeg", "image/gif"];
    #[cfg(target_os = "windows")]
    const IMAGE_FORMATS: &[&str] = &[
        "PNG",
        "image/png",
        "TIFF",
        "image/tiff",
        "JFIF",
        "JPEG",
        "image/jpeg",
        "GIF",
        "image/gif",
    ];
    for ty in IMAGE_FORMATS {
        if let Some(name) = formats.iter().find(|s| s.eq_ignore_ascii_case(ty))
            && let Ok(data) = context.get_buffer(name)
            && !data.is_empty()
        {
            ensure!(data.len() <= MAX_IMAGE, "图片数据超过大小限制");
            if matches!(
                image::guess_format(&data),
                Ok(ImageFormat::Png | ImageFormat::Tiff | ImageFormat::Jpeg | ImageFormat::Gif)
            ) {
                return Ok(Some(Draft::image(original_image(data)?)));
            }
        }
    }
    if context.has(ContentFormat::Image)
        && let Ok(content) = context.get_image()
    {
        let (width, height) = content.get_size();
        ensure!(
            u64::from(width) * u64::from(height) <= 40_000_000,
            "剪贴板图片尺寸过大"
        );
        let image = content
            .get_dynamic_image()
            .map_err(|error| anyhow!("{error}"))?;
        return Ok(Some(Draft::image(encode_image(image)?)));
    }
    let text = context
        .get_text()
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| _metadata.remove("text"))
        .unwrap_or_default();
    let html = context
        .get_html()
        .ok()
        .or_else(|| _metadata.remove("html"))
        .filter(|html| !html.is_empty() && html.len() <= MAX_TEXT);
    let rtf = context
        .get_rich_text()
        .ok()
        .filter(|rtf| !rtf.is_empty() && rtf.len() <= MAX_TEXT);
    if text.trim().is_empty() && html.is_none() && rtf.is_none() {
        return Ok(None);
    }
    if html.is_some() || rtf.is_some() {
        let kind = Draft::plain(text.clone())
            .ok()
            .map(|draft| draft.kind)
            .filter(|kind| *kind != Kind::Text)
            .unwrap_or(Kind::Html);
        return Ok(Some(Draft {
            kind,
            text,
            html,
            rtf,
            image: None,
        }));
    }
    Draft::plain(text).map(Some)
}

#[derive(Default)]
pub struct Writer {
    #[cfg(not(target_os = "macos"))]
    context: Option<ClipboardContext>,
    #[cfg(target_os = "linux")]
    restored_owner: Option<u32>,
    observed: Option<u64>,
    suppress: Option<(String, std::time::Instant)>,
}

impl Writer {
    pub fn serial(&self) -> Option<u64> {
        self.observed
    }
    pub fn reset(&mut self) {
        self.observed = platform::clipboard_version();
        self.suppress = None;
        #[cfg(target_os = "linux")]
        {
            self.restored_owner = None;
        }
    }

    pub fn write(&mut self, draft: &Draft) -> Result<String> {
        ensure!(self.write_checked(draft, None)?, "剪贴板在写入时发生变化");
        Ok(draft.hash())
    }

    pub fn write_files(&mut self, paths: &[std::path::PathBuf]) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            self.observed = Some(macos::write_files(paths)?);
        }
        #[cfg(not(target_os = "macos"))]
        {
            if self.context.is_none() {
                self.context = Some(context()?);
            }
            let files = paths
                .iter()
                .map(|path| {
                    if cfg!(target_os = "linux") {
                        Url::from_file_path(path)
                            .map(String::from)
                            .map_err(|_| anyhow!("无效的文件路径"))
                    } else {
                        path.to_str().map(String::from).context("无效的文件路径")
                    }
                })
                .collect::<Result<_>>()?;
            self.context
                .as_ref()
                .unwrap()
                .set_files(files)
                .map_err(|e| anyhow!("{e}"))?;
            self.observed = platform::clipboard_version();
            #[cfg(target_os = "linux")]
            {
                self.restored_owner = None;
            }
        }
        self.suppress = None;
        Ok(())
    }

    pub fn paste_preserving(
        &mut self,
        draft: &Draft,
        paste: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        self.paste_sequence(std::slice::from_ref(draft), paste)
    }

    // Hold the writer lock across the sequence. Snapshot only once so neither
    // intermediate pastes nor the restore change the "current" indicator.
    pub fn paste_sequence(
        &mut self,
        drafts: &[Draft],
        paste: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        ensure!(!drafts.is_empty(), "没有可粘贴的片段");
        drafts.iter().try_for_each(validate_file)?;
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let snapshot = Snapshot::capture().context("无法完整保留原剪贴板，已取消粘贴")?;
            self.paste_with_snapshot(snapshot, drafts, paste)
        }
        #[cfg(target_os = "linux")]
        self.paste_x11(drafts, paste)
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn paste_with_snapshot(
        &mut self,
        mut original: Snapshot,
        drafts: &[Draft],
        mut paste: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        let before = original.version();
        let mut temporary = None;
        let result = drafts.iter().try_for_each(|draft| {
            let version = original
                .write(draft, temporary)?
                .context("剪贴板已变更，已取消粘贴")?;
            temporary = Some(version);
            ensure!(original.owns(version), "剪贴板已变更，已取消粘贴");
            paste_and_wait(draft, drafts.len(), &mut paste)
        });
        // Even a failed later preparation leaves an earlier temporary item.
        // Restore only if we still own the last successfully written version.
        if let Some(version) = temporary
            && let Some(restored) = original.restore(version).context("无法恢复原剪贴板")?
        {
            // If a copy arrived before the monitor saw it, let it process
            // that copy after the paste instead of silently losing it.
            if self.observed == Some(before) {
                self.observed = Some(restored);
            }
        }
        result
    }

    fn write_checked(&mut self, draft: &Draft, expected: Option<u64>) -> Result<bool> {
        validate_file(draft)?;
        #[cfg(target_os = "macos")]
        {
            if let Some(serial) = macos::write(draft, expected)? {
                self.observed = Some(serial);
            } else {
                return Ok(false);
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            if expected.is_some() && platform::clipboard_version() != expected {
                return Ok(false);
            }
            if self.context.is_none() {
                self.context = Some(context()?);
            }
            let context = self.context.as_ref().unwrap();
            match draft.kind {
                Kind::File => {
                    let path = Path::new(&draft.text);
                    ensure!(path.is_file() || path.is_dir(), "原文件已移动或删除");
                    let value = if cfg!(target_os = "linux") {
                        Url::from_file_path(path)
                            .map_err(|_| anyhow!("无效的文件路径"))?
                            .into()
                    } else {
                        draft.text.clone()
                    };
                    context
                        .set_files(vec![value])
                        .map_err(|error| anyhow!("{error}"))?;
                }
                Kind::Image => {
                    let png = &draft.image.as_ref().context("图片数据不存在")?.data;
                    let image =
                        RustImageData::from_bytes(png).map_err(|error| anyhow!("{error}"))?;
                    context
                        .set_image(image)
                        .map_err(|error| anyhow!("{error}"))?;
                }
                _ if draft.html.is_some() || draft.rtf.is_some() => {
                    let mut formats = vec![ClipboardContent::Text(draft.text.clone())];
                    if let Some(html) = &draft.html {
                        formats.push(ClipboardContent::Html(html.clone()));
                    }
                    if let Some(rtf) = &draft.rtf {
                        formats.push(ClipboardContent::Rtf(rtf.clone()));
                    }
                    context.set(formats).map_err(|error| anyhow!("{error}"))?;
                }
                _ => context
                    .set_text(draft.text.clone())
                    .map_err(|error| anyhow!("{error}"))?,
            }
            #[cfg(target_os = "linux")]
            {
                self.restored_owner = None;
            }
            self.observed = platform::clipboard_version();
            self.suppress = Some((draft.hash(), std::time::Instant::now()));
        }
        Ok(true)
    }
}

fn validate_file(draft: &Draft) -> Result<()> {
    if draft.kind == Kind::File {
        let path = Path::new(&draft.text);
        ensure!(
            path.is_file() && std::fs::File::open(path).is_ok(),
            "原文件不可用"
        );
    }
    Ok(())
}

fn paste_and_wait(draft: &Draft, count: usize, paste: impl FnOnce() -> Result<()>) -> Result<()> {
    paste()?;
    // Posting the key events is asynchronous. Give the receiving app time
    // to read the pasteboard before the next item or the final restore.
    let delay = if count > 1 && matches!(draft.kind, Kind::File | Kind::Image) {
        300
    } else {
        200
    };
    std::thread::sleep(Duration::from_millis(delay));
    Ok(())
}

fn bounded_reader(data: &[u8]) -> Result<ImageReader<Cursor<&[u8]>>> {
    ensure!(data.len() <= MAX_IMAGE, "图片数据超过大小限制");
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(100_000);
    limits.max_image_height = Some(100_000);
    limits.max_alloc = Some(160_000_000);
    reader.limits(limits);
    Ok(reader)
}

fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let (width, height) = bounded_reader(data)?.into_dimensions()?;
    ensure!(
        width > 0
            && height > 0
            && width <= 100_000
            && height <= 100_000
            && u64::from(width) * u64::from(height) <= 40_000_000,
        "图片尺寸超过大小限制"
    );
    Ok((width, height))
}

fn original_image(data: Vec<u8>) -> Result<Image> {
    ensure!(
        matches!(
            image::guess_format(&data)?,
            ImageFormat::Png | ImageFormat::Tiff | ImageFormat::Jpeg | ImageFormat::Gif
        ),
        "不支持的图片格式"
    );
    let (width, height) = dimensions(&data)?;
    Ok(Image {
        data,
        width,
        height,
    })
}

pub fn paste_image(data: Vec<u8>) -> Result<Image> {
    // AppKit can write TIFF and PNG verbatim. Other backends publish RGBA
    // bitmaps and use the normalized PNG for clipboard change detection.
    if cfg!(target_os = "macos")
        && matches!(
            image::guess_format(&data)?,
            ImageFormat::Png | ImageFormat::Tiff
        )
    {
        return original_image(data);
    }
    decode_image(&data)
}

fn bounded_image(data: &[u8]) -> Result<DynamicImage> {
    dimensions(data)?;
    Ok(bounded_reader(data)?.decode()?)
}

pub fn decode_image(data: &[u8]) -> Result<Image> {
    encode_image(bounded_image(data)?)
}

pub fn preview_image(data: &[u8], size: u32) -> Result<Vec<u8>> {
    let image = bounded_image(data)?;
    let image = if image.width() > size || image.height() > size {
        image.thumbnail(size, size)
    } else {
        image
    };
    Ok(encode_image(image)?.data)
}

fn encode_image(image: DynamicImage) -> Result<Image> {
    let (width, height) = (image.width(), image.height());
    ensure!(
        width > 0
            && height > 0
            && width <= 100_000
            && height <= 100_000
            && u64::from(width) * u64::from(height) <= 40_000_000,
        "图片尺寸超过大小限制"
    );
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image.into_rgba8()).write_to(&mut png, ImageFormat::Png)?;
    let png = png.into_inner();
    ensure!(png.len() <= MAX_IMAGE, "图片数据超过大小限制");
    Ok(Image {
        data: png,
        width,
        height,
    })
}

pub fn thumbnail(data: &[u8], size: u32) -> Result<Vec<u8>> {
    preview_image(data, size)
}

#[cfg(test)]
mod image_tests {
    use super::*;
    use crate::store::Store;

    fn fixture(format: ImageFormat, width: u32, height: u32) -> Result<Vec<u8>> {
        let mut buffer = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(width, height).write_to(&mut buffer, format)?;
        Ok(buffer.into_inner())
    }

    #[test]
    fn capture_preserves_image_bytes_and_clipboard_uses_supported_formats() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(&dir.path().join("history.db"))?;
        for (format, uti) in [
            (ImageFormat::Png, "public.png"),
            (ImageFormat::Tiff, "public.tiff"),
            (ImageFormat::Jpeg, "public.jpeg"),
            (ImageFormat::Gif, "com.compuserve.gif"),
        ] {
            let bytes = fixture(format, 10, 14)?;
            let original = original_image(bytes.clone())?;
            assert_eq!((original.width, original.height), (10, 14));
            assert_eq!(Image::type_id(&original.data), uti);
            let id = store.capture(&Draft::image(original), None)?;
            assert_eq!(store.image_bytes(id)?, bytes);
            assert_eq!(image::guess_format(&store.image(id)?)?, ImageFormat::Png);
            let pasted = paste_image(store.image_bytes(id)?)?;
            if cfg!(target_os = "macos") && matches!(format, ImageFormat::Png | ImageFormat::Tiff) {
                assert_eq!(pasted.data, bytes);
            } else {
                assert_eq!(image::guess_format(&pasted.data)?, ImageFormat::Png);
            }
        }
        Ok(())
    }

    #[test]
    fn thumbnail_and_paste_apply_the_same_bounds_as_capture() -> Result<()> {
        let long = fixture(ImageFormat::Png, 1, 18000)?;
        assert_eq!(original_image(long.clone())?.height, 18000);
        assert_eq!(paste_image(long.clone())?.height, 18000);
        let thumb = thumbnail(&long, 140)?;
        assert!(dimensions(&thumb)?.1 <= 140);
        let too_large = fixture(ImageFormat::Png, 1, 100_001)?;
        assert!(original_image(too_large.clone()).is_err());
        assert!(paste_image(too_large.clone()).is_err());
        assert!(thumbnail(&too_large, 140).is_err());
        assert!(thumbnail(b"invalid", 100).is_err());
        Ok(())
    }
}
