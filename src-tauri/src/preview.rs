//! Bounded local previews. Only Markdown files with a complete snapshot are editable.
use crate::{
    clipboard,
    model::{MAX_IMAGE, MAX_TEXT},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use encoding_rs::GB18030;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use tauri::http::{Request, Response, StatusCode, header};

#[cfg(not(target_os = "macos"))]
mod svg;

const EXCERPT: usize = 65_536;
const CHUNK: u64 = 2 * 1024 * 1024;

#[derive(Serialize, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Preview {
    Text { text: String, truncated: bool },
    Markdown { text: String, stamp: Option<String> },
    Image { png: String },
    Audio,
    Video,
    Unsupported,
}

pub fn file_path(store: &Store, id: i64) -> Result<PathBuf> {
    let detail = store.detail(id, "")?;
    let path = PathBuf::from(detail.text);
    ensure!(
        detail.clip.kind == "file" && path.is_absolute(),
        "请选择文件片段"
    );
    Ok(path)
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn markdown(path: &Path) -> bool {
    matches!(extension(path).as_str(), "md" | "markdown")
}

fn media_type(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "mp3" | "mp2" | "mpga" => "audio/mpeg",
        "wav" | "wave" => "audio/wav",
        "m4a" | "m4b" | "m4r" | "mp4a" => "audio/mp4",
        "aac" | "adts" => "audio/aac",
        "aif" | "aiff" | "aifc" => "audio/aiff",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "mka" => "audio/x-matroska",
        "weba" => "audio/webm",
        "caf" => "audio/x-caf",
        "ac3" => "audio/ac3",
        "eac3" => "audio/eac3",
        "mid" | "midi" => "audio/midi",
        "wma" => "audio/x-ms-wma",
        "flac" => "audio/flac",
        "webm" => "video/webm",
        "mp4" | "m4v" | "mp4v" => "video/mp4",
        "mov" | "qt" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mpg" | "mpeg" | "mpe" | "m1v" | "m2v" => "video/mpeg",
        "mts" | "m2ts" | "m2t" => "video/mp2t",
        "3gp" | "3gpp" => "video/3gpp",
        "3g2" | "3gpp2" => "video/3gpp2",
        "dv" => "video/x-dv",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "mkv" => "video/x-matroska",
        "ogv" => "video/ogg",
        _ => return None,
    })
}

#[derive(PartialEq, Eq)]
enum Content {
    Image,
    Document,
    Audio,
    Video,
    Text,
    Unknown,
    Unsupported,
}

#[cfg(target_os = "macos")]
fn apple_content(target: &Path, movie: bool) -> Content {
    use std::ffi::{CString, c_char};
    unsafe extern "C" {
        fn ggg_apple_preview_kind(path: *const c_char, movie: bool) -> u8;
    }
    let Ok(path) = CString::new(target.as_os_str().as_encoded_bytes()) else {
        return Content::Unknown;
    };
    // Swift borrows this nul-terminated path only for the duration of the call.
    match unsafe { ggg_apple_preview_kind(path.as_ptr(), movie) } {
        1 => Content::Image,
        2 => Content::Text,
        3 => Content::Audio,
        _ => Content::Unknown,
    }
}

fn content_type(target: &Path, ext: &str) -> Content {
    // Keep this allowlist in sync with the media protocol. In particular, do
    // not hand playlists containing external URLs to the player.
    if let Some(mime) = media_type(ext) {
        if mime.starts_with("audio/") {
            return Content::Audio;
        }
        #[cfg(target_os = "macos")]
        if apple_content(target, true) == Content::Audio {
            return Content::Audio;
        }
        return Content::Video;
    }
    match ext {
        "pdf" | "rtf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "odt" | "odp"
        | "ods" | "pages" | "numbers" | "key" => return Content::Document,
        "zip" | "gz" | "7z" | "rar" | "dmg" | "exe" => return Content::Unsupported,
        "ai" | "psd" | "psb" | "raw" | "dng" | "heif" | "heic" | "icns" | "jxl" | "svgz"
        | "jfif" | "avif" => return Content::Image,
        _ => {}
    }
    let mime = mime_guess::from_path(target)
        .first_raw()
        .unwrap_or_default();
    if mime.starts_with("image/") {
        return Content::Image;
    }
    if mime.starts_with("text/")
        || matches!(
            ext,
            "md" | "markdown"
                | "log"
                | "json"
                | "jsonl"
                | "xml"
                | "ts"
                | "tsx"
                | "rs"
                | "swift"
                | "py"
                | "sh"
                | "go"
                | "yaml"
                | "yml"
                | "toml"
                | "ini"
                | "conf"
                | "sql"
        )
    {
        return Content::Text;
    }
    #[cfg(target_os = "macos")]
    return apple_content(target, false);
    #[cfg(not(target_os = "macos"))]
    Content::Unknown
}

#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    Utf16(bool),
    Utf32(bool),
    Chinese,
}
use Encoding::*;

const MARKS: &[(&[u8], Encoding)] = &[
    (&[0, 0, 254, 255], Utf32(false)),
    (&[255, 254, 0, 0], Utf32(true)),
    (&[239, 187, 191], Utf8),
    (&[254, 255], Utf16(false)),
    (&[255, 254], Utf16(true)),
];

impl Encoding {
    fn decode(self, data: &[u8]) -> Option<String> {
        match self {
            Utf8 => std::str::from_utf8(data).ok().map(str::to_owned),
            Utf16(le) if data.len().is_multiple_of(2) => {
                char::decode_utf16(data.as_chunks::<2>().0.iter().map(|&bytes| {
                    if le {
                        u16::from_le_bytes(bytes)
                    } else {
                        u16::from_be_bytes(bytes)
                    }
                }))
                .collect::<Result<String, _>>()
                .ok()
            }
            Utf32(le) if data.len().is_multiple_of(4) => data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&bytes| {
                    char::from_u32(if le {
                        u32::from_le_bytes(bytes)
                    } else {
                        u32::from_be_bytes(bytes)
                    })
                })
                .collect(),
            Chinese => GB18030
                .decode_without_bom_handling_and_without_replacement(data)
                .map(|v| v.into_owned()),
            _ => None,
        }
    }

    fn encode(self, text: &str, mark: &[u8]) -> Result<Vec<u8>> {
        let mut out = mark.to_vec();
        match self {
            Utf8 => out.extend_from_slice(text.as_bytes()),
            Utf16(le) => {
                for c in text.encode_utf16() {
                    out.extend(if le { c.to_le_bytes() } else { c.to_be_bytes() });
                }
            }
            Utf32(le) => {
                for c in text.chars().map(u32::from) {
                    out.extend(if le { c.to_le_bytes() } else { c.to_be_bytes() });
                }
            }
            Chinese => {
                let (bytes, _, lossy) = GB18030.encode(text);
                ensure!(!lossy, "无法以原有编码保存，请检查修改内容");
                out.extend_from_slice(&bytes);
            }
        }
        Ok(out)
    }
}

struct Document {
    text: String,
    mark: &'static [u8],
    encoding: Encoding,
}

fn decode(data: &[u8], truncated: bool, declared: bool) -> Option<Document> {
    let marked = MARKS
        .iter()
        .find(|(mark, _)| data.starts_with(mark))
        .copied();
    let (mark, encoding) = marked.unwrap_or((&[], Utf8));
    let content = &data[mark.len()..];
    let attempt = |enc: Encoding| {
        let max_tail = if truncated { 3.min(content.len()) } else { 0 };
        let text = (0..=max_tail).find_map(|tail| enc.decode(&content[..content.len() - tail]))?;
        if text
            .bytes()
            .any(|b| b < 32 && !matches!(b, 9 | 10 | 12 | 13))
        {
            return None;
        }
        Some(Document {
            text,
            mark,
            encoding: enc,
        })
    };
    attempt(encoding).or_else(|| {
        if declared && marked.is_none() {
            attempt(Chinese)
        } else {
            None
        }
    })
}

fn stamp(target: &Path, bytes: &[u8]) -> String {
    // Include the resolved path so retargeting a symlink to identical bytes is a conflict.
    let mut hash = Sha256::new();
    hash.update(target.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(bytes);
    format!("{:x}", hash.finalize())
}

fn read(file: File, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn oversized_line(s: &str) -> bool {
    s.split('\n').any(|line| line.len() > EXCERPT)
}

pub fn load(path: &Path) -> Result<Preview> {
    inspect(path, false)
}

pub fn card(path: &Path) -> Result<Preview> {
    // Never probe network shares automatically from a history card.
    #[cfg(target_os = "windows")]
    if path.to_string_lossy().starts_with(r"\") || path.to_string_lossy().starts_with("//") {
        return Ok(Preview::Unsupported);
    }
    inspect(path, true)
}

// The portable ICO decoder requires RGBA8, even though some writers embed
// opaque RGB PNGs. Inspect only the ICO directory and fixed-size PNG headers,
// then decode at most one bounded, non-nested image.
fn opaque_icon_png(data: &[u8]) -> Option<&[u8]> {
    if data.len() > MAX_IMAGE || !data.starts_with(b"\0\0\x01\0") {
        return None;
    }
    let count = u16::from_le_bytes(data.get(4..6)?.try_into().ok()?);
    let table_end = 6 + usize::from(count) * 16;
    let dimension = |n: u8| if n == 0 { 256 } else { u32::from(n) };
    let (entries, _) = data.get(6..table_end)?.as_chunks::<16>();
    entries
        .iter()
        .filter_map(|entry| {
            let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
            if offset < table_end || entry[3] != 0 || !matches!(&entry[4..6], [0 | 1, 0]) {
                return None;
            }
            let png = data.get(offset..offset.checked_add(length)?)?;
            let width = dimension(entry[0]);
            let height = dimension(entry[1]);
            if !png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                || png.get(16..20)? != width.to_be_bytes()
                || png.get(20..24)? != height.to_be_bytes()
                || png.get(24..26)? != [8, 2] // 8-bit truecolor without alpha
                || !png.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82")
            {
                return None;
            }
            Some((width * height, png))
        })
        .max_by_key(|(area, _)| *area)
        .map(|(_, png)| png)
}

fn raster_preview(data: &[u8], side: u32) -> Option<Vec<u8>> {
    clipboard::preview_image(data, side)
        .ok()
        .or_else(|| clipboard::preview_image(opaque_icon_png(data)?, side).ok())
}

fn inspect(path: &Path, card: bool) -> Result<Preview> {
    ensure!(path.is_file(), "原文件已移动、删除或不是普通文件");
    let target = path.canonicalize()?;
    let mut file = File::open(&target).context("无法读取原文件，请检查文件权限")?;
    let size = file.metadata()?.len();
    let ext = extension(&target);
    let mut content = content_type(&target, &ext);
    // Some clipboard sources save an image under a temporary, extensionless name.
    // Only sniff a small header for these files, never the whole payload.
    if content == Content::Unknown {
        let mut header = [0; 32];
        let count = file.read(&mut header)?;
        file.rewind()?;
        use image::ImageFormat::{Bmp, Gif, Ico, Jpeg, Png, Tiff, WebP};
        if matches!(
            image::guess_format(&header[..count]),
            Ok(Bmp | Gif | Ico | Jpeg | Png | Tiff | WebP)
        ) {
            content = Content::Image;
        }
    }
    #[cfg(target_os = "macos")]
    if (matches!(content, Content::Image | Content::Document) || card && content == Content::Video)
        && let Some(png) = crate::apple::thumbnail(&target, card, content == Content::Video)
    {
        return Ok(Preview::Image { png });
    }
    match content {
        Content::Audio => return Ok(Preview::Audio),
        Content::Video => return Ok(Preview::Video),
        Content::Image => {
            let side = if card { 520 } else { 1400 };
            #[cfg(not(target_os = "macos"))]
            if ext == "svg" {
                let data = read(file, svg::MAX_SIZE)?;
                return Ok(match svg::rasterize(&data, side) {
                    Some(png) => Preview::Image {
                        png: STANDARD.encode(png),
                    },
                    None => Preview::Unsupported,
                });
            }
            // Image I/O downsamples from the URL before this fallback, even for
            // files larger than the clipboard's encoded-image size limit.
            ensure!(size <= MAX_IMAGE as u64, "图片过大，无法在应用中预览");
            let data = read(file, MAX_IMAGE)?;
            return Ok(match raster_preview(&data, side) {
                Some(png) => Preview::Image {
                    png: STANDARD.encode(png),
                },
                None => Preview::Unsupported,
            });
        }
        Content::Document | Content::Unsupported => return Ok(Preview::Unsupported),
        Content::Text | Content::Unknown => {}
    }
    let md = markdown(path);
    let declared = md || content == Content::Text;
    let limit = if card {
        4096
    } else if md && size <= MAX_TEXT as u64 {
        MAX_TEXT
    } else {
        EXCERPT
    };
    let bytes = read(file, limit)?;
    let truncated = bytes.len() > limit;
    let data = if truncated {
        &bytes[..limit.min(EXCERPT)]
    } else {
        &bytes[..]
    };
    let Some(doc) = decode(data, truncated, declared) else {
        return Ok(Preview::Unsupported);
    };
    if md && !card {
        let huge = oversized_line(&doc.text);
        return Ok(Preview::Markdown {
            stamp: (!truncated && !huge).then(|| stamp(&target, data)),
            text: if huge {
                doc.text.chars().take(8192).collect()
            } else {
                doc.text
            },
        });
    }
    Ok(Preview::Text {
        text: doc.text,
        truncated,
    })
}

pub fn save(path: &Path, text: &str, expected: &str) -> Result<String> {
    ensure!(
        markdown(path) && path.is_file(),
        "Markdown 原文件已移动或删除"
    );
    ensure!(
        !oversized_line(text) && text.len() <= MAX_TEXT * 2,
        "Markdown 超出编辑大小限制"
    );
    let target = path.canonicalize()?;
    let bytes = read(File::open(&target)?, MAX_TEXT)?;
    ensure!(
        bytes.len() <= MAX_TEXT && stamp(&target, &bytes) == expected,
        "原文件已被修改，请另存草稿后重新打开"
    );
    let doc = decode(&bytes, false, true).context("原文件编码无法识别")?;
    ensure!(!oversized_line(&doc.text), "只读节选无法保存");
    let first = doc
        .text
        .find(['\r', '\n'])
        .map(|pos| &doc.text[pos..])
        .unwrap_or("");
    let ending = if first.starts_with("\r\n") {
        "\r\n"
    } else if first.starts_with('\r') {
        "\r"
    } else {
        "\n"
    };
    let normalized = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', ending);
    let output = doc.encoding.encode(&normalized, doc.mark)?;
    ensure!(
        output.len() <= MAX_TEXT && !oversized_line(&normalized),
        "Markdown 超出编辑大小限制"
    );
    ensure!(
        !target.metadata()?.permissions().readonly(),
        "原文件为只读，无法保存"
    );
    ensure!(
        path.canonicalize()? == target && read(File::open(&target)?, bytes.len())? == bytes,
        "原文件已被修改，请另存草稿后重新打开"
    );
    crate::commands::atomic_file(&target, &output)?;
    Ok(stamp(&target, &output))
}

// The player requests a clip ID, never an arbitrary file path. Limit each range
// to avoid reading a whole movie into the WebView process.
fn range(value: &str, size: u64) -> Option<(u64, u64)> {
    let (unit, bounds) = value.trim().split_once('=')?;
    let (start, end) = bounds.split_once('-')?;
    if !unit.eq_ignore_ascii_case("bytes")
        || !start
            .bytes()
            .chain(end.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let start = if start.is_empty() {
        size.saturating_sub(end.parse().ok()?)
    } else {
        let start = start.parse::<u64>().ok()?;
        if !end.is_empty() {
            let last = end.parse::<u64>().ok()?.min(size.checked_sub(1)?);
            return (start <= last).then(|| (start, last.min(start.saturating_add(CHUNK - 1))));
        }
        start
    };
    (start < size).then(|| (start, (size - 1).min(start.saturating_add(CHUNK - 1))))
}

pub fn media(
    store: &std::sync::Mutex<Store>,
    request: &Request<Vec<u8>>,
) -> Result<Response<Vec<u8>>> {
    let head = request.method() == "HEAD";
    ensure!(head || request.method() == "GET", "无效请求");
    let raw_id = request
        .uri()
        .path()
        .strip_prefix('/')
        .context("无效的片段编号")?;
    ensure!(
        raw_id.bytes().all(|byte| byte.is_ascii_digit()),
        "无效的片段编号"
    );
    let id: i64 = raw_id.parse()?;
    let path = file_path(&store.lock().unwrap(), id)?;
    ensure!(path.is_file(), "原文件不可用");
    let target = path.canonicalize()?;
    let mime = media_type(&extension(&target)).context("不支持的媒体格式")?;
    let mut file = File::open(target)?;
    let size = file.metadata()?.len();
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store");
    if head {
        return Ok(response.header(header::CONTENT_LENGTH, size).body(vec![])?);
    }
    let requested = request
        .headers()
        .get(header::RANGE)
        .map(|v| v.to_str())
        .transpose()?;
    let Some((start, end)) = range(requested.unwrap_or("bytes=0-"), size) else {
        return Ok(response
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{size}"))
            .header(header::CONTENT_LENGTH, 0)
            .body(vec![])?);
    };
    if requested.is_some() || end + 1 < size {
        response = response
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    let mut data = vec![0; (end - start + 1) as usize];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut data)?;
    Ok(response
        .header(header::CONTENT_LENGTH, data.len())
        .body(data)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn bounded_text_handles_binary_empty_and_partial_characters() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("file.txt");
        fs::write(&path, "")?;
        assert!(matches!(load(&path)?, Preview::Text {text,truncated:false} if text.is_empty()));
        fs::write(&path, b"a\0b")?;
        assert!(matches!(load(&path)?, Preview::Unsupported));
        fs::write(&path, format!("{}起点", "x".repeat(EXCERPT - 1)))?;
        assert!(
            matches!(load(&path)?,Preview::Text {text,truncated:true} if text == "x".repeat(EXCERPT-1))
        );
        fs::remove_file(&path)?;
        assert!(load(&path).is_err());
        Ok(())
    }

    #[test]
    fn markdown_saves_preserve_encoding_bom_and_crlf() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("notes.MD");
        for &(mark, encoding) in MARKS.iter().chain([(&[][..], Chinese), (&[], Utf8)].iter()) {
            fs::write(&path, encoding.encode("# 记录\r\n内容", mark)?)?;
            let Preview::Markdown {
                text,
                stamp: Some(stamp),
            } = load(&path)?
            else {
                panic!()
            };
            assert_eq!(text, "# 记录\r\n内容");
            let next = save(&path, "# 修改\n成功", &stamp)?;
            assert_eq!(fs::read(&path)?, encoding.encode("# 修改\r\n成功", mark)?);
            fs::write(&path, "外部改动")?;
            assert!(save(&path, "冲突", &next).is_err());
            assert_eq!(fs::read_to_string(&path)?, "外部改动");
        }
        Ok(())
    }

    #[test]
    fn markdown_large_files_and_long_lines_are_read_only() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.markdown");
        fs::write(&path, "x".repeat(EXCERPT + 1))?;
        assert!(matches!(load(&path)?,Preview::Markdown {text,stamp:None} if text.len()==8192));
        fs::write(&path, "ab\n".repeat(MAX_TEXT / 3 + 1))?;
        assert!(matches!(load(&path)?,Preview::Markdown {text,stamp:None} if text.len()<=EXCERPT));
        assert!(save(&path, "abc", "").is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn retargeted_symlink_with_identical_bytes_is_a_conflict() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let link = dir.path().join("file.md");
        for name in ["a", "b"] {
            fs::write(dir.path().join(name), "original")?;
        }
        std::os::unix::fs::symlink("a", &link)?;
        let Preview::Markdown {
            stamp: Some(stamp), ..
        } = load(&link)?
        else {
            panic!()
        };
        fs::remove_file(&link)?;
        std::os::unix::fs::symlink("b", &link)?;
        assert!(save(&link, "edited", &stamp).is_err());
        assert_eq!(fs::read_to_string(&link)?, "original");
        Ok(())
    }

    #[test]
    fn file_cards_only_read_an_excerpt_and_bound_image_dimensions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("file.md");
        fs::write(&path, "文".repeat(4096))?;
        assert!(
            matches!(card(&path)?,Preview::Text {text,truncated:true} if text == "文".repeat(1365))
        );
        let image = dir.path().join("test.png");
        image::RgbImage::new(2048, 256).save(&image)?;
        let Preview::Image { png } = card(&image)? else {
            panic!()
        };
        let thumb = image::load_from_memory(&STANDARD.decode(png)?)?;
        assert_eq!((thumb.width(), thumb.height()), (520, 65));
        Ok(())
    }

    #[test]
    fn media_ranges_are_bounded_and_seekable() {
        assert_eq!(range("bytes=0-1", 9), Some((0, 1)));
        assert_eq!(range("bytes=-2", 9), Some((7, 8)));
        assert_eq!(range("bytes=6-", CHUNK * 3), Some((6, 5 + CHUNK)));
        assert_eq!(range("bytes=0-", 0), None);
        assert_eq!(range("bytes=6-3", 10), None);
        assert_eq!(range("bytes=10-", 10), None);
        assert_eq!(range("Bytes=0-1", 10), Some((0, 1)));
        assert_eq!(range("bytes=-0", 10), None);
        assert_eq!(range("bytes=+1-2", 10), None);
        assert_eq!(range("bytes=0-1,5-6", 10), None);
        assert_eq!(range("bytes=8-9223372036854775807", 10), Some((8, 9)));
    }

    #[test]
    fn media_protocol_supports_metadata_probes_seeks_and_id_only_access() -> Result<()> {
        use crate::model::Draft;
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(&dir.path().join("fixture.db"))?;
        let path = dir.path().join("带 空格 #.MP4");
        let size = CHUNK as usize + 4;
        let mut movie = vec![0; size];
        movie[..2].copy_from_slice(b"ab");
        movie[size - 4..].copy_from_slice(b"tail");
        fs::write(&path, &movie)?;
        let file = store.capture(&Draft::file(&path)?, None)?;
        let text = store.capture(&Draft::plain(path.display().to_string())?, None)?;
        let store = std::sync::Mutex::new(store);
        let request = |url: &str, method: &str, range: Option<&str>| {
            let mut builder = Request::builder().method(method).uri(url);
            if let Some(range) = range {
                builder = builder.header(header::RANGE, range);
            }
            media(&store, &builder.body(Vec::new()).unwrap())
        };
        for base in ["gggmedia://localhost", "http://gggmedia.localhost"] {
            let url = format!("{base}/{file}");
            let head = request(&url, "HEAD", None)?;
            assert!(head.body().is_empty());
            assert_eq!(head.headers()[header::CONTENT_TYPE], "video/mp4");
            assert_eq!(head.headers()[header::CONTENT_LENGTH], size.to_string());
            assert_eq!(head.headers()[header::ACCEPT_RANGES], "bytes");
            let probe = request(&url, "GET", Some("bytes=0-1"))?;
            assert_eq!(probe.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(probe.body(), b"ab");
            assert_eq!(
                probe.headers()[header::CONTENT_RANGE],
                format!("bytes 0-1/{size}")
            );
            let first = request(&url, "GET", Some("bytes=0-"))?;
            assert_eq!(first.body().len(), CHUNK as usize);
            let last = request(&url, "GET", Some(&format!("bytes={CHUNK}-")))?;
            assert_eq!(last.body(), b"tail");
            let suffix = request(&url, "GET", Some("bytes=-4"))?;
            assert_eq!(suffix.body(), b"tail");
            let bad = request(&url, "GET", Some(&format!("bytes={size}-")))?;
            assert_eq!(bad.status(), StatusCode::RANGE_NOT_SATISFIABLE);
            assert_eq!(
                bad.headers()[header::CONTENT_RANGE],
                format!("bytes */{size}")
            );
            assert!(request(&url, "POST", None).is_err());
            assert!(request(&format!("{base}/{text}"), "GET", None).is_err());
            assert!(request(&format!("{base}/tmp/movie.mp4"), "GET", None).is_err());
        }
        Ok(())
    }

    fn red_image(preview: Preview) -> Result<(u32, u32)> {
        let Preview::Image { png } = preview else {
            anyhow::bail!("expected an image preview")
        };
        let image = image::load_from_memory(&STANDARD.decode(png)?)?.to_rgb8();
        let (w, h) = image.dimensions();
        let [r, g, b] = image.get_pixel(w / 2, h / 2).0;
        ensure!(
            r > 200 && g < 50 && b < 50,
            "unexpected image color {r}/{g}/{b}"
        );
        Ok((w, h))
    }

    #[test]
    fn portable_icon_previews_accept_rgb_and_preserve_rgba() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("icon.ico");
        image::RgbImage::from_pixel(256, 64, image::Rgb([255, 0, 0])).save(&path)?;
        let rgb = fs::read(&path)?;
        let preview = raster_preview(&rgb, 128).context("RGB icon")?;
        let decoded = image::load_from_memory(&preview)?.to_rgba8();
        assert_eq!(decoded.dimensions(), (128, 32));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);

        let icon = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 80]));
        icon.save(&path)?;
        let rgba = fs::read(&path)?;
        assert!(opaque_icon_png(&rgba).is_none());
        let preview = raster_preview(&rgba, 520).context("RGBA icon")?;
        assert_eq!(image::load_from_memory(&preview)?.to_rgba8(), icon);
        Ok(())
    }

    #[test]
    fn icon_fallback_rejects_bad_directories_and_mismatched_pngs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("bad.ico");
        image::RgbImage::from_pixel(64, 64, image::Rgb([255, 0, 0])).save(&path)?;
        let bytes = fs::read(&path)?;
        assert!(opaque_icon_png(&bytes).is_some());
        for end in [0, 4, 5, 21, 22, bytes.len() - 1] {
            assert!(opaque_icon_png(&bytes[..end]).is_none());
        }
        for (start, value) in [
            (2, 2),  // cursor
            (4, 0),  // empty directory
            (6, 65), // mismatched width
            (7, 0),  // mismatched height
            (14, 1), // declared byte count
            (18, 6), // offset inside directory
            (22, 0), // broken PNG signature
        ] {
            let mut invalid = bytes.clone();
            invalid[start] = value;
            assert!(opaque_icon_png(&invalid).is_none(), "byte {start}");
        }
        for start in [14, 18] {
            let mut invalid = bytes.clone();
            invalid[start..start + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(opaque_icon_png(&invalid).is_none());
        }
        Ok(())
    }

    #[test]
    fn preview_copied_raster_formats_and_extensionless_images() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let red = image::RgbImage::from_pixel(64, 64, image::Rgb([255, 0, 0]));
        for ext in ["png", "JPG", "gif", "webp", "ico", "tiff", "bmp"] {
            let path = dir.path().join(format!("例 图.{ext}"));
            red.save(&path)?;
            let dimensions = red_image(load(&path)?).context(ext)?;
            assert_eq!(dimensions, (64, 64), "{ext}");
        }
        let plain = dir.path().join("untitled");
        red.save_with_format(&plain, image::ImageFormat::Png)?;
        assert_eq!(red_image(card(&plain)?)?, (64, 64));
        fs::write(&plain, "P1 text")?;
        assert!(matches!(card(&plain)?, Preview::Text {text, ..} if text == "P1 text"));
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_previews_are_not_limited_by_clipboard_encoding_size() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sparse.png");
        image::RgbImage::from_pixel(840, 420, image::Rgb([255, 0, 0])).save(&path)?;
        fs::OpenOptions::new()
            .write(true)
            .open(&path)?
            .set_len(MAX_IMAGE as u64 + 1)?;
        assert_eq!(red_image(card(&path)?)?, (520, 260));
        assert_eq!(red_image(load(&path)?)?, (840, 420));
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn renders_flattened_photoshop_and_large_photoshop_documents() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for (ext, version, padding) in [("psd", 1, 14), ("psb", 2, 18)] {
            let path = dir.path().join(format!("design.{ext}"));
            let mut bytes = b"8BPS".to_vec();
            bytes.extend([0, version, 0, 0, 0, 0, 0, 0, 0, 3]);
            bytes.extend([0, 0, 0, 60, 0, 0, 0, 120, 0, 8, 0, 3]);
            bytes.extend(vec![0; padding]);
            bytes.extend(vec![255; 120 * 60]);
            bytes.extend(vec![0; 120 * 60 * 2]);
            fs::write(&path, bytes)?;
            assert_eq!(red_image(load(&path)?).context(ext)?, (120, 60));
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn first_artboard_of_pdf_and_pdf_compatible_illustrator_files() -> Result<()> {
        // Two pages with distinct colors catch off-by-one page selection.
        let stream = |color: &str| {
            let text = format!("{color} rg 0 0 1040 520 re f\n");
            format!("<< /Length {} >>\nstream\n{text}endstream", text.len())
        };
        let mut pdf = String::from("%PDF-1.4\n");
        let mut xref = String::from("xref\n0 7\n0000000000 65535 f \n");
        for (index, object) in [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 1040 520] /Resources <<>> >>",
            "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>",
            "<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>",
            &stream("1 0 0"),
            &stream("0 0 1"),
        ].iter().enumerate() {
            xref.push_str(&format!("{:010} 00000 n \n", pdf.len()));
            pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
        }
        pdf.push_str(&format!(
            "{xref}trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            pdf.len()
        ));
        let dir = tempfile::tempdir()?;
        for ext in ["pdf", "ai"] {
            let path = dir.path().join(format!("document.{ext}"));
            fs::write(&path, &pdf)?;
            assert_eq!(red_image(card(&path)?).context(ext)?, (520, 260));
        }
        Ok(())
    }

    #[test]
    fn vector_preview_is_rasterized_before_reaching_the_webview() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("design.svg");
        fs::write(
            &path,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1040" height="520"><rect width="1040" height="520" fill="red"/></svg>"#,
        )?;
        let (w, h) = red_image(card(&path)?)?;
        assert!(w <= 520 && h <= 520);
        Ok(())
    }
}
