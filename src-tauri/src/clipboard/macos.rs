use super::{Draft, Image, Kind};
use anyhow::{Context, Result, ensure};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting};
use objc2_foundation::{NSArray, NSBundle, NSData, NSString};
use std::path::Path;
use url::Url;

type Items = NSArray<ProtocolObject<dyn NSPasteboardWriting>>;

// With RTF, AppKit otherwise promises this representation lazily. Supplying
// it now avoids making our own pasteboard provider marshal a later read
// back onto the main thread while a new desktop paste is starting.
fn utf16(text: &str) -> Vec<u8> {
    std::iter::once(0xfeffu16)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn contents(draft: &Draft) -> Result<Retained<Items>> {
    let item = NSPasteboardItem::new();
    let text = |ty: &str, value: &str| -> Result<()> {
        ensure!(
            item.setString_forType(&NSString::from_str(value), &NSString::from_str(ty)),
            "无法准备粘贴内容"
        );
        Ok(())
    };
    let bytes = |ty: &str, value: &[u8]| -> Result<()> {
        ensure!(
            item.setData_forType(&NSData::with_bytes(value), &NSString::from_str(ty)),
            "无法准备粘贴内容"
        );
        Ok(())
    };
    match draft.kind {
        Kind::File => {
            let url = Url::from_file_path(Path::new(&draft.text))
                .ok()
                .context("无效的文件路径")?;
            text("public.file-url", url.as_str())?;
        }
        Kind::Image => {
            let image = draft.image.as_ref().context("图片数据不存在")?;
            let ty = Image::type_id(&image.data);
            ensure!(
                matches!(ty, "public.png" | "public.tiff"),
                "请先转换为 PNG 或 TIFF"
            );
            bytes(ty, &image.data)?;
        }
        _ => {
            text("public.utf8-plain-text", &draft.text)?;
            if let Some(html) = &draft.html {
                text("public.html", html)?;
            }
            if let Some(rtf) = &draft.rtf {
                bytes("public.rtf", rtf.as_bytes())?;
                bytes("public.utf16-external-plain-text", &utf16(&draft.text))?;
            }
            if draft.kind == Kind::Link && crate::model::web_url(draft.text.trim()).is_some() {
                text("public.url", draft.text.trim())?;
            }
        }
    }
    text("org.nspasteboard.TransientType", "")?;
    let id = NSBundle::mainBundle().bundleIdentifier();
    text(
        "org.nspasteboard.source",
        &id.map(|s| s.to_string())
            .unwrap_or_else(|| "com.ggzrcooling.gggclipboard".into()),
    )?;
    Ok(NSArray::from_retained_slice(&[
        ProtocolObject::from_retained(item),
    ]))
}

fn replace(
    board: &NSPasteboard,
    items: &Items,
    expected: Option<u64>,
    rollback: Option<&Items>,
) -> Result<Option<u64>> {
    if expected.is_some_and(|v| v != board.changeCount() as u64) {
        return Ok(None);
    }
    let cleared = board.clearContents();
    if !items.is_empty() && !board.writeObjects(items) {
        if let Some(saved) = rollback {
            replace(board, saved, Some(cleared as u64), None)?;
        }
        anyhow::bail!("无法写入系统剪贴板");
    }
    // clearContents returns our ownership token. Never adopt the serial
    // of a newer writer, even if it arrives immediately after writeObjects.
    Ok((board.changeCount() == cleared).then_some(cleared as u64))
}

pub(super) fn write(draft: &Draft, expected: Option<u64>) -> Result<Option<u64>> {
    replace(
        &NSPasteboard::generalPasteboard(),
        &*contents(draft)?,
        expected,
        None,
    )
}

pub(super) fn write_files(paths: &[std::path::PathBuf]) -> Result<u64> {
    let items = paths
        .iter()
        .map(|path| {
            let url = objc2_foundation::NSURL::from_file_path(path).context("无效的文件路径")?;
            Ok(ProtocolObject::from_retained(url))
        })
        .collect::<Result<Vec<_>>>()?;
    replace(
        &NSPasteboard::generalPasteboard(),
        &NSArray::from_retained_slice(&items),
        None,
        None,
    )?
    .context("剪贴板在写入时发生变化")
}

pub(super) struct Snapshot {
    board: Retained<NSPasteboard>,
    saved: Retained<Items>,
    version: u64,
}

impl Snapshot {
    pub(super) fn capture() -> Result<Self> {
        Self::from_board(NSPasteboard::generalPasteboard())
    }

    // NSPasteboardItem can be backed by a lazy data provider. Materialize all
    // representations before the owner loses its pasteboard, including every
    // file in a Finder selection. A partial snapshot must not replace it.
    fn from_board(board: Retained<NSPasteboard>) -> Result<Self> {
        let version = u64::try_from(board.changeCount())?;
        let mut saved = vec![];
        let mut remaining = 128 * 1024 * 1024usize;
        if let Some(items) = board.pasteboardItems() {
            for item in items.iter() {
                let copy = NSPasteboardItem::new();
                let types = item.types();
                ensure!(!types.is_empty(), "无法完整保留剪贴板");
                for ty in types.iter() {
                    let bytes = item.dataForType(&ty).context("无法完整保留剪贴板")?;
                    remaining = remaining
                        .checked_sub(bytes.len())
                        .context("剪贴板内容过大")?;
                    ensure!(copy.setData_forType(&bytes, &ty), "无法完整保留剪贴板");
                }
                saved.push(ProtocolObject::from_retained(copy));
            }
        }
        ensure!(
            !saved.is_empty() || board.types().is_none_or(|types| types.is_empty()),
            "无法完整保留剪贴板"
        );
        ensure!(board.changeCount() as u64 == version, "剪贴板已变化");
        Ok(Self {
            board,
            version,
            saved: NSArray::from_retained_slice(&saved),
        })
    }

    pub(super) fn version(&self) -> u64 {
        self.version
    }

    pub(super) fn owns(&self, expected: u64) -> bool {
        self.board.changeCount() as u64 == expected
    }

    pub(super) fn write(&mut self, draft: &Draft, previous: Option<u64>) -> Result<Option<u64>> {
        replace(
            &self.board,
            &*contents(draft)?,
            Some(previous.unwrap_or(self.version)),
            Some(&self.saved),
        )
    }

    pub(super) fn restore(self, expected: u64) -> Result<Option<u64>> {
        replace(&self.board, &self.saved, Some(expected), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::Writer;
    use std::collections::BTreeMap;

    // Never run test writes against the user's general pasteboard.
    struct PrivateBoard(Retained<NSPasteboard>);
    impl Drop for PrivateBoard {
        fn drop(&mut self) {
            // SAFETY: created with pasteboardWithUniqueName, never the system board.
            unsafe {
                let _: () = objc2::msg_send![&*self.0, releaseGlobally];
            }
        }
    }

    fn dump(board: &NSPasteboard) -> Vec<BTreeMap<String, Vec<u8>>> {
        let Some(items) = board.pasteboardItems() else {
            return vec![];
        };
        items
            .iter()
            .map(|item| {
                item.types()
                    .iter()
                    .map(|ty| (ty.to_string(), item.dataForType(&ty).unwrap().to_vec()))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn temporary_pin_preserves_rich_data_files_images_and_empty_clipboard() -> Result<()> {
        let private = PrivateBoard(NSPasteboard::pasteboardWithUniqueName());
        let board = &private.0;
        let mut writer = Writer::default();
        let mut paste = Draft::plain("临时输入".into())?;
        paste.rtf = Some(r"{\rtf1 test}".into());
        let rich = NSPasteboardItem::new();
        for (ty, value) in [
            ("public.utf8-plain-text", "原文"),
            ("public.html", "<b>原文</b>"),
            ("public.rtf", r"{\rtf1 original}"),
            ("test.custom", "opaque"),
        ] {
            assert!(rich.setData_forType(
                &NSData::with_bytes(value.as_bytes()),
                &NSString::from_str(ty)
            ));
        }
        assert!(rich.setData_forType(
            &NSData::with_bytes(&utf16("原文")),
            &NSString::from_str("public.utf16-external-plain-text")
        ));
        let mut original = vec![ProtocolObject::from_retained(rich)];
        for path in ["file:///tmp/A.txt", "file:///tmp/B.txt"] {
            let item = NSPasteboardItem::new();
            assert!(item.setString_forType(
                &NSString::from_str(path),
                &NSString::from_str("public.file-url")
            ));
            original.push(ProtocolObject::from_retained(item));
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 5).write_to(&mut png, image::ImageFormat::Png)?;
        let image = Draft::image(crate::clipboard::paste_image(png.into_inner())?);
        for items in [
            NSArray::from_retained_slice(&original),
            contents(&image)?,
            NSArray::new(),
        ] {
            writer.observed = replace(board, &items, None, None)?;
            let before = dump(board);
            assert_eq!(before.len(), items.len());
            let snapshot = Snapshot::from_board(board.clone())?;
            writer.paste_with_snapshot(snapshot, std::slice::from_ref(&paste), || {
                assert_eq!(
                    dump(board)[0]["public.utf8-plain-text"],
                    "临时输入".as_bytes()
                );
                Ok(())
            })?;
            assert_eq!(dump(board), before);
            assert_eq!(writer.observed, Some(board.changeCount() as u64));
        }
        Ok(())
    }

    #[test]
    fn changed_clipboard_wins_before_and_during_paste_and_failure_rolls_back() -> Result<()> {
        let private = PrivateBoard(NSPasteboard::pasteboardWithUniqueName());
        let board = &private.0;
        let paste = [Draft::plain("temporary".into())?];
        let copy =
            |value: &str| replace(board, &*contents(&Draft::plain(value.into())?)?, None, None);
        let mut writer = Writer::default();
        copy("before")?;
        let stale = Snapshot::from_board(board.clone())?;
        copy("recent")?;
        let recent = dump(board);
        assert!(
            writer
                .paste_with_snapshot(stale, &paste, || panic!("stale paste"))
                .is_err()
        );
        assert_eq!(dump(board), recent);
        let snapshot = Snapshot::from_board(board.clone())?;
        assert!(
            writer
                .paste_with_snapshot(snapshot, &paste, || anyhow::bail!("focus lost"))
                .is_err()
        );
        assert_eq!(dump(board), recent);
        assert!(writer.observed.is_none());
        let snapshot = Snapshot::from_board(board.clone())?;
        writer.paste_with_snapshot(snapshot, &paste, || {
            copy("new copy")?;
            Ok(())
        })?;
        assert_eq!(dump(board)[0]["public.utf8-plain-text"], b"new copy");
        Ok(())
    }

    #[test]
    fn sequence_offers_each_native_type_in_order_then_restores_original() -> Result<()> {
        let private = PrivateBoard(NSPasteboard::pasteboardWithUniqueName());
        let board = &private.0;
        let mut writer = Writer::default();
        let mut original = Draft::plain("原文".into())?;
        original.html = Some("<b>原文</b>".into());
        writer.observed = replace(board, &*contents(&original)?, None, None)?;
        let before = dump(board);
        let png = include_bytes!("../../icons/status.png");
        let file = tempfile::NamedTempFile::new()?;
        let file_url = Url::from_file_path(file.path()).unwrap();
        let drafts = [
            Draft::plain("开头".into())?,
            Draft::image(crate::clipboard::paste_image(png.to_vec())?),
            Draft::file(file.path())?,
            Draft::plain("结尾".into())?,
        ];
        let mut seen = 0;
        writer.paste_with_snapshot(Snapshot::from_board(board.clone())?, &drafts, || {
            let items = dump(board);
            assert_eq!(items.len(), 1);
            let item = &items[0];
            match seen {
                0 => assert_eq!(item["public.utf8-plain-text"], "开头".as_bytes()),
                1 => assert_eq!(item["public.png"], png.as_slice()),
                2 => assert_eq!(item["public.file-url"], file_url.as_str().as_bytes()),
                3 => assert_eq!(item["public.utf8-plain-text"], "结尾".as_bytes()),
                _ => panic!("unexpected extra paste"),
            }
            seen += 1;
            Ok(())
        })?;
        assert_eq!(seen, drafts.len());
        assert_eq!(dump(board), before);
        assert_eq!(writer.observed, Some(board.changeCount() as u64));
        Ok(())
    }

    #[test]
    fn interrupted_sequence_stops_and_restores_unless_another_copy_won() -> Result<()> {
        let private = PrivateBoard(NSPasteboard::pasteboardWithUniqueName());
        let board = &private.0;
        let mut writer = Writer::default();
        let mut drafts = [
            Draft::plain("first".into())?,
            Draft::plain("second".into())?,
            Draft::plain("third".into())?,
        ];
        writer.observed = replace(board, &*contents(&drafts[2])?, None, None)?;
        let before = dump(board);
        let mut seen = 0;
        let snapshot = Snapshot::from_board(board.clone())?;
        let result = writer.paste_with_snapshot(snapshot, &drafts, || {
            seen += 1;
            ensure!(seen != 2, "target changed");
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(seen, 2);
        assert_eq!(dump(board), before);
        assert_eq!(writer.observed, Some(board.changeCount() as u64));

        // Even an identical new copy has a different ownership token.
        let snapshot = Snapshot::from_board(board.clone())?;
        let mut copied = None;
        let result = writer.paste_with_snapshot(snapshot, &drafts, || {
            assert!(copied.is_none(), "continued after a new copy");
            copied = replace(board, &*contents(&drafts[0])?, None, None)?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(copied, Some(board.changeCount() as u64));
        assert_eq!(dump(board)[0]["public.utf8-plain-text"], b"first");
        assert_ne!(writer.observed, copied);

        // Preparing a later draft can fail before writing a new version.
        drafts.swap(0, 2);
        drafts[1].kind = Kind::Image;
        let snapshot = Snapshot::from_board(board.clone())?;
        let mut seen = 0;
        let result = writer.paste_with_snapshot(snapshot, &drafts, || {
            seen += 1;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(seen, 1);
        assert_eq!(dump(board)[0]["public.utf8-plain-text"], b"first");
        Ok(())
    }
}
