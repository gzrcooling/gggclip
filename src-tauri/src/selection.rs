// Shared snapshot for a native drag and the explicit multi-card paste action.
// The WebView only supplies ordered IDs. Never trust its file paths or previews.
use crate::{
    clipboard,
    model::{Draft, Kind, MAX_TEXT},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use std::{collections::HashSet, fs, path::Path};

pub const INVALID_SELECTION: &str = "选择无效，请重新选择卡片";
pub const TOO_LARGE: &str = "合并内容不能超过 8 MiB";
pub const NO_TEXT: &str = "部分片段没有可合并的文字";
const MAX_IMAGES: usize = 96 * 1024 * 1024;
const IMAGES_TOO_LARGE: &str = "所选图片总大小不能超过 96 MiB";

pub enum Part {
    Text(String),
    File(String),
    Image(Vec<u8>),
    // Some old backups have only RTF or an HTML fragment without visible
    // text. Preserve the native format for an explicit paste.
    Rich(Draft),
}

pub fn validate(ids: &[i64]) -> Result<()> {
    let mut seen = HashSet::new();
    ensure!(
        ids.len() >= 2 && ids.iter().all(|id| seen.insert(id)),
        INVALID_SELECTION
    );
    Ok(())
}

pub fn read(store: &Store, ids: &[i64]) -> Result<Vec<Part>> {
    validate(ids)?;
    let mut bytes = 0;
    let mut text = 0;
    let mut parts = vec![];
    for &id in ids {
        let detail = store.detail(id, "")?;
        let part = match detail.clip.kind.as_str() {
            "image" => {
                let data = store.image_bytes(id)?;
                account_image(&mut bytes, data.len())?;
                Part::Image(data)
            }
            "file" => {
                text += detail.text.len();
                ensure!(Path::new(&detail.text).is_absolute(), "无效的文件路径");
                Part::File(detail.text)
            }
            "text" | "color" | "link" | "html" => {
                let part = text_part(detail.text, detail.html, detail.rtf)?;
                text += match &part {
                    Part::Text(value) => value.len(),
                    Part::Rich(draft) => {
                        draft.html.as_ref().map_or(0, String::len)
                            + draft.rtf.as_ref().map_or(0, String::len)
                    }
                    _ => unreachable!(),
                };
                part
            }
            _ => anyhow::bail!("不支持此片段的原生拖放"),
        };
        ensure!(text <= MAX_TEXT, TOO_LARGE);
        parts.push(part);
    }
    Ok(parts)
}

pub fn text_part(mut value: String, html: Option<String>, rtf: Option<String>) -> Result<Part> {
    if value.trim().is_empty()
        && let Some(html) = &html
    {
        ensure!(html.len() <= MAX_TEXT, TOO_LARGE);
        let document = dom_query::Document::from(html.as_str());
        document
            .select("script,style,noscript,template,head")
            .remove();
        value = document.formatted_text().to_string();
    }
    Ok(if value.trim().is_empty() {
        let size = html.as_ref().map_or(0, String::len) + rtf.as_ref().map_or(0, String::len);
        ensure!(size > 0, NO_TEXT);
        ensure!(size <= MAX_TEXT, TOO_LARGE);
        Part::Rich(Draft {
            kind: Kind::Html,
            text: String::new(),
            html,
            rtf,
            image: None,
        })
    } else {
        ensure!(!value.contains('\0'), NO_TEXT);
        Part::Text(value)
    })
}

pub fn append_text(merged: &mut String, mut text: String) -> Result<()> {
    ensure!(!text.trim().is_empty() && !text.contains('\0'), NO_TEXT);
    ensure!(merged.len() + text.len() <= MAX_TEXT, TOO_LARGE);
    let newline = if cfg!(target_os = "windows") {
        if text.contains(['\r', '\n']) {
            text = text.replace("\r\n", "\n").replace(['\r', '\n'], "\r\n");
        }
        "\r\n"
    } else {
        "\n"
    };
    let separator = if merged.is_empty() { "" } else { newline };
    ensure!(
        merged.len() + separator.len() + text.len() <= MAX_TEXT,
        TOO_LARGE
    );
    merged.push_str(separator);
    merged.push_str(&text);
    Ok(())
}

pub fn validate_file(path: &Path) -> Result<()> {
    ensure!(path.is_absolute() && path.is_file(), "原文件已移动或删除");
    fs::File::open(path).context("无法读取原文件")?;
    Ok(())
}

pub fn account_image(total: &mut usize, size: usize) -> Result<()> {
    *total += size;
    ensure!(*total <= MAX_IMAGES, IMAGES_TOO_LARGE);
    Ok(())
}

// Group adjacent text so a chat editor receives newlines inside a paste,
// never as Return keystrokes. Image and file boundaries stay in click order.
pub fn paste_plan(parts: Vec<Part>) -> Result<Vec<Draft>> {
    let mut drafts = Vec::new();
    let mut merged = String::new();
    let mut bytes = 0;
    let flush = |merged: &mut String, drafts: &mut Vec<Draft>| -> Result<()> {
        if !merged.is_empty() {
            let mut draft = Draft::plain(std::mem::take(merged))?;
            // Do not advertise just the first URL as an alternative to the group.
            draft.kind = Kind::Text;
            drafts.push(draft);
        }
        Ok(())
    };
    for part in parts {
        if let Part::Text(text) = part {
            append_text(&mut merged, text)?;
            continue;
        }
        flush(&mut merged, &mut drafts)?;
        drafts.push(match part {
            Part::Image(data) => {
                let image = clipboard::paste_image(data)?;
                account_image(&mut bytes, image.data.len())?;
                Draft::image(image)
            }
            Part::File(path) => {
                let path = Path::new(&path);
                validate_file(path)?;
                Draft::file(path)?
            }
            Part::Rich(draft) => draft,
            Part::Text(_) => unreachable!(),
        });
    }
    flush(&mut merged, &mut drafts)?;
    Ok(drafts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Image;
    #[test]
    fn all_card_types_across_categories_paste_in_click_order() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("资料.txt");
        fs::write(&file, "file contents")?;
        let mut store = Store::open(Path::new(":memory:"))?;
        let category = store.category(None, "工作", "#2277ff", "auto")?;
        let png = include_bytes!("../icons/status.png");
        let img = store.capture(
            &Draft::image(Image {
                data: png.to_vec(),
                width: 32,
                height: 32,
            }),
            None,
        )?;
        let img2 = store.save_to(img, category)?.unwrap();
        let file_id = store.capture(&Draft::file(&file)?, None)?;
        let a = store.capture(&Draft::plain("https://example.invalid".into())?, None)?;
        let b = store.capture(&Draft::plain("甲".into())?, None)?;
        let c = store.capture(&Draft::plain("#123456".into())?, None)?;
        let mut rich = Draft::plain("富文本".into())?;
        rich.html = Some("<b>富文本</b>".into());
        rich.kind = Kind::Html;
        let rich = store.capture(&rich, None)?;
        let rich = store.save_to(rich, category)?.unwrap();
        let ids = [a, b, img2, c, rich, file_id, img];
        let drafts = paste_plan(read(&store, &ids)?)?;
        assert_eq!(
            drafts.iter().map(|d| d.kind).collect::<Vec<_>>(),
            [Kind::Text, Kind::Image, Kind::Text, Kind::File, Kind::Image]
        );
        assert_eq!(
            drafts[0].text.lines().collect::<Vec<_>>(),
            ["https://example.invalid", "甲"]
        );
        assert_eq!(
            drafts[2].text.lines().collect::<Vec<_>>(),
            ["#123456", "富文本"]
        );
        assert_eq!(Path::new(&drafts[3].text), file);
        for i in [1, 4] {
            assert_eq!(
                drafts[i].image.as_ref().unwrap().width,
                image::load_from_memory(png)?.width()
            );
        }
        fs::remove_file(file)?;
        assert!(paste_plan(read(&store, &ids)?).is_err());
        Ok(())
    }

    #[test]
    fn paste_plan_keeps_rtf_only_content_and_rejects_invalid_batches() -> Result<()> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let first = store.capture(&Draft::plain("A".into())?, None)?;
        let mut rich = Draft::plain("rich".into())?;
        rich.kind = Kind::Html;
        rich.text.clear();
        rich.rtf = Some(r"{\rtf1\ansi text}".into());
        let last = store.capture(&rich, None)?;
        let drafts = paste_plan(read(&store, &[last, first])?)?;
        assert_eq!(drafts[0].rtf, rich.rtf);
        assert_eq!(drafts[1].text, "A");
        assert!(read(&store, &[first, first]).is_err());
        assert!(read(&store, &[first]).is_err());
        assert!(read(&store, &[first, last + 1]).is_err());
        assert!(account_image(&mut (MAX_IMAGES - 1), 2).is_err());
        Ok(())
    }
}
