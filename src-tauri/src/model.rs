use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, time::SystemTime};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use unicode_segmentation::UnicodeSegmentation;
use url::Url;

pub const MAX_TEXT: usize = 8 * 1024 * 1024;
pub const MAX_IMAGE: usize = 48 * 1024 * 1024;
pub const PAGE_SIZE: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Link,
    Color,
    Html,
    Image,
    File,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Link => "link",
            Self::Color => "color",
            Self::Html => "html",
            Self::Image => "image",
            Self::File => "file",
        }
    }
}

#[derive(Clone)]
pub struct Draft {
    pub kind: Kind,
    pub text: String,
    pub html: Option<String>,
    pub rtf: Option<String>,
    pub image: Option<Image>,
}

#[derive(Clone)]
pub struct Image {
    /// Original encoded bytes when supplied, PNG for native bitmap sources.
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Image {
    pub fn type_id(data: &[u8]) -> &'static str {
        match image::guess_format(data) {
            Ok(image::ImageFormat::Tiff) => "public.tiff",
            Ok(image::ImageFormat::Jpeg) => "public.jpeg",
            Ok(image::ImageFormat::Gif) => "com.compuserve.gif",
            _ => "public.png",
        }
    }
}

impl Draft {
    pub fn plain(text: String) -> Result<Self> {
        ensure!(!text.trim().is_empty(), "文字为空");
        let prefix = text
            .trim_start()
            .chars()
            .take(8)
            .collect::<String>()
            .to_ascii_lowercase();
        let kind = if prefix.starts_with("http://") || prefix.starts_with("https://") {
            Kind::Link
        } else if color_value(&text).is_some() {
            Kind::Color
        } else {
            Kind::Text
        };
        Ok(Self {
            kind,
            text,
            html: None,
            rtf: None,
            image: None,
        })
    }

    pub fn file(path: &Path) -> Result<Self> {
        ensure!(path.is_absolute(), "文件路径必须是绝对路径");
        let mut draft = Self::plain(
            path.to_str()
                .ok_or_else(|| anyhow::anyhow!("文件路径无法转换为 UTF-8"))?
                .to_owned(),
        )?;
        draft.kind = Kind::File;
        Ok(draft)
    }

    pub fn image(image: Image) -> Self {
        Self {
            kind: Kind::Image,
            text: format!("{} × {}", image.width, image.height),
            html: None,
            rtf: None,
            image: Some(image),
        }
    }

    pub fn hash(&self) -> String {
        if !matches!(self.kind, Kind::File | Kind::Image) && !self.text.trim().is_empty() {
            return format!("{:x}", Sha256::digest(self.text.as_bytes()));
        }
        let mut hasher = Sha256::new();
        hasher.update(self.kind.name());
        hasher.update([0]);
        if let Some(image) = &self.image {
            hasher.update(&image.data);
        } else {
            for field in [
                Some(self.text.as_str()),
                self.html.as_deref(),
                self.rtf.as_deref(),
            ] {
                hasher.update(field.map_or(0, str::len).to_le_bytes());
                hasher.update(field.unwrap_or_default());
            }
        }
        format!("{:x}", hasher.finalize())
    }

    pub fn preview(&self) -> String {
        if self.kind == Kind::File {
            return Path::new(&self.text)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&self.text)
                .to_owned();
        }
        let plain = if self.text.trim().is_empty() {
            if let Some(html) = self.html.as_deref() {
                // Parse inertly. Never attach clipboard markup to the WebView.
                let document = dom_query::Document::from(html);
                document
                    .select("script,style,noscript,template,head")
                    .remove();
                return excerpt(&document.formatted_text());
            }
            self.rtf.as_deref().unwrap_or_default()
        } else {
            &self.text
        };
        excerpt(plain)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: i64,
    pub category: i64,
    pub kind: String,
    pub title: Option<String>,
    pub preview: String,
    pub captured_at: i64,
    pub pinned: bool,
    pub source: Option<String>,
    pub source_id: Option<String>,
    pub file_path: Option<String>,
    pub share_path: Option<String>,
    pub ai_category: Option<String>,
    pub current: bool,
    pub caption: Option<String>,
}

#[derive(Serialize)]
pub struct Page {
    pub clips: Vec<Clip>,
    pub more: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub clip: Clip,
    pub text: String,
    pub html: Option<String>,
    pub rtf: Option<String>,
    pub ocr: Option<String>,
    pub summary: Option<String>,
    pub color: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub category: i64,
    pub query: String,
    #[serde(default)]
    pub ai_category: String,
    pub kind: String,
    #[serde(default)]
    pub source_ids: Vec<String>,
    #[serde(default)]
    pub include_unknown: bool,
    pub from: Option<i64>,
    pub until: Option<i64>,
    pub offset: u32,
    pub limit: Option<u32>,
}

#[derive(Serialize)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub icon: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModelSettings {
    pub enabled: bool,
    pub url: String,
    pub model: String,
    pub cloud_consent: bool,
    pub allow_search: bool,
    pub send_images: bool,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            url: "http://127.0.0.1:11434/v1".into(),
            model: String::new(),
            cloud_consent: false,
            allow_search: false,
            send_images: false,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub capture: bool,
    pub retention_days: u32,
    pub auto_paste: bool,
    pub desktop_double_click: bool,
    pub desktop_restore_clipboard: bool,
    pub always_on_top: bool,
    pub recent_use: bool,
    pub shortcut: String,
    pub mouse_shortcut: String,
    pub placement: String,
    pub card_source: bool,
    pub card_time: bool,
    pub card_kind: bool,
    pub card_pin: bool,
    pub card_current: bool,
    pub card_ai: bool,
    pub card_details: bool,
    pub ocr: bool,
    pub ocr_language: String,
    #[cfg(target_os = "windows")]
    #[serde(default)]
    pub bundled_ocr_defaults: bool,
    pub sharing: bool,
    pub share_minutes: u32,
    pub share_port: u16,
    pub share_qr: bool,
    pub share_copy: bool,
    pub share_external: bool,
    pub model: ModelSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            capture: true,
            retention_days: 30,
            auto_paste: true,
            desktop_double_click: false,
            desktop_restore_clipboard: true,
            always_on_top: false,
            recent_use: false,
            shortcut: if cfg!(target_os = "macos") {
                "Super+Shift+V"
            } else {
                "Ctrl+Shift+V"
            }
            .into(),
            mouse_shortcut: String::new(),
            placement: "cursor".into(),
            card_source: true,
            card_time: true,
            card_kind: true,
            card_pin: true,
            card_current: true,
            card_ai: false,
            card_details: false,
            ocr: cfg!(any(target_os = "macos", target_os = "windows")),
            ocr_language: if cfg!(target_os = "windows") {
                "chi_sim+eng"
            } else {
                "eng"
            }
            .into(),
            #[cfg(target_os = "windows")]
            bundled_ocr_defaults: true,
            sharing: true,
            share_minutes: 15,
            share_port: 0,
            share_qr: true,
            share_copy: true,
            share_external: false,
            model: ModelSettings::default(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.retention_days <= 3650, "保留天数应在 0 至 3650 之间");
        ensure!(
            (1..=1440).contains(&self.share_minutes),
            "共享时长应在 1 至 1440 分钟之间"
        );
        ensure!(
            matches!(self.placement.as_str(), "last" | "top" | "cursor"),
            "无效的窗口位置"
        );
        ensure!(
            !self.ocr_language.is_empty()
                && self.ocr_language.len() <= 80
                && self
                    .ocr_language
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || b"_+-".contains(&ch)),
            "无效的 OCR 语言"
        );
        if self.model.enabled {
            self.model.endpoint()?;
        }
        Ok(())
    }
}

impl ModelSettings {
    // Use exactly the address that will receive the Authorization header.
    // Saving a key is independent of consenting to send clipboard data.
    pub fn service_url(&self) -> Result<Url> {
        let raw = self.url.trim();
        ensure!(
            raw.len() <= 2048
                && !raw.contains(['\\', '?', '#'])
                && !raw.chars().any(|c| c.is_control() || c.is_whitespace()),
            "无效的模型地址"
        );
        let mut url = Url::parse(raw)?;
        if url.host_str() == Some("localhost.") {
            url.set_host(Some("localhost"))?;
        }
        ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "模型地址不能含凭据、查询参数或片段"
        );
        ensure!(
            url.has_host() && url.port() != Some(0) && matches!(url.scheme(), "http" | "https"),
            "请填写有效的 HTTP 或 HTTPS 模型服务地址"
        );
        let path = url
            .path()
            .trim_end_matches('/')
            .trim_end_matches("/chat/completions");
        url.set_path(&format!("{path}/chat/completions"));
        Ok(url)
    }

    pub fn endpoint(&self) -> Result<Url> {
        let url = self.service_url()?;
        ensure!(
            local_model(&url) || self.cloud_consent,
            "请先授权此云端模型处理剪贴板内容"
        );
        ensure!(
            !self.model.trim().is_empty()
                && self.model.len() <= 256
                && !self.model.chars().any(char::is_control),
            "请填写模型名称"
        );
        Ok(url)
    }
}

pub(crate) fn local_model(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain("localhost" | "localhost.")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub fn web_url(text: &str) -> Option<Url> {
    if text.contains(char::is_whitespace) {
        return None;
    }
    let url = Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then_some(url)
}

pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    // SQLite indexes the entire clip, including large unbroken text. Start
    // with room for the input instead of growing a filtered iterator's buffer.
    let mut folded = String::with_capacity(text.len());
    folded.extend(
        text.nfkd()
            .filter(|ch| !is_combining_mark(*ch))
            .flat_map(char::to_lowercase),
    );
    folded
}

pub fn excerpt(text: &str) -> String {
    let mut result = String::new();
    let mut space = false;
    let mut count = 0;
    for ch in text.graphemes(true) {
        if ch.starts_with(char::is_whitespace) {
            space = !result.is_empty();
            continue;
        }
        if space {
            result.push(' ');
            count += 1;
            space = false;
        }
        if count >= 180 {
            break;
        }
        result.push_str(ch);
        count += 1;
        if count == 180 {
            break;
        }
    }
    result
}

fn after_label(body: &str) -> Option<&str> {
    if !body.starts_with([':', '(']) && !body.starts_with(char::is_whitespace) {
        return None;
    }
    let body = body.trim();
    Some(body.strip_prefix(':').unwrap_or(body).trim())
}

pub fn color_value(text: &str) -> Option<String> {
    if text.len() > 512 {
        return None;
    }
    let literal = text.trim().nfkc().collect::<String>().to_ascii_lowercase();
    let labeled = literal.strip_prefix("hex");
    let hex = if let Some(suffix) = labeled {
        after_label(suffix)?
    } else {
        &literal
    };
    let prefixed = hex.strip_prefix('#').or_else(|| hex.strip_prefix("0x"));
    let digits = prefixed.unwrap_or(hex);
    if matches!(digits.len(), 3 | 4 | 6 | 8)
        && digits.bytes().all(|c| c.is_ascii_hexdigit())
        && (prefixed.is_some()
            || labeled.is_some()
            || (digits.len() >= 6 && digits.bytes().any(|c| c.is_ascii_alphabetic())))
    {
        return Some(format!("#{digits}"));
    }
    let label = literal
        .strip_prefix("rgba")
        .or_else(|| literal.strip_prefix("rgb"));
    let body = if let Some(suffix) = label {
        after_label(suffix)?
    } else {
        &literal
    };
    let body = if let Some(rest) = body.strip_prefix('(') {
        rest.strip_suffix(')')?
    } else {
        body
    };
    let (channels, alpha) = if body.contains(',') {
        let mut fields: Vec<_> = body.split(',').collect();
        let alpha = if fields.len() == 4 && label.is_some() {
            fields.pop()
        } else {
            None
        };
        (fields, alpha)
    } else {
        label?;
        let (rgb, opacity) = body
            .split_once('/')
            .map_or((body, None), |(rgb, a)| (rgb, Some(a)));
        (rgb.split_whitespace().collect(), opacity)
    };
    if channels.len() != 3 {
        return None;
    }
    let fraction = |part: &str, scale: f64| {
        let value = part.trim();
        let (value, max) = value
            .strip_suffix('%')
            .map_or((value, scale), |v| (v, 100.0));
        let result = value.parse::<f64>().ok()? / max;
        (0.0..=1.0).contains(&result).then_some(result)
    };
    let mut rgba = String::from("#");
    for field in channels {
        rgba.push_str(&format!(
            "{:02x}",
            (fraction(field, 255.0)? * 255.0).round() as u8
        ));
    }
    if let Some(alpha) = alpha {
        rgba.push_str(&format!(
            "{:02x}",
            (fraction(alpha, 1.0)? * 255.0).round() as u8
        ));
    }
    Some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn html_only_preview_strips_markup_and_plain_text_has_no_markdown_limit() {
        let draft = Draft {
            kind: Kind::Html,
            text: String::new(),
            html: Some(
                "<style>p{color:red}</style><p>甲 &amp; 乙</p><script>alert(1)</script>".into(),
            ),
            rtf: None,
            image: None,
        };
        assert_eq!(draft.preview(), "甲 & 乙");
        let long = Draft::plain("a".repeat(MAX_TEXT + 1)).unwrap();
        assert_eq!(long.preview().len(), 180);
        assert_eq!(long.text.len(), MAX_TEXT + 1);
    }
    #[test]
    fn colors_accept_width_labels_and_percentages_but_not_verification_codes() {
        for (text, expected) in [
            ("ＨＥＸ： ００３３６６", "#003366"),
            ("336699ff", "#336699ff"),
            ("rgb(100% 0 0 / 50%)", "#ff000080"),
            ("0, 0, 255", "#0000ff"),
            ("rgba(100, 20, 30, 0.6)", "#64141e99"),
        ] {
            assert_eq!(color_value(text).as_deref(), Some(expected));
        }
        for invalid in [
            "123456",
            "00ffaa00ff",
            "rgb(300, 0, 0)",
            "rgba(0 0 0 / 102%)",
            "rgb 1 2 3 4",
        ] {
            assert!(color_value(invalid).is_none())
        }
    }
    #[test]
    fn whitespace_is_only_collapsed_for_display() {
        let d = Draft::plain("  hello    你好\n  ".into()).unwrap();
        assert_eq!(d.preview(), "hello 你好");
        assert_eq!(d.text, "  hello    你好\n  ");
        assert_ne!(d.hash(), Draft::plain(d.preview()).unwrap().hash());
        assert_eq!(excerpt(&"🧑‍💻".repeat(181)), "🧑‍💻".repeat(180));
        assert_eq!(
            Draft::plain("https://test.invalid extra".into())
                .unwrap()
                .kind,
            Kind::Link
        );
        assert!(web_url("https://test.invalid extra").is_none());
    }
}
