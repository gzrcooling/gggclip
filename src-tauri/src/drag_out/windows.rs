// Windows' shell data object carries the original formats and an independent
// drag bitmap. No system clipboard ownership is needed.
use super::{DragText, Payload};
use crate::model::web_url;
use ::windows::{
    Win32::{
        Foundation::{COLORREF, HWND, POINT, SIZE},
        Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject,
                STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
            },
            DataExchange::RegisterClipboardFormatW,
            Memory::{GHND, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::{CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, OleInitialize, OleUninitialize},
        },
        UI::Shell::{
            BHID_DataObject, CFSTR_INETURLA, CFSTR_INETURLW, CLSID_DragDropHelper, DROPFILES,
            IDragSourceHelper, IShellItem, SHCreateDataObject, SHCreateItemFromParsingName,
            SHDRAGIMAGE, SHDoDragDrop,
        },
    },
    core::{Owned, PCWSTR, w},
};
use anyhow::{Result, ensure};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};

pub(super) fn start(
    window: &tauri::WebviewWindow,
    payload: Payload,
    preview: Vec<u8>,
    hotspot: (i32, i32),
    done: impl FnOnce(bool) + 'static,
) -> Result<()> {
    struct Ole;
    impl Drop for Ole {
        fn drop(&mut self) {
            // Balance our own initialization even when OLE was already active.
            unsafe { OleUninitialize() };
        }
    }

    let hwnd = HWND(window.hwnd()?.0);
    // SAFETY: start_drag dispatches to the window's STA thread. The shell
    // retains the data for its synchronous drag loop and supplies IDropSource.
    unsafe { OleInitialize(None)? };
    let _ole = Ole;
    let data = match payload {
        Payload::Text(detail) => text_data(detail)?,
        Payload::File(path) => file_data(&path)?,
        Payload::Files(paths) => {
            let data: IDataObject = unsafe { SHCreateDataObject(None, None, None)? };
            set(&data, CF_HDROP.0, &file_list(&paths)?)?;
            data
        }
    };
    card_image(&data, &preview, hotspot)?;
    if !super::primary_down(window) {
        done(false);
        return Ok(());
    }
    let effect = unsafe { SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY)? };
    done(effect.contains(DROPEFFECT_COPY));
    Ok(())
}

// Shell paths omit the verbatim prefix. Inspect only that prefix and
// leave the rest in UTF-16, including any unpaired surrogate code units.
fn shell_name(mut name: Vec<u16>) -> Vec<u16> {
    let prefix = String::from_utf16_lossy(&name[..name.len().min(8)]);
    if prefix.eq_ignore_ascii_case(r"\\?\UNC\") {
        name.drain(2..8); // Preserve the two leading backslashes.
    } else if prefix.starts_with(r"\\?\") {
        name.drain(..4);
    }
    name.push(0);
    name
}

fn file_data(path: &Path) -> Result<IDataObject> {
    let name = shell_name(path.as_os_str().encode_wide().collect());
    // SAFETY: prepare() verified this absolute path. The terminated name
    // lives through parsing and the returned data object owns its references.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)?;
        Ok(item.BindToHandler(None, &BHID_DataObject)?)
    }
}

// Staged PNGs and original files may have different parent directories.
// CF_HDROP carries their full paths together in the original selection order.
fn file_list(paths: &[PathBuf]) -> Result<Vec<u8>> {
    ensure!(!paths.is_empty(), "没有可拖动的文件");
    let header = size_of::<DROPFILES>();
    let mut bytes = vec![0; header];
    bytes[..4].copy_from_slice(&(header as u32).to_le_bytes());
    bytes[std::mem::offset_of!(DROPFILES, fWide)] = 1;
    for path in paths {
        let name: Vec<u16> = path.as_os_str().encode_wide().collect();
        ensure!(path.is_absolute() && !name.contains(&0), "拖动文件路径无效");
        bytes.extend(shell_name(name).into_iter().flat_map(u16::to_le_bytes));
    }
    // shell_name terminates each name. set() appends the final wide NUL.
    Ok(bytes)
}

fn text_data(detail: DragText) -> Result<IDataObject> {
    let data: IDataObject = unsafe { SHCreateDataObject(None, None, None)? };
    if let Some(html) = detail.html {
        set(
            &data,
            register(w!("HTML Format"))?,
            html_format(html).as_bytes(),
        )?;
    }
    if let Some(rtf) = detail.rtf {
        set(&data, register(w!("Rich Text Format"))?, rtf.as_bytes())?;
    }
    if detail.link
        && let Some(url) = web_url(detail.text.trim())
    {
        set(&data, register(CFSTR_INETURLW)?, &wide(url.as_str()))?;
        if url.as_str().is_ascii() {
            set(&data, register(CFSTR_INETURLA)?, url.as_str().as_bytes())?;
        }
    }
    set(&data, CF_UNICODETEXT.0, &wide(&detail.text))?;
    Ok(data)
}

fn register(name: PCWSTR) -> Result<u16> {
    // All format names are static, NUL-terminated UTF-16 literals.
    let id = unsafe { RegisterClipboardFormatW(name) };
    ensure!(id != 0, "无法注册拖放格式");
    Ok(id.try_into()?)
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn set(data: &IDataObject, id: u16, bytes: &[u8]) -> Result<()> {
    let format = FORMATETC {
        cfFormat: id,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    // SAFETY: GHND gives a movable zeroed allocation, leaving room for
    // either a narrow or a wide terminator. Only SetData success transfers it.
    unsafe {
        let handle = Owned::new(GlobalAlloc(GHND, bytes.len() + 2)?);
        let dest = GlobalLock(*handle);
        ensure!(!dest.is_null(), "无法准备拖放数据");
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest.cast(), bytes.len());
        // The last unlock returns zero even on success.
        let _ = GlobalUnlock(*handle);
        let medium = STGMEDIUM {
            tymed: format.tymed,
            u: STGMEDIUM_0 { hGlobal: *handle },
            ..Default::default()
        };
        data.SetData(&format, &medium, true)?;
        std::mem::forget(handle);
    }
    Ok(())
}

fn card_image(data: &IDataObject, preview: &[u8], (x, y): (i32, i32)) -> Result<()> {
    let image = image::load_from_memory_with_format(preview, image::ImageFormat::Png)?.into_rgba8();
    let (cx, cy) = (image.width() as i32, image.height() as i32);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cx,
            biHeight: -cy, // Top-down, matching the validated PNG rows.
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: A 32-bit DIB has exactly four bytes per pixel without padding.
    // The shell expects straight BGRA and performs its own premultiplication.
    unsafe {
        let helper: IDragSourceHelper =
            CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)?;
        let mut bits = std::ptr::null_mut();
        let bitmap = Owned::new(CreateDIBSection(
            None,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        )?);
        ensure!(!bits.is_null(), "无法准备卡片图像");
        let pixels = bits.cast::<[u8; 4]>();
        for (i, src) in image.pixels().enumerate() {
            let [r, g, b, a] = src.0;
            pixels.add(i).write([b, g, r, a]);
        }
        helper.InitializeFromBitmap(
            &SHDRAGIMAGE {
                sizeDragImage: SIZE { cx, cy },
                ptOffset: POINT { x, y },
                hbmpDragImage: *bitmap,
                crColorKey: COLORREF(u32::MAX),
            },
            data,
        )?;
        std::mem::forget(bitmap);
    }
    Ok(())
}

// CF_HTML offsets count UTF-8 bytes from the start of the header. Preserve
// the surrounding document when a browser supplied its own fragment markers.
pub(crate) fn html_format(mut html: String) -> String {
    const START: &str = "<!--StartFragment-->";
    const END: &str = "<!--EndFragment-->";
    let fragment = html
        .find(START)
        .zip(html.rfind(END))
        .filter(|(a, b)| a + START.len() <= *b);
    let (first, last) = if let Some((a, b)) = fragment {
        (a + START.len(), b)
    } else if html
        .trim_end()
        .as_bytes()
        .last_chunk::<7>()
        .is_some_and(|end| end.eq_ignore_ascii_case(b"</html>"))
    {
        (0, html.len())
    } else {
        let start = "<html><body>".len() + START.len();
        let end = start + html.len();
        html = format!("<html><body>{START}{html}{END}</body></html>");
        (start, end)
    };
    let header = |base: usize| {
        format!(
            "Version:1.0\r\nStartHTML:{base:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
            base + html.len(),
            base + first,
            base + last
        )
    };
    header(header(0).len()) + &html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_file_names_keep_the_original_drive_or_share() {
        for (path, expected) in [
            (r"C:\原件.txt", r"C:\原件.txt"),
            (r"\\?\D:\拖动 图片.png", r"D:\拖动 图片.png"),
            (r"\\?\unc\server\share\片段", r"\\server\share\片段"),
        ] {
            let actual = shell_name(path.encode_utf16().collect());
            assert_eq!(
                String::from_utf16(&actual).unwrap(),
                format!("{expected}\0")
            );
        }
    }

    #[test]
    fn file_drop_keeps_unicode_names_in_order_across_directories() {
        let mut bytes = file_list(&[
            PathBuf::from(r"\\?\D:\缓存\GGGclip Image 🚀.png"),
            PathBuf::from(r"\\?\UNC\server\share\原件.txt"),
            PathBuf::from(r"C:\资料\图片 #2.png"),
        ])
        .unwrap();
        bytes.extend([0, 0]); // Zeroed tail provided by set().
        assert_eq!(
            &bytes[..20],
            &[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]
        );
        assert_eq!(
            &bytes[20..],
            wide(
                "D:\\缓存\\GGGclip Image 🚀.png\0\\\\server\\share\\原件.txt\0C:\\资料\\图片 #2.png\0\0"
            )
        );
    }

    #[test]
    fn file_drop_rejects_invalid_paths_without_partial_results() {
        assert!(file_list(&[]).is_err());
        for invalid in ["relative.txt", "D:\\name\0C:\\extra.txt"] {
            assert!(file_list(&[PathBuf::from(r"C:\valid.png"), PathBuf::from(invalid)]).is_err());
        }
    }

    #[test]
    fn unicode_payload_keeps_surrogate_pairs_and_newlines() {
        let bytes = wide("中🚀\r\n");
        assert_eq!(bytes, [0x2d, 0x4e, 0x3d, 0xd8, 0x80, 0xde, 13, 0, 10, 0]);
    }

    #[test]
    fn html_offsets_include_header_and_utf8_bytes() {
        let fragment = "<b>拖动 🚀</b>";
        let page = format!(
            "<html><body>前<!--StartFragment-->{fragment}<!--EndFragment-->后</body></html>"
        );
        let document = "<html><body>独立文档</body></html>";
        for (text, expected) in [
            (fragment, fragment),
            (&page, fragment),
            (document, document),
        ] {
            let data = html_format(text.into());
            let offsets: Vec<usize> = data
                .lines()
                .skip(1)
                .take(4)
                .map(|line| line.split_once(':').unwrap().1.parse().unwrap())
                .collect();
            assert!(data[offsets[0]..offsets[1]].starts_with("<html>"));
            assert_eq!(offsets[1], data.len());
            assert_eq!(&data[offsets[2]..offsets[3]], expected);
        }
    }
}
