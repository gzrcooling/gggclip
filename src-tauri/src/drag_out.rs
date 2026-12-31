use crate::{
    commands::AppState,
    selection::{self, INVALID_SELECTION, NO_TEXT, Part, append_text},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{Manager, State, WebviewWindow};
use tempfile::TempPath;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::Destination;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(crate) use windows::html_format;

const LIFETIME: Duration = Duration::from_secs(86_400);
const PREFIX: &str = "GGGclip Image ";
const RANDOM: usize = 12;

struct Prepared {
    payload: Payload,
    temporary: Vec<TempPath>,
    // A bridge may use the original text and image order after mouse-up.
    // No second lookup of a mutable history row is allowed at that point.
    #[cfg(target_os = "macos")]
    input: Vec<Part>,
}

#[derive(Clone, Copy)]
enum Outcome {
    Native(bool),
    #[cfg(target_os = "macos")]
    DingTalk(macos::Destination),
}

// A drag owns its data even if history is edited before the drop.
enum Payload {
    File(PathBuf),
    Files(Vec<PathBuf>),
    #[cfg(target_os = "macos")]
    Data(Vec<(&'static str, Vec<u8>)>),
    Text(DragText),
}

#[derive(Default)]
struct DragText {
    text: String,
    html: Option<String>,
    rtf: Option<String>,
    link: bool,
}

impl From<DragText> for Payload {
    #[cfg(not(target_os = "macos"))]
    fn from(detail: DragText) -> Self {
        Self::Text(detail)
    }

    #[cfg(target_os = "macos")]
    fn from(detail: DragText) -> Self {
        let mut formats = Vec::new();
        if let Some(html) = detail.html {
            formats.push(("public.html", html.into_bytes()));
        }
        if let Some(rtf) = detail.rtf {
            formats.push(("public.rtf", rtf.into_bytes()));
        }
        if detail.link
            && let Some(url) = crate::model::web_url(detail.text.trim())
        {
            formats.push(("public.url", url.as_str().as_bytes().to_vec()));
        }
        formats.push(("public.utf8-plain-text", detail.text.into_bytes()));
        Self::Data(formats)
    }
}

fn clean_expired(directory: &Path) -> Result<()> {
    for entry in fs::read_dir(directory)?.flatten() {
        let name = entry.file_name();
        let generated = name
            .to_str()
            .and_then(|s| s.strip_prefix(PREFIX))
            .and_then(|s| s.strip_suffix(".png"))
            .is_some_and(|token| {
                token.len() == RANDOM && token.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        if generated
            && entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry
                .metadata()
                .and_then(|info| info.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age >= LIFETIME)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

fn prepare_cache(directory: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(directory)?;
    ensure!(
        fs::symlink_metadata(directory)?.is_dir(),
        "拖放缓存目录不可用"
    );
    clean_expired(directory)
}

fn stage_png(directory: &Path, data: &[u8]) -> Result<TempPath> {
    let mut file = tempfile::Builder::new()
        .prefix(PREFIX)
        .rand_bytes(RANDOM)
        .suffix(".png")
        .tempfile_in(directory)?;
    file.write_all(data)?;
    file.flush()?;
    Ok(file.into_temp_path())
}

// Only the drag image comes from the WebView. The exported data always
// comes from the local store, looked up by the original clip ID.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CardPreview {
    png: String,
    width: f64,
    height: f64,
    offset_x: f64,
    offset_y: f64,
}

const MAX_PNG: usize = 4 * 1024 * 1024;

struct RenderedCard {
    png: Vec<u8>,
    #[cfg(target_os = "macos")]
    width: f64,
    #[cfg(target_os = "macos")]
    height: f64,
    #[cfg(target_os = "macos")]
    offset_x: f64,
    #[cfg(target_os = "macos")]
    offset_y: f64,
    #[cfg(not(target_os = "macos"))]
    hotspot: (i32, i32),
}

impl CardPreview {
    fn validate_size(&self, w: u32, h: u32) -> Result<()> {
        ensure!(
            (1.0..=1600.0).contains(&self.width)
                && (1.0..=512.0).contains(&self.height)
                && (0.0..=self.width).contains(&self.offset_x)
                && (0.0..=self.height).contains(&self.offset_y)
                && (1..=4800).contains(&w)
                && (1..=1536).contains(&h)
                && w * h <= 4 * 1024 * 1024,
            "拖动卡片尺寸或抓取位置无效"
        );
        // Both axes must match the same scale, allowing for the canvas
        // rounded to whole pixels on a fractional-DPI display.
        let (min, max): (f64, f64) = if cfg!(target_os = "macos") {
            (2.0, 2.0)
        } else if cfg!(target_os = "windows") {
            (1.0, 3.0)
        } else {
            (1.0, 1.0)
        };
        let lower = min
            .max((w as f64 - 1.) / self.width)
            .max((h as f64 - 1.) / self.height);
        let upper = max
            .min((w as f64 + 1.) / self.width)
            .min((h as f64 + 1.) / self.height);
        ensure!(lower <= upper, "拖动卡片比例不匹配");
        Ok(())
    }

    fn render(self) -> Result<RenderedCard> {
        ensure!(
            self.png.len() <= MAX_PNG.div_ceil(3) * 4,
            "拖动卡片预览过大"
        );
        let data = STANDARD.decode(&self.png).context("拖动卡片预览编码无效")?;
        ensure!(data.len() <= MAX_PNG, "拖动卡片预览过大");
        let mut decoder = png::Decoder::new_with_limits(
            std::io::Cursor::new(&data),
            png::Limits { bytes: MAX_PNG },
        );
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_transformations(png::Transformations::ALPHA);
        let header = decoder.read_header_info().context("拖动卡片预览格式无效")?;
        let (w, h) = header.size();
        self.validate_size(w, h)?;
        ensure!(
            !header.interlaced
                && header.bit_depth == png::BitDepth::Eight
                && matches!(
                    header.color_type,
                    png::ColorType::Rgb | png::ColorType::Rgba
                ),
            "拖动卡片预览不是标准画布图片"
        );
        let mut reader = decoder.read_info()?;
        ensure!(
            reader.info().animation_control.is_none(),
            "拖动卡片必须是静态图片"
        );

        // Validate the complete stream in bounded scratch space. All native
        // backends can place the image at the pointer's actual grab offset,
        // so no padding, resampling or second PNG encode is needed.
        let mut row = vec![0; (w * 4) as usize];
        for _ in 0..h {
            ensure!(reader.read_row(&mut row)?.is_some(), "拖动卡片预览不完整");
        }
        reader.finish()?;
        drop(reader);
        #[cfg(target_os = "macos")]
        return Ok(RenderedCard {
            png: data,
            width: self.width,
            height: self.height,
            offset_x: self.offset_x,
            offset_y: self.offset_y,
        });
        #[cfg(not(target_os = "macos"))]
        Ok(RenderedCard {
            png: data,
            hotspot: (
                ((self.offset_x * w as f64 / self.width).round() as i32).min(w as i32 - 1),
                ((self.offset_y * h as f64 / self.height).round() as i32).min(h as i32 - 1),
            ),
        })
    }
}

// Export a fresh fragment, never markup or external image references from
// a captured page. Plain-text editors can still choose the original text.
fn html_text(html: &mut String, text: &str) {
    html.push_str("<span style=\"white-space:pre-wrap\">");
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '\r' => {
                chars.next_if_eq(&'\n');
                html.push_str("<br>");
            }
            '\n' => html.push_str("<br>"),
            _ => html.push(ch),
        }
    }
    html.push_str("</span>");
}

fn merged_drag(parts: Vec<Part>, directory: &Path) -> Result<Prepared> {
    // Native file targets typically consume only the file list when present.
    // Only offer that format when it represents the *entire* selection.
    let files_only = parts
        .iter()
        .all(|p| matches!(p, Part::File(_) | Part::Image(_)));
    let mut temporary = vec![];
    let mut paths = vec![];
    let mut text = String::new();
    let mut html = String::from("<meta charset=\"utf-8\">");
    let mut image_bytes = 0;
    for part in &parts {
        if !files_only && !text.is_empty() {
            html.push_str("<br>");
        }
        match part {
            Part::Image(data) => {
                let png = if matches!(image::guess_format(data)?, image::ImageFormat::Png) {
                    std::borrow::Cow::Borrowed(data.as_slice())
                } else {
                    std::borrow::Cow::Owned(crate::clipboard::decode_image(data)?.data)
                };
                selection::account_image(&mut image_bytes, png.len())?;
                if temporary.is_empty() {
                    prepare_cache(directory)?;
                }
                let file = stage_png(directory, &png)?;
                if files_only {
                    paths.push(file.to_path_buf());
                } else {
                    html.push_str("<img src=\"data:image/png;base64,");
                    STANDARD.encode_string(&png, &mut html);
                    html.push_str("\">");
                    // A plain editor receives a usable local path rather than
                    // a base64 string, size label or an omitted image.
                    append_text(&mut text, file.to_string_lossy().into_owned())?;
                }
                temporary.push(file);
            }
            Part::File(path) if files_only => {
                selection::validate_file(Path::new(path))?;
                paths.push(PathBuf::from(path));
            }
            Part::Text(value) | Part::File(value) => {
                html_text(&mut html, value);
                append_text(&mut text, value.clone())?;
            }
            Part::Rich(_) => anyhow::bail!(NO_TEXT),
        }
    }
    let payload = if files_only {
        Payload::Files(paths)
    } else {
        Payload::Text(DragText {
            text,
            html: Some(html),
            ..DragText::default()
        })
    };
    Ok(Prepared {
        payload,
        temporary,
        #[cfg(target_os = "macos")]
        input: if files_only { vec![] } else { parts },
    })
}

fn prepare(
    store: &Mutex<Store>,
    id: i64,
    ids: Option<&[i64]>,
    directory: &Path,
) -> Result<Prepared> {
    let selection = ids.unwrap_or(std::slice::from_ref(&id));
    ensure!(selection.contains(&id), INVALID_SELECTION);
    if selection.len() > 1 {
        let parts = selection::read(&store.lock().unwrap(), selection)?;
        return merged_drag(parts, directory);
    }
    let (detail, image) = {
        let store = store
            .lock()
            .map_err(|_| anyhow::anyhow!("历史数据库不可用"))?;
        let detail = store.detail(id, "")?;
        let image = (detail.clip.kind == "image")
            .then(|| store.image(id))
            .transpose()?;
        (detail, image)
    };
    if let Some(png) = image {
        prepare_cache(directory)?;
        let temporary = stage_png(directory, &png)?;
        #[cfg(target_os = "macos")]
        let payload = {
            let url = url::Url::from_file_path(&temporary)
                .map_err(|_| anyhow::anyhow!("无效的拖放路径"))?;
            Payload::Data(vec![
                ("public.png", png),
                ("public.file-url", url.as_str().as_bytes().to_vec()),
            ])
        };
        #[cfg(not(target_os = "macos"))]
        let payload = Payload::File(temporary.to_path_buf());
        return Ok(Prepared {
            payload,
            temporary: vec![temporary],
            #[cfg(target_os = "macos")]
            input: vec![],
        });
    }
    #[cfg(target_os = "macos")]
    let input = if detail.clip.kind == "file" {
        vec![]
    } else if !detail.text.trim().is_empty() {
        vec![Part::Text(detail.text.clone())]
    } else {
        selection::text_part(String::new(), detail.html.clone(), detail.rtf.clone())
            .into_iter()
            .collect()
    };
    let payload = match detail.clip.kind.as_str() {
        "file" => {
            let path = PathBuf::from(detail.text);
            selection::validate_file(&path)?;
            Payload::File(path)
        }
        "text" | "color" | "link" | "html" => DragText {
            text: detail.text,
            html: detail.html,
            rtf: detail.rtf,
            link: detail.clip.kind == "link",
        }
        .into(),
        _ => anyhow::bail!("不支持此片段的原生拖放"),
    };
    Ok(Prepared {
        payload,
        temporary: vec![],
        #[cfg(target_os = "macos")]
        input,
    })
}

#[cfg(target_os = "macos")]
fn primary_down(_: &WebviewWindow) -> bool {
    objc2_app_kit::NSEvent::pressedMouseButtons() & 1 != 0
}

#[cfg(target_os = "windows")]
fn primary_down(_: &WebviewWindow) -> bool {
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
        WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON},
    };
    // SAFETY: Both calls take only numeric identifiers. GetAsyncKeyState
    // reports the physical button, including when the user swaps buttons.
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) == 0 {
            VK_LBUTTON
        } else {
            VK_RBUTTON
        };
        GetAsyncKeyState(i32::from(key)) < 0
    }
}

#[cfg(target_os = "linux")]
fn primary_down(native: &gtk::ApplicationWindow) -> bool {
    use gtk::prelude::{SeatExt, WidgetExt};
    let Some(window) = native.window() else {
        return false;
    };
    window
        .display()
        .default_seat()
        .and_then(|seat| seat.pointer())
        .is_some_and(|pointer| {
            window
                .device_position(&pointer)
                .3
                .contains(gtk::gdk::ModifierType::BUTTON1_MASK)
        })
}

#[tauri::command]
pub async fn start_drag(
    state: State<'_, Arc<AppState>>,
    id: i64,
    ids: Option<Vec<i64>>,
    preview: CardPreview,
    on_ready: tauri::ipc::Channel<()>,
    window: WebviewWindow,
) -> Result<bool, String> {
    let label = window.label().to_owned();
    let task = state.inner().clone();
    #[cfg(target_os = "macos")]
    let press = crate::platform::left_press_count();
    let directory = window
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("DraggedImages");
    let (preview, prepared) = tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        let card = preview.render()?;
        let prepared = if label == "main" {
            prepare(&task.store, id, ids.as_deref(), &directory)?
        } else {
            let ids = ids.context(INVALID_SELECTION)?;
            ensure!(label == format!("desktop-pin-{id}"), INVALID_SELECTION);
            merged_drag(
                crate::commands::read_selection(&task, &label, &ids)?,
                &directory,
            )?
        };
        Ok((card, prepared))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let Prepared {
        payload,
        temporary,
        #[cfg(target_os = "macos")]
        input,
    } = prepared;
    #[cfg(target_os = "macos")]
    let has_input = !input.is_empty();
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let native = window.clone();
    window
        .run_on_main_thread(move || {
            let launch = || -> Result<()> {
                #[cfg(target_os = "linux")]
                let native = native.gtk_window()?;
                // Preparing a large image can outlast the press. The macOS
                // backend synthesizes a drag event even after release.
                if !primary_down(&native) {
                    let _ = sender.send(Ok(Outcome::Native(false)));
                    return Ok(());
                }
                // A new physical press while the image was loading belongs
                // to a new gesture, even if the primary button is down again.
                #[cfg(target_os = "macos")]
                if press != crate::platform::left_press_count() {
                    let _ = sender.send(Ok(Outcome::Native(false)));
                    return Ok(());
                }
                let _ = on_ready.send(());
                let tx = sender.clone();
                #[cfg(not(target_os = "macos"))]
                let done = move |dropped| {
                    let _ = tx.send(Ok(Outcome::Native(dropped)));
                };
                #[cfg(target_os = "macos")]
                {
                    macos::start(&native, payload, preview, has_input, move |outcome| {
                        let _ = tx.send(Ok(outcome));
                    })
                }
                #[cfg(target_os = "windows")]
                {
                    windows::start(&native, payload, preview.png, preview.hotspot, done)
                }
                #[cfg(target_os = "linux")]
                {
                    linux::start(&native, payload, preview.png, preview.hotspot, done)
                }
            };
            if let Err(error) = launch() {
                let _ = sender.send(Err(format!("无法开始拖动，{error}")));
            }
        })
        .map_err(|e| e.to_string())?;
    let outcome = tokio::time::timeout(Duration::from_secs(300), receiver.recv())
        .await
        .map_err(|_| "等待拖放结束超时".to_owned())?
        .ok_or_else(|| "拖放会话已结束".to_owned())??;
    match outcome {
        Outcome::Native(dropped) => {
            // A receiver may only start reading after the OS reports a drop.
            // On cancellation TempPath unlinks the staged files immediately.
            if dropped {
                retain_files(temporary);
            }
            Ok(dropped)
        }
        #[cfg(target_os = "macos")]
        Outcome::DingTalk(target) => {
            // The custom destination consumes original data directly. The
            // HTML/plain-text drag's temporary PNG paths are no longer needed.
            drop(temporary);
            crate::commands::paste_ding_drop(state.inner().clone(), target, press, input).await?;
            Ok(true)
        }
    }
}

fn retain_files(temporary: Vec<TempPath>) {
    if !temporary.is_empty() {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(LIFETIME).await;
            drop(temporary);
        });
    }
}

// Explicit Copy uses the same rich and plain representations as a drag.
// Keep temp files alive for applications that open clipboard paths later.
pub(crate) fn copy_selection(state: &AppState, parts: Vec<Part>, directory: &Path) -> Result<()> {
    let Prepared {
        payload, temporary, ..
    } = merged_drag(parts, directory)?;
    let mut writer = state.clipboard.lock().unwrap();
    match payload {
        Payload::Files(paths) => writer.write_files(&paths)?,
        Payload::Text(detail) => {
            writer.write(&crate::model::Draft {
                kind: crate::model::Kind::Html,
                text: detail.text,
                html: detail.html,
                rtf: None,
                image: None,
            })?;
        }
        _ => unreachable!("multi-card export"),
    }
    state.current.lock().unwrap().clear();
    drop(writer);
    retain_files(temporary);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Draft, Image, MAX_TEXT},
        selection::TOO_LARGE,
    };
    use std::time::SystemTime;

    fn preview(w: u32, h: u32, x: f64, y: f64) -> CardPreview {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_compression(png::Compression::Fastest);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[31, 87, 193, 255].repeat((w * h) as usize))
            .unwrap();
        writer.finish().unwrap();
        let scale = if cfg!(target_os = "macos") { 2. } else { 1. };
        CardPreview {
            png: STANDARD.encode(data),
            width: w as f64 / scale,
            height: h as f64 / scale,
            offset_x: x,
            offset_y: y,
        }
    }

    #[test]
    fn drag_preview_preserves_every_card_pixel_and_grab_position() -> Result<()> {
        for (x, y) in [(0., 0.), (2.5, 6.), (6., 4.), (11., 1.), (12., 8.)] {
            let card = preview(24, 16, x, y);
            let original = STANDARD.decode(&card.png)?;
            let rendered = card.render()?;
            assert_eq!(rendered.png, original);
            #[cfg(not(target_os = "macos"))]
            assert_eq!(rendered.hotspot, (x.round() as i32, y.round() as i32));
            #[cfg(target_os = "macos")]
            assert_eq!(
                (
                    rendered.width,
                    rendered.height,
                    rendered.offset_x,
                    rendered.offset_y
                ),
                (12., 8., x, y)
            );
        }
        Ok(())
    }

    #[test]
    fn drag_rejects_invalid_card_data_sizes_and_offsets() {
        for (x, y) in [
            (-1., 0.),
            (26., 0.),
            (0., 17.),
            (f64::NAN, 0.),
            (0., f64::INFINITY),
        ] {
            assert!(preview(24, 16, x, y).render().is_err());
        }
        let mut wrong_scale = preview(24, 16, 0., 0.);
        wrong_scale.height *= 2.;
        assert!(wrong_scale.render().is_err());
        assert!(
            preview(24, 16, 0., 0.)
                .validate_size(u32::MAX, u32::MAX)
                .is_err()
        );
        for bad in [
            String::from("%%%%"),
            STANDARD.encode(b"not a png"),
            "A".repeat(MAX_PNG.div_ceil(3) * 4 + 1),
        ] {
            let mut card = preview(24, 16, 0., 0.);
            card.png = bad;
            assert!(card.render().is_err());
        }
        let mut truncated = preview(24, 16, 0., 0.);
        truncated.png.truncate(truncated.png.len() - 12);
        assert!(truncated.render().is_err());
    }

    fn assert_merged(merged: Prepared, expected: &str) {
        assert!(merged.temporary.is_empty());
        let Payload::Text(text) = merged.payload else {
            panic!("expected native text")
        };
        assert_eq!(text.text, expected);
        assert!(!text.link && text.rtf.is_none());
        let html = text.html.unwrap();
        assert!(html.starts_with("<meta charset=\"utf-8\">"));
        assert!(!html.contains("markup") && !html.contains("ignored"));
        assert_eq!(html.matches("<br>").count(), expected.matches('\n').count());
    }

    #[test]
    fn merged_drag_uses_full_text_in_click_order_without_stale_formats() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut rich = Draft::plain("一段很长的文本 ".repeat(400))?;
        rich.kind = crate::model::Kind::Html;
        rich.html = Some("<strong>markup</strong>".into());
        rich.rtf = Some(r"{\rtf1\ansi rich}".into());
        let a = store.capture(&rich, None)?;
        let url = "https://example.invalid/";
        let b = store.capture(&Draft::plain(url.into())?, None)?;
        let c = store.capture(&Draft::plain("#2277FF".into())?, None)?;
        let path = dir.path().join("不存在的文件.txt");
        let file = store.capture(&Draft::file(&path)?, None)?;
        let store = Mutex::new(store);
        let drag = prepare(&store, a, Some(&[b, file, a, c]), dir.path())?;
        store.lock().unwrap().delete(a)?;
        let newline = if cfg!(target_os = "windows") {
            "\r\n"
        } else {
            "\n"
        };
        assert_merged(
            drag,
            &[url, path.to_str().unwrap(), &rich.text, "#2277FF"].join(newline),
        );
        Ok(())
    }

    #[test]
    fn merged_drag_extracts_full_visible_text_from_html_only_cards() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(Path::new(":memory:"))?;
        let content = "完整正文".repeat(500);
        let mut draft = Draft::plain("rich".into())?;
        draft.kind = crate::model::Kind::Html;
        draft.text.clear();
        draft.html = Some(format!(
            "<style>b{{color:red}}</style><b>{content}</b><script>ignored</script>"
        ));
        let a = store.capture(&draft, None)?;
        let b = store.capture(&Draft::plain("line1\nline2\r\nline3".into())?, None)?;
        let drag = prepare(&Mutex::new(store), b, Some(&[a, b]), dir.path())?;
        let expected = if cfg!(target_os = "windows") {
            format!("{content}\r\nline1\r\nline2\r\nline3")
        } else {
            format!("{content}\nline1\nline2\r\nline3")
        };
        assert_merged(drag, &expected);
        Ok(())
    }

    #[test]
    fn merged_drag_rejects_incomplete_or_unrenderable_selection_instead_of_partial_export()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = dir.path().join("DraggedImages");
        let mut store = Store::open(Path::new(":memory:"))?;
        let a = store.capture(&Draft::plain("A".into())?, None)?;
        let b = store.capture(&Draft::plain("B".into())?, None)?;
        let image = store.capture(
            &Draft::image(Image {
                data: include_bytes!("../icons/status.png").to_vec(),
                width: 32,
                height: 32,
            }),
            None,
        )?;
        let mut draft = Draft::plain("rich".into())?;
        draft.kind = crate::model::Kind::Html;
        draft.text.clear();
        draft.rtf = Some(r"{\rtf1\ansi rich}".into());
        let rtf = store.capture(&draft, None)?;
        let store = Mutex::new(store);
        let error = |ids: &[i64]| {
            prepare(&store, a, Some(ids), &cache)
                .err()
                .unwrap()
                .to_string()
        };
        for ids in [&[][..], &[b], &[a, b, a]] {
            assert_eq!(error(ids), INVALID_SELECTION);
        }
        assert_eq!(error(&[a, 9999]), "找不到片段");
        assert_eq!(error(&[a, image, 9999]), "找不到片段");
        assert_eq!(error(&[a, rtf]), NO_TEXT);
        assert!(!cache.exists());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn chat_drop_uses_the_drag_snapshot_in_click_order() -> Result<()> {
        use crate::model::Kind;
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(Path::new(":memory:"))?;
        let a = store.capture(&Draft::plain("甲".into())?, None)?;
        let b = store.capture(&Draft::plain("乙".into())?, None)?;
        let mut html = Draft::plain("rich".into())?;
        html.kind = Kind::Html;
        html.text.clear();
        html.html = Some("<b>原文</b>".into());
        let rich = store.capture(&html, None)?;
        let store = Mutex::new(store);
        let single = prepare(&store, a, None, dir.path())?;
        let batch = prepare(&store, a, Some(&[b, a, rich]), dir.path())?;
        let rich_only = prepare(&store, rich, None, dir.path())?;
        store.lock().unwrap().delete(a)?;
        assert_eq!(selection::paste_plan(single.input)?[0].text, "甲");
        assert_eq!(selection::paste_plan(rich_only.input)?[0].text, "原文");
        let plan = selection::paste_plan(batch.input)?;
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].text, "乙\n甲\n原文");
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn chat_drop_keeps_original_attachments_without_temporary_image_paths() -> Result<()> {
        use crate::model::Kind;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("原文件.txt");
        fs::write(&file, "original")?;
        let png = include_bytes!("../icons/status.png");
        let result = merged_drag(
            vec![
                Part::Image(png.to_vec()),
                Part::Text("甲".into()),
                Part::Text("乙".into()),
                Part::Image(png.to_vec()),
                Part::File(file.to_str().unwrap().into()),
            ],
            &dir.path().join("cache"),
        )?;
        drop(result.temporary);
        let plan = selection::paste_plan(result.input)?;
        assert_eq!(
            plan.iter().map(|p| p.kind).collect::<Vec<_>>(),
            [Kind::Image, Kind::Text, Kind::Image, Kind::File]
        );
        assert_eq!(plan[1].text, "甲\n乙");
        assert_eq!(plan[3].text, file.to_str().unwrap());
        assert_eq!(plan[0].image.as_ref().unwrap().data, png);
        Ok(())
    }

    #[test]
    fn mixed_drag_inlines_images_escapes_text_and_does_not_lose_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("a & b.txt");
        fs::write(&file, "original")?;
        let cache = dir.path().join("cache");
        let png = include_bytes!("../icons/status.png");
        let parts = vec![
            Part::Text("甲 <script>&\r\n换行".into()),
            Part::Image(png.to_vec()),
            Part::File(file.to_str().unwrap().into()),
            Part::Image(png.to_vec()),
            Part::Text("乙".into()),
        ];
        let Prepared {
            payload, temporary, ..
        } = merged_drag(parts, &cache)?;
        let Payload::Text(drag) = payload else {
            panic!("expected HTML and text")
        };
        let html = drag.html.unwrap();
        assert!(html.contains("甲 &lt;script&gt;&amp;<br>换行"));
        assert!(!html.contains("<script>"));
        let images = format!(
            "<img src=\"data:image/png;base64,{}\">",
            STANDARD.encode(png)
        );
        let segments = html.split(&images).collect::<Vec<_>>();
        assert_eq!(segments.len(), 3);
        assert!(segments[1].contains("a &amp; b.txt"));
        assert!(segments[2].contains("乙"));
        assert_eq!(temporary.len(), 2);
        assert_eq!(
            drag.text.lines().collect::<Vec<_>>(),
            [
                "甲 <script>&",
                "换行",
                temporary[0].to_str().unwrap(),
                file.to_str().unwrap(),
                temporary[1].to_str().unwrap(),
                "乙"
            ]
        );
        drop(temporary);
        assert_eq!(fs::read_dir(&cache)?.count(), 0);
        assert!(file.exists());
        Ok(())
    }

    #[test]
    fn attachment_selection_exports_ordered_real_files_and_cleans_only_staged_images() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let cache = dir.path().join("cache");
        let path = dir.path().join("原文件.txt");
        fs::write(&path, "original")?;
        let mut store = Store::open(Path::new(":memory:"))?;
        let file = store.capture(&Draft::file(&path)?, None)?;
        let png = include_bytes!("../icons/status.png");
        let image = store.capture(
            &Draft::image(Image {
                data: png.to_vec(),
                width: 32,
                height: 32,
            }),
            None,
        )?;
        let store = Mutex::new(store);
        let result = prepare(&store, file, Some(&[image, file]), &cache)?;
        #[cfg(target_os = "macos")]
        {
            assert!(result.input.is_empty());
            for id in [file, image] {
                assert!(prepare(&store, id, None, &cache)?.input.is_empty());
            }
        }
        let Payload::Files(paths) = &result.payload else {
            panic!("expected files")
        };
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[1], path);
        assert_eq!(fs::read(&paths[0])?, png);
        drop(result);
        assert_eq!(fs::read_dir(&cache)?.count(), 0);
        assert!(path.exists());
        fs::remove_file(path)?;
        assert!(prepare(&store, image, Some(&[image, file]), &cache).is_err());
        assert_eq!(fs::read_dir(cache)?.count(), 0);
        Ok(())
    }

    #[test]
    fn merged_drag_limit_counts_separators_and_utf8_bytes() -> Result<()> {
        let separator = if cfg!(target_os = "windows") { 2 } else { 1 };
        let mut text = "x".repeat(MAX_TEXT - separator - "中".len());
        append_text(&mut text, "中".into())?;
        assert_eq!(text.len(), MAX_TEXT);
        text.pop();
        assert_eq!(
            append_text(&mut text, "中".into()).unwrap_err().to_string(),
            TOO_LARGE
        );
        assert_eq!(
            append_text(&mut text, "\0".into()).unwrap_err().to_string(),
            NO_TEXT
        );
        Ok(())
    }

    #[test]
    fn drag_uses_the_original_file_but_never_removes_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("文件 name.txt");
        fs::write(&path, "sample")?;
        let mut store = Store::open(&dir.path().join("history.db"))?;
        let id = store.capture(&Draft::file(&path)?, None)?;
        let store = Mutex::new(store);
        let item = prepare(&store, id, None, dir.path())?;
        assert!(matches!(&item.payload, Payload::File(original) if *original == path));
        assert!(item.temporary.is_empty());
        drop(item);
        assert_eq!(fs::read_to_string(&path)?, "sample");
        fs::remove_file(path)?;
        assert!(prepare(&store, id, None, dir.path()).is_err());
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn native_text_drag_uses_store_data_instead_of_card_preview() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut draft = Draft::plain("完整内容 ".repeat(1000))?;
        draft.kind = crate::model::Kind::Html;
        draft.html = Some(format!("<b>{}</b>", draft.text));
        let id = store.capture(&draft, None)?;
        let item = prepare(&Mutex::new(store), id, None, dir.path())?;
        assert!(item.temporary.is_empty());
        let Payload::Text(detail) = item.payload else {
            panic!("expected native text")
        };
        assert_eq!(detail.text, draft.text);
        assert_eq!(detail.html, draft.html);
        assert_ne!(draft.preview(), detail.text);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn representations<'a>(payload: &'a Payload) -> impl Fn(&str) -> Option<&'a [u8]> {
        let Payload::Data(formats) = payload else {
            panic!("expected native representations")
        };
        move |mime| {
            formats
                .iter()
                .find(|(key, _)| *key == mime)
                .map(|(_, bytes)| bytes.as_slice())
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_drag_keeps_complete_rich_representations_until_the_last_request() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut rich = Draft::plain("第一行\n第二行。".repeat(400))?;
        rich.kind = crate::model::Kind::Html;
        rich.html = Some(format!("<strong>{}</strong>", rich.text));
        rich.rtf = Some(r"{\rtf1\ansi\b sample}".into());
        let id = store.capture(&rich, None)?;
        let store = Mutex::new(store);
        let drag = prepare(&store, id, None, dir.path())?;
        assert!(drag.temporary.is_empty());
        let provider = representations(&drag.payload);
        store.lock().unwrap().delete(id)?;
        for _ in 0..2 {
            assert_eq!(
                provider("public.utf8-plain-text"),
                Some(rich.text.as_bytes())
            );
            assert_eq!(
                provider("public.html"),
                rich.html.as_deref().map(str::as_bytes)
            );
            assert_eq!(
                provider("public.rtf"),
                rich.rtf.as_deref().map(str::as_bytes)
            );
            assert!(provider("public.file-url").is_none());
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_drag_adds_url_only_for_valid_web_links_and_preserves_plain_text() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Mutex::new(Store::open(Path::new(":memory:"))?);
        for (text, url) in [
            ("普通文字", None),
            ("#2277FF", None),
            ("https://example.invalid multi word", None),
            ("https://", None),
            ("file:///example.txt", None),
            (
                " http://example.invalid/path\n",
                Some("http://example.invalid/path"),
            ),
            (
                "https://example.invalid/图",
                Some("https://example.invalid/%E5%9B%BE"),
            ),
        ] {
            let id = store
                .lock()
                .unwrap()
                .capture(&Draft::plain(text.to_owned())?, None)?;
            let prepared = prepare(&store, id, None, dir.path())?;
            let provider = representations(&prepared.payload);
            assert_eq!(provider("public.utf8-plain-text"), Some(text.as_bytes()));
            assert_eq!(provider("public.url"), url.map(str::as_bytes));
        }
        Ok(())
    }

    #[test]
    fn temporary_png_is_private_unique_and_cleaned_after_cancellation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = dir.path().join("DraggedImages");
        let mut store = Store::open(&dir.path().join("history.db"))?;
        let png = include_bytes!("../icons/status.png").to_vec();
        let id = store.capture(
            &Draft::image(Image {
                data: png.clone(),
                width: 32,
                height: 32,
            }),
            None,
        )?;
        let store = Mutex::new(store);
        let first = prepare(&store, id, None, &cache)?;
        let second = prepare(&store, id, None, &cache)?;
        let file = first.temporary[0].to_path_buf();
        let other = second.temporary[0].to_path_buf();
        assert_ne!(file, other);
        assert_eq!(fs::read(&file)?, png);
        #[cfg(target_os = "macos")]
        {
            let provider = representations(&first.payload);
            assert_eq!(provider("public.png"), Some(png.as_slice()));
            let bytes = provider("public.file-url").unwrap();
            assert_eq!(
                url::Url::parse(std::str::from_utf8(bytes)?)?
                    .to_file_path()
                    .unwrap(),
                file
            );
        }
        #[cfg(not(target_os = "macos"))]
        assert!(matches!(&first.payload, Payload::File(path) if *path == file));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o077, 0);
        }
        drop(first.temporary);
        assert!(!file.exists());
        let keep = cache.join("other.png");
        fs::write(&keep, "keep")?;
        for file in [&other, &keep] {
            fs::File::options()
                .write(true)
                .open(file)?
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000))?;
        }
        clean_expired(&cache)?;
        assert!(!other.exists());
        assert!(keep.exists());
        Ok(())
    }
}
