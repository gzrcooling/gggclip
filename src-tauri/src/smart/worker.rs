use super::{
    Analysis,
    api::{self, Operation, Retryable},
    model_index_text, preferred_language, recognize_preview,
    runtime::Session,
};
use crate::{commands::AppState, model::now};
use anyhow::{Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, codecs::jpeg::JpegEncoder};
use serde::Serialize;
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, Listener};

#[derive(Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub ocr: String,
    pub model: String,
    pub retry_at: Option<i64>,
    pub ocr_done: u64,
    pub ocr_total: u64,
    pub model_done: u64,
    pub model_total: u64,
}

fn publish(app: &AppHandle, state: &AppState, change: impl FnOnce(&mut Status)) {
    let mut status = state.smart_status.lock().unwrap();
    let previous = status.clone();
    change(&mut status);
    if *status != previous {
        let posted = status.clone();
        drop(status);
        let _ = app.emit("smart-status", posted);
    }
}

pub fn start(app: AppHandle, state: Arc<AppState>) {
    for event in ["history-changed", "settings-changed"] {
        let state = Arc::downgrade(&state);
        app.listen(event, move |_| {
            if let Some(state) = state.upgrade() {
                state.intelligence.model_wake.notify_one();
                state.intelligence.image_wake.notify_one();
                state.intelligence.progress_wake.notify_one();
            }
        });
    }
    tauri::async_runtime::spawn(progress_worker(app.clone(), state.clone()));
    tauri::async_runtime::spawn(image_worker(app.clone(), state.clone()));
    tauri::async_runtime::spawn(model_worker(app, state));
}

// A progress count scans the history. Coalesce captures, OCR and model
// completions instead of doing multiple full scans for every indexed item.
async fn progress_worker(app: AppHandle, state: Arc<AppState>) {
    loop {
        let worker = state.clone();
        let progress =
            tokio::task::spawn_blocking(move || worker.store.lock().unwrap().index_progress())
                .await;
        if let Ok(Ok((images, total_images, clips, total))) = progress {
            publish(&app, &state, |status| {
                status.ocr_done = images;
                status.ocr_total = total_images;
                status.model_done = clips;
                status.model_total = total;
            });
        }
        state.intelligence.progress_wake.notified().await;
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
}

async fn model_worker(app: AppHandle, state: Arc<AppState>) {
    let mut failures = 0_u32;
    loop {
        let generation = state.intelligence.generation();
        let enabled = state.preferences.read().unwrap().settings.model.enabled;
        let result = if enabled {
            tokio::select! {
                biased;
                _ = generation.cancelled() => { failures = 0; continue; },
                result = analyze(&state) => result,
            }
        } else {
            Ok(false)
        };
        if generation.is_cancelled() {
            failures = 0;
            continue;
        }
        match result {
            Ok(done) => {
                failures = 0;
                publish(&app, &state, |status| {
                    status.retry_at = None;
                    status.model = if !enabled {
                        ""
                    } else if done {
                        "智能索引进行中"
                    } else {
                        "暂无待处理片段"
                    }
                    .into();
                });
                if done {
                    let _ = app.emit("history-changed", ());
                    tokio::task::yield_now().await;
                } else {
                    state.intelligence.model_wake.notified().await;
                }
            }
            Err(error) => {
                let delay = error
                    .downcast_ref::<Retryable>()
                    .filter(|failure| !failure.malformed || failures < 2)
                    .map(|failure| {
                        failure
                            .after
                            .max(Duration::from_secs((1 << failures.min(9)).min(300)))
                    });
                failures = failures.saturating_add(1);
                publish(&app, &state, |status| {
                    status.retry_at = delay.map(|time| now() + time.as_millis() as i64);
                    status.model = error.to_string();
                });
                if let Some(delay) = delay {
                    tokio::select! {
                        _ = generation.cancelled() => { failures = 0; },
                        _ = tokio::time::sleep(delay) => {}
                    }
                } else {
                    // Invalid credentials, malformed responses and bad requests
                    // require user intervention. New captures must not retry them.
                    generation.cancelled().await;
                    failures = 0;
                }
            }
        }
    }
}

async fn image_worker(app: AppHandle, state: Arc<AppState>) {
    loop {
        let settings = state.preferences.read().unwrap().settings.clone();
        let result = if settings.ocr {
            let task = state.clone();
            tokio::task::spawn_blocking(move || index_image(&task, &settings.ocr_language))
                .await
                .unwrap_or_else(|_| Err(anyhow!("图片识别工作线程中断")))
        } else {
            Ok(false)
        };
        publish(&app, &state, |status| {
            status.ocr = match &result {
                Ok(true) => "图片索引进行中".into(),
                Ok(false) if !settings.ocr => String::new(),
                Ok(false) => "暂无待处理图片".into(),
                Err(error) => error.to_string(),
            };
        });
        if matches!(result, Ok(true)) {
            let _ = app.emit("history-changed", ());
            tokio::task::yield_now().await;
        } else {
            state.intelligence.image_wake.notified().await;
        }
    }
}

fn recognize_for_search(
    png: &[u8],
    language: &str,
    existing: Option<String>,
) -> Result<(String, String)> {
    let reduced =
        if image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png)
            .into_dimensions()
            .is_ok_and(|(w, h)| w.max(h) > 4096)
        {
            Some(crate::clipboard::thumbnail(png, 4096)?)
        } else {
            None
        };
    let source = reduced.as_deref().unwrap_or(png);
    // Backfill object labels without overwriting an earlier OCR result.
    let text = existing.map_or_else(|| recognize_preview(source, language), Ok);
    #[cfg(target_os = "macos")]
    let objects = super::vision::classify(source).unwrap_or_default();
    #[cfg(not(target_os = "macos"))]
    let objects = String::new();
    match text {
        Ok(text) => Ok((text, objects)),
        Err(_) if !objects.is_empty() => Ok((String::new(), objects)),
        Err(error) => Err(error),
    }
}

fn index_image(state: &AppState, language: &str) -> Result<bool> {
    let (hash, png, existing) = {
        let store = state.store.lock().unwrap();
        let Some((id, hash)) = store.image_job()? else {
            return Ok(false);
        };
        (hash, store.image(id)?, store.detail(id, "")?.ocr)
    };
    let (ocr, objects) = recognize_for_search(&png, language, existing)?;
    let active = state.preferences.read().unwrap();
    if active.settings.ocr && active.settings.ocr_language == language {
        state
            .store
            .lock()
            .unwrap()
            .set_image_index(&hash, &ocr, &objects)?;
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn jpeg(image: &DynamicImage) -> Result<String> {
    let mut bytes = vec![];
    JpegEncoder::new_with_quality(&mut bytes, 80).encode_image(&image.to_rgb8())?;
    ensure!(bytes.len() <= 1024 * 1024, "图片缩略图过大");
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)))
}

fn thumbnail(png: &[u8]) -> Result<String> {
    ensure!(png.len() <= 64 * 1024 * 1024, "图片过大");
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)?;
    jpeg(&image.thumbnail(1280, 1280))
}

fn file_name(path: &str) -> &str {
    // Also handle paths from a backup made on a different platform.
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
}

async fn analyze(state: &AppState) -> Result<bool> {
    let session = Session::new(state, Operation::Index)?;
    let (id, hash, detail) = {
        let store = state.store.lock().unwrap();
        let Some((id, hash)) = store.ai_job(true)? else {
            return Ok(false);
        };
        (id, hash, store.detail(id, "")?)
    };
    let kind = &detail.clip.kind;
    let mut image = None;
    let input = if kind == "image" {
        let labels = state.store.lock().unwrap().image_objects(&hash)?;
        let mut ocr = detail.ocr;
        let mut labels = labels;
        if session.config.send_images || ocr.is_none() {
            let png = state.store.lock().unwrap().image(id).ok();
            let language = state
                .preferences
                .read()
                .unwrap()
                .settings
                .ocr_language
                .clone();
            let send_images = session.config.send_images;
            if let Some(png) = png {
                let need_ocr = ocr.is_none();
                let (encoded, scan) = tokio::task::spawn_blocking(move || {
                    let encoded = send_images.then(|| thumbnail(&png).ok()).flatten();
                    let scan = if encoded.is_none() && need_ocr {
                        recognize_for_search(&png, &language, None).ok()
                    } else {
                        None
                    };
                    (encoded, scan)
                })
                .await?;
                image = encoded;
                if let Some((text, objects)) = scan {
                    ocr = Some(text);
                    labels = objects;
                }
            }
        }
        let text = format!("{}\n{}", ocr.unwrap_or_default(), labels);
        if text.trim().is_empty() {
            detail.clip.preview.clone()
        } else {
            text
        }
    } else if kind == "file" {
        file_name(&detail.text).to_owned()
    } else if detail.text.trim().is_empty() {
        detail.html.unwrap_or_else(|| detail.clip.preview.clone())
    } else {
        detail.text
    };

    // Avoid sending deleted or edited items after a long thumbnail/OCR job.
    if !state.store.lock().unwrap().needs_ai(id, &hash)? {
        return Ok(true);
    }
    let input = model_index_text(&input).filter(|_| detail.clip.share_path.is_none());
    let analysis = if let Some(input) = input {
        let user = api::user(
            json!({"kind":kind,"content":input,"language":preferred_language()}),
            image,
        );
        let result: Analysis = session.send(state, Operation::Index, user).await?;
        result.clean()?
    } else {
        Analysis {
            category: "文件共享".into(),
            summary: "包含文件分享链接".into(),
            keywords: vec!["共享 下载 链接".into()],
        }
    };
    let _active = state.preferences.read().unwrap();
    session.check()?;
    let mut store = state.store.lock().unwrap();
    if store.needs_ai(id, &hash)? {
        store.set_ai(
            &hash,
            &analysis.category,
            &analysis.summary,
            &analysis.keywords.join(" "),
        )?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excludes_directories_for_native_and_restored_files() {
        assert_eq!(file_name("/private/folder/demo.txt"), "demo.txt");
        assert_eq!(file_name(r"C:\private\report.pdf"), "report.pdf");
    }
    #[test]
    fn generated_images_are_bounded_jpeg_payloads() {
        assert!(
            jpeg(&DynamicImage::new_rgb8(24, 24))
                .unwrap()
                .starts_with("data:image/jpeg;base64,/9j/")
        );
        assert!(thumbnail(b"bad data").is_err());
    }
}
