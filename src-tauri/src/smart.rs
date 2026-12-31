use anyhow::{Context, Result, anyhow, ensure};
use regex::Regex;
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::LazyLock,
    time::Duration,
};

mod api;
mod model;
mod runtime;
mod system;
#[cfg(target_os = "macos")]
mod vision;
mod worker;
pub use api::client;
use model::Analysis;
pub use model::{category_icon, related, test, translate};
pub use runtime::{Runtime, retry};
pub use system::*;
pub use worker::{Status, start};

fn preferred_language() -> String {
    #[cfg(target_os = "macos")]
    {
        objc2::rc::autoreleasepool(|_| {
            objc2_foundation::NSLocale::preferredLanguages()
                .firstObject()
                .map(|s| s.to_string())
                .unwrap_or_else(|| "en".into())
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|s| !s.is_empty()))
            .and_then(|s| s.split('.').next().map(|v| v.replace('_', "-")))
            .filter(|s| s != "C" && s != "POSIX")
            .unwrap_or_else(|| "en".into())
    }
}

fn prefix(input: &str, bytes: usize) -> &str {
    &input[..input.floor_char_boundary(bytes)]
}

/// GGGclip and GGGclipboard stored their bearer links as ordinary text.
/// Check the full input before truncation, even if the sharing record is gone
/// or a reverse proxy has changed the host and port.
fn model_index_text(input: &str) -> Option<String> {
    static SHARE_URL: LazyLock<Regex> = LazyLock::new(|| {
        // Keep these two paths in sync with the routes in share.rs.
        Regex::new(concat!(
            r#"(?i:https?)://[^\s/?#<>"']+/s/[[:xdigit:]]{32}(?:/download)?/?"#,
            r"(?:$|[^a-zA-Z0-9_./%~-]|\.(?:$|\s))",
        ))
        .unwrap()
    });
    if SHARE_URL.is_match(input) {
        return None;
    }
    Some(prefix(input, 12_000).into())
}

pub(crate) fn recognize_preview(png: &[u8], language: &str) -> Result<String> {
    #[cfg(target_os = "macos")]
    {
        vision::recognize(png).or_else(|vision_error| {
            recognize(png, language)
                .map_err(|error| anyhow!("{vision_error}。备用识别失败：{error}"))
        })
    }
    #[cfg(not(target_os = "macos"))]
    recognize(png, language)
}

// The installer and the portable ZIP have the same layout. Use the bundled
// engine only if it can satisfy the entire language list (Tesseract may
// silently continue when one requested model is missing).
#[cfg(any(target_os = "windows", test))]
fn bundled_ocr(
    application: &std::path::Path,
    language: &str,
    png: &[u8],
) -> Result<Option<Command>> {
    use std::io::Seek;
    let Some(parent) = application.parent() else {
        return Ok(None);
    };
    let root = parent.join("ocr");
    let executable = root.join("tesseract.exe");
    let data = root.join("tessdata");
    if !executable.is_file()
        || !language.split('+').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                && data.join(format!("{part}.traineddata")).is_file()
        })
    {
        return Ok(None);
    }

    // Pass binary stdin as a file handle. The worker never has to interpret
    // a non-ASCII path or wait for a pipe to be drained.
    let mut input = tempfile::tempfile()?;
    input.write_all(png)?;
    input.rewind()?;
    let mut command = Command::new(executable);
    command
        .current_dir(root)
        .env_remove("TESSDATA_PREFIX")
        .args([
            "stdin",
            "stdout",
            "--tessdata-dir",
            "tessdata",
            "-l",
            language,
        ])
        .stdin(Stdio::from(input));
    Ok(Some(command))
}

pub(crate) fn recognize(png: &[u8], language: &str) -> Result<String> {
    let configured = std::env::var_os("GGGCLIP_TESSERACT")
        .or_else(|| std::env::var_os("GGGCLIPBOARD_TESSERACT"))
        .map(PathBuf::from);
    #[cfg(target_os = "windows")]
    if configured.is_none()
        && let Some(mut command) = bundled_ocr(&std::env::current_exe()?, language, png)?
    {
        return run_ocr(&mut command);
    }

    let mut image = tempfile::Builder::new().suffix(".png").tempfile()?;
    image.write_all(png)?;
    let executable = configured.unwrap_or_else(|| {
        [
            "/opt/homebrew/bin/tesseract",
            "/usr/local/bin/tesseract",
            r"C:\Program Files\Tesseract-OCR\tesseract.exe",
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("tesseract"))
    });
    run_ocr(
        Command::new(executable)
            .arg(image.path())
            .args(["stdout", "-l", language])
            .stdin(Stdio::null()),
    )
}

fn run_ocr(command: &mut Command) -> Result<String> {
    let output = tempfile::tempfile()?;
    let errors = tempfile::tempfile()?;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .spawn()
        .context("无法启动 Tesseract，请安装 OCR 引擎及语言数据")?;
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(45) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(anyhow!("OCR 处理超时"));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    use std::io::{Read, Seek, SeekFrom};
    let mut file = if status.success() { output } else { errors };
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(128 * 1024).read_to_end(&mut bytes)?;
    let result = String::from_utf8_lossy(&bytes).trim().to_owned();
    ensure!(status.success(), "OCR 失败：{result}");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::model_index_text;

    const ID: &str = "9ac8e780247845eab99b02712bd4c0f3";

    #[test]
    fn bundled_ocr_requires_the_engine_and_all_selected_languages() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let app = dir.path().join("剪贴板 软件").join("GGGclip.exe");
        let root = app.parent().unwrap().join("ocr");
        let data = root.join("tessdata");
        let engine = root.join("tesseract.exe");
        std::fs::create_dir_all(&data)?;
        std::fs::write(data.join("eng.traineddata"), b"fixture")?;
        let select = |lang| super::bundled_ocr(&app, lang, b"image");
        assert!(select("eng")?.is_none());
        std::fs::write(&engine, b"fixture")?;
        assert!(select("eng")?.is_some());
        assert!(select("chi_sim+eng")?.is_none());
        std::fs::write(data.join("chi_sim.traineddata"), b"fixture")?;
        assert!(select("chi_sim+eng+fra")?.is_none());
        assert!(select("eng+")?.is_none());
        let command = select("chi_sim+eng")?.unwrap();
        assert_eq!(command.get_program(), engine);
        assert_eq!(command.get_current_dir(), Some(root.as_path()));
        assert!(command.get_args().eq([
            "stdin",
            "stdout",
            "--tessdata-dir",
            "tessdata",
            "-l",
            "chi_sim+eng"
        ]));
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "TESSDATA_PREFIX" && value.is_none())
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn bundled_ocr_stdin_starts_at_the_first_png_byte() -> anyhow::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let app = dir.path().join("GGGclip.exe");
        let root = dir.path().join("ocr");
        let engine = root.join("tesseract.exe");
        std::fs::create_dir_all(root.join("tessdata"))?;
        std::fs::write(root.join("tessdata/eng.traineddata"), b"fixture")?;
        std::fs::write(&engine, b"#!/bin/sh\nexec /bin/cat\n")?;
        std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o700))?;
        let png = include_bytes!("../icons/status.png");
        let output = super::bundled_ocr(&app, "eng", png)?.unwrap().output()?;
        assert!(output.status.success());
        assert_eq!(output.stdout, png);
        Ok(())
    }

    #[test]
    fn input_is_limited_by_utf8_bytes() {
        let input = format!("{}世界", "a".repeat(11_999));
        assert_eq!(model_index_text(&input).unwrap().len(), 11_999);
    }

    #[test]
    fn shared_downloads_are_local_even_in_old_or_mixed_text() {
        for value in [
            format!("http://192.0.2.1:12345/s/{ID}"),
            format!("https://relay.invalid/s/{ID}/download?raw=1"),
            format!("  HTTPS://relay.invalid/s/{ID}#fragment  "),
            format!("下载地址：https://relay.invalid/s/{ID}。"),
            format!("**https://relay.invalid/s/{ID}/download**"),
            format!("notes\n[download](http://[::1]:8080/s/{ID}/download)"),
            format!("{}https://relay.invalid/s/{ID}", "a".repeat(12_001)),
        ] {
            assert!(model_index_text(&value).is_none());
        }
    }

    #[test]
    fn normal_links_and_unrelated_routes_remain_indexable() {
        for value in [
            "https://example.org/s/guide".into(),
            format!("https://example.org/docs/s/{ID}"),
            format!("https://example.org/s/{ID}a"),
            format!("https://example.org/s/{ID}/details"),
            format!("https://example.org/s/{ID}.txt"),
            format!("https://example.org/item?q=/s/{ID}"),
        ] {
            assert_eq!(model_index_text(&value).as_deref(), Some(value.as_str()));
        }
    }
}
