use anyhow::{Result, anyhow};
use objc2::{AnyThread, available, rc::autoreleasepool};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSLocale, NSString};
use objc2_vision::{
    VNClassifyImageRequest, VNImageRequestHandler, VNRecognizeTextRequest,
    VNRecognizeTextRequestRevision3, VNRequest, VNRequestTextRecognitionLevel,
};

fn languages(preferred: &str) -> [&'static str; 3] {
    if preferred.starts_with("zh") {
        if preferred.contains("Hant") {
            ["zh-Hant", "zh-Hans", "en-US"]
        } else {
            ["zh-Hans", "zh-Hant", "en-US"]
        }
    } else {
        ["en-US", "zh-Hans", "zh-Hant"]
    }
}

pub(super) fn recognize(png: &[u8]) -> Result<String> {
    autoreleasepool(|_| {
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        if available!(macos = 13.0) {
            // SAFETY: revision 3 and automatic language detection ship with macOS 13.
            unsafe { request.setRevision(VNRecognizeTextRequestRevision3) };
            request.setAutomaticallyDetectsLanguage(true);
        }
        let preferred = NSLocale::preferredLanguages()
            .firstObject()
            .map(|language| language.to_string())
            .unwrap_or_default();
        request.setRecognitionLanguages(&NSArray::from_retained_slice(
            &languages(&preferred).map(NSString::from_str),
        ));
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &NSData::with_bytes(png),
            &NSDictionary::new(),
        );
        handler
            .performRequests_error(&NSArray::<VNRequest>::from_slice(&[&request]))
            .map_err(|error| anyhow!("系统文字识别失败：{}", error.localizedDescription()))?;
        let results = request
            .results()
            .ok_or_else(|| anyhow!("系统文字识别未返回结果"))?;
        let lines: Vec<_> = results
            .iter()
            .filter_map(|item| item.topCandidates(1).firstObject())
            .map(|candidate| candidate.string().to_string())
            .collect();
        Ok(lines.join("\n"))
    })
}

fn aliases(identifier: &str) -> &'static str {
    match identifier {
        "animal" => "动物 動物",
        "adult_cat" => "猫 貓 小猫 小貓",
        "cat" => "猫 貓 小猫 小貓",
        "dog" => "狗 小狗",
        "bird" => "鸟 鳥",
        "beach" => "海滩 海灘 沙滩 沙灘",
        "ocean" => "海洋 大海",
        "lake" => "湖 湖泊",
        "mountain" => "山 山景",
        "forest" => "森林 树林 樹林",
        "tree" => "树 樹",
        "flower" => "花 鲜花 鮮花",
        "sky" => "天空",
        "sunset_sunrise" => "日出 日落 夕阳 夕陽",
        "snow" => "雪 雪景",
        "food" => "食物 美食",
        "pizza" => "披萨 披薩",
        "coffee" => "咖啡",
        "building" => "建筑 建築",
        "city" => "城市",
        "car" => "汽车 汽車",
        "bicycle" => "自行车 自行車 单车 單車",
        "airplane" => "飞机 飛機",
        "boat" => "船",
        "adult" => "人 人物",
        "screenshot" => "截图 截圖 屏幕截图 螢幕截圖",
        "document" => "文档 文檔 文件",
        "book" => "书 書 书籍 書籍",
        "computer" => "电脑 電腦 计算机 計算機",
        "computer_keyboard" => "键盘 鍵盤",
        "computer_monitor" => "显示器 顯示器",
        _ => "",
    }
}

pub(super) fn classify(png: &[u8]) -> Result<String> {
    autoreleasepool(|_| {
        // SAFETY: VNClassifyImageRequest is available on all supported macOS versions.
        let request = unsafe { VNClassifyImageRequest::new() };
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &NSData::with_bytes(png),
            &NSDictionary::new(),
        );
        handler
            .performRequests_error(&NSArray::<VNRequest>::from_slice(&[&request]))
            .map_err(|_| anyhow!("系统图片分类失败"))?;
        // SAFETY: This request has finished synchronously and its typed results
        // and immutable observations are accessed on this worker only.
        let results = unsafe { request.results() }.ok_or_else(|| anyhow!("系统未返回图片分类"))?;
        let mut labels = results
            .iter()
            .filter_map(|observation| unsafe {
                let score = observation.confidence();
                (score >= 0.25).then(|| (score, observation.identifier().to_string()))
            })
            .collect::<Vec<_>>();
        labels.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(labels
            .into_iter()
            .take(8)
            .map(|(_, identifier)| {
                let label = identifier.replace('_', " ");
                let extra = aliases(&identifier);
                if extra.is_empty() {
                    label
                } else {
                    format!("{label} {extra}")
                }
            })
            .collect::<Vec<_>>()
            .join(" "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prioritizes_the_system_language() {
        assert_eq!(languages("zh-Hant-TW"), ["zh-Hant", "zh-Hans", "en-US"]);
        assert_eq!(languages("zh-Hans-CN"), ["zh-Hans", "zh-Hant", "en-US"]);
        assert_eq!(languages("en-US"), ["en-US", "zh-Hans", "zh-Hant"]);
    }

    #[test]
    #[ignore = "requires local Vision OCR"]
    fn distinguishes_blank_and_invalid_images() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::GrayImage::new(480, 120)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        assert_eq!(recognize(png.get_ref()).unwrap(), "");
        assert!(classify(png.get_ref()).is_ok());
        assert!(recognize(b"invalid image").is_err());
    }

    #[test]
    #[ignore = "requires local Vision OCR and the Swift toolchain to draw a test image"]
    fn reads_generated_preview_without_tesseract() {
        let png = std::process::Command::new("/usr/bin/swift")
            .args(["-e", r#"
                import AppKit
                let image = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 960,
                    pixelsHigh: 300, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                    isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
                NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)!
                NSColor.white.setFill()
                NSBezierPath(rect: NSRect(x: 0, y: 0, width: 960, height: 300)).fill()
                let attributes: [NSAttributedString.Key: Any] = [
                    .font: NSFont.systemFont(ofSize: 62), .foregroundColor: NSColor.black
                ]
                ("HELLO VISION 123" as NSString).draw(at: NSPoint(x: 50, y: 165), withAttributes: attributes)
                ("图片文字识别" as NSString).draw(at: NSPoint(x: 50, y: 45), withAttributes: attributes)
                NSGraphicsContext.current = nil
                FileHandle.standardOutput.write(image.representation(using: .png, properties: [:])!)
            "#])
            .output()
            .unwrap();
        assert!(
            png.status.success(),
            "{}",
            String::from_utf8_lossy(&png.stderr)
        );
        assert!(classify(&png.stdout).is_ok());
        let text = recognize(&png.stdout).unwrap();
        assert!(text.contains("HELLO VISION 123"), "{text}");
        assert!(text.replace(' ', "").contains("图片文字识别"), "{text}");
        assert_eq!(
            crate::smart::recognize_preview(&png.stdout, "eng").unwrap(),
            text
        );
    }
}
