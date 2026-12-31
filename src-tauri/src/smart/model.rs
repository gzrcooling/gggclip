use super::{
    api::{self, Operation},
    model_index_text, preferred_language, prefix,
    runtime::Session,
    worker,
};
use crate::{
    commands::AppState,
    model::{ModelSettings, fold},
};
use anyhow::{Result, ensure};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;

fn clean(text: &str, max: usize) -> String {
    prefix(text, max)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn terms(values: Vec<String>, skip: &str, limit: usize) -> Vec<String> {
    let mut seen = HashSet::from([fold(skip)]);
    values
        .into_iter()
        .map(|word| clean(&word, 96))
        .filter(|word| !word.is_empty() && seen.insert(fold(word)))
        .take(limit)
        .collect()
}

#[derive(Deserialize)]
pub(super) struct Analysis {
    pub category: String,
    pub summary: String,
    pub keywords: Vec<String>,
}

impl Analysis {
    pub fn clean(self) -> Result<Self> {
        let category = clean(&self.category, 96);
        let summary = clean(&self.summary, 640);
        ensure!(
            !category.is_empty() && !summary.is_empty(),
            "模型返回的索引缺少分类或摘要"
        );
        Ok(Self {
            category,
            summary,
            keywords: terms(self.keywords, "", 12),
        })
    }
}

pub async fn test(client: &Client, config: &ModelSettings, key: &str) -> Result<()> {
    let image = config
        .send_images
        .then(|| {
            let image = image::RgbImage::from_fn(96, 64, |x, y| {
                if x > 12 && x < 82 && (14..52).contains(&y) && y % 10 < 3 {
                    image::Rgb([45, 100, 170])
                } else {
                    image::Rgb([245, 245, 245])
                }
            });
            worker::jpeg(&image::DynamicImage::ImageRgb8(image))
        })
        .transpose()?;
    let input = api::user(
        json!({
            "kind":if image.is_some() {"image"} else {"text"},
            "content":"Synthetic GGGclip connection test. Meeting notes: Review the quarterly budget on Friday.",
            "language":"en"
        }),
        image,
    );
    let result: Analysis = api::request(client, config, key, Operation::Fixture, input).await?;
    result.clean()?;
    Ok(())
}

pub async fn translate(
    state: &AppState,
    model: &ModelSettings,
    input: &str,
    language: &str,
) -> Result<String> {
    #[derive(Deserialize)]
    struct Translation {
        translation: String,
    }
    ensure!(
        !input.trim().is_empty() && input.len() <= 12_000,
        "待翻译文本不能为空，最多 12000 个 UTF-8 字节"
    );
    ensure!(
        matches!(
            language,
            "简体中文"
                | "繁體中文"
                | "English"
                | "日本語"
                | "한국어"
                | "Français"
                | "Deutsch"
                | "Español"
                | "العربية"
                | "Čeština"
                | "Dansk"
                | "Ελληνικά"
                | "Suomi"
                | "עברית"
                | "हिन्दी"
                | "Magyar"
                | "Bahasa Indonesia"
                | "Italiano"
                | "Bahasa Melayu"
                | "Norsk bokmål"
                | "Nederlands"
                | "Polski"
                | "Português (Brasil)"
                | "Português (Portugal)"
                | "Română"
                | "Русский"
                | "Slovenčina"
                | "Svenska"
                | "ไทย"
                | "Türkçe"
                | "Українська"
                | "Tiếng Việt"
        ),
        "无效的目标语言"
    );
    let session = Session::new(state, Operation::Translate)?;
    ensure!(&session.config == model, "模型配置已变化，请重新打开翻译");
    let user = api::user(json!({"text":input,"target_language":language}), None);
    let result: Translation = session.send(state, Operation::Translate, user).await?;
    ensure!(!result.translation.trim().is_empty(), "模型返回空译文");
    Ok(result.translation)
}

pub async fn related(state: &AppState, query: &str) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Expansion {
        terms: Vec<String>,
    }
    let query = query.trim();
    if query.chars().count() < 2 || model_index_text(query).is_none() {
        state.intelligence.cancel_search();
        return Ok(vec![]);
    }
    let query = prefix(query, 1024);
    let session = Session::new(state, Operation::Expand)?;
    if let Some(terms) = state.intelligence.cached(query) {
        session.check()?;
        return Ok(terms);
    }
    let user = api::user(json!({"query":query,"language":preferred_language()}), None);
    let result = session
        .send::<Expansion>(state, Operation::Expand, user)
        .await
        .map(|response| {
            terms(response.terms, query, 8)
                .into_iter()
                .map(|value| fold(&value))
                .collect()
        });
    state.intelligence.remember(&session, query, &result);
    session.check()?;
    result
}

pub async fn category_icon(
    state: &AppState,
    name: &str,
    symbols: &[String],
) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Recommendation {
        symbol: String,
    }
    if name.trim().is_empty() || symbols.is_empty() || model_index_text(name).is_none() {
        return Ok(None);
    }
    ensure!(
        symbols.len() <= 256
            && symbols.iter().all(|s| s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))),
        "无效的图标候选列表"
    );
    let session = Session::new(state, Operation::Category)?;
    let user = api::user(
        json!({"category_name":clean(name,512),"allowed_symbols":symbols}),
        None,
    );
    let response: Recommendation = session.send(state, Operation::Category, user).await?;
    Ok(symbols
        .contains(&response.symbol)
        .then_some(response.symbol))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deduplicates_and_bounds_terms() {
        let values = vec![
            "Search".into(),
            "hello".into(),
            "HELLO".into(),
            "  ".into(),
            "世界".into(),
            "extra".into(),
        ];
        assert_eq!(terms(values, "search", 2), ["hello", "世界"]);
        assert!(
            Analysis {
                category: " ".into(),
                summary: "ok".into(),
                keywords: vec![]
            }
            .clean()
            .is_err()
        );
    }

    #[tokio::test]
    async fn test_connection_sends_only_a_generated_fixture_and_checks_the_response() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let model = ModelSettings {
            url: format!("http://{}/v1", listener.local_addr().unwrap()),
            model: "fixture-only".into(),
            send_images: true,
            ..Default::default()
        };
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut body = vec![];
            let mut chunk = [0u8; 4096];
            loop {
                let read = stream.read(&mut chunk).await.unwrap();
                assert!(read > 0 && body.len() < 65536);
                body.extend_from_slice(&chunk[..read]);
                let Some(start) = body
                    .windows(4)
                    .position(|window| window == b"\r\n\r\n")
                    .map(|i| i + 4)
                else {
                    continue;
                };
                if let Ok(request) = serde_json::from_slice::<serde_json::Value>(&body[start..]) {
                    let content = &request["messages"][1]["content"];
                    assert!(
                        content[0]["text"]
                            .as_str()
                            .unwrap()
                            .contains("Synthetic GGGclip")
                    );
                    assert!(
                        content[1]["image_url"]["url"]
                            .as_str()
                            .unwrap()
                            .starts_with("data:image/jpeg;base64,")
                    );
                    let result = json!({"choices":[{"message":{"content":"OK"}}]}).to_string();
                    stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{result}",result.len()).as_bytes()).await.unwrap();
                    break;
                }
            }
        });
        let error = super::test(&api::client().unwrap(), &model, "test-only")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("JSON"));
        server.await.unwrap();
        assert!(!model.cloud_consent && !model.enabled);
    }
}
