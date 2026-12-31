//! Temporary paste for desktop pins. Keep all allocations in memory and
//! check the clipboard sequence *after* taking the system's exclusive lock.
use super::{Draft, Kind};
use anyhow::{Context, Result, ensure};
use std::{io::Cursor, ptr::null_mut, time::Duration};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, GetLastError, HANDLE, HGLOBAL, HWND, SetLastError},
        Graphics::Gdi::{CopyEnhMetaFileW, GetEnhMetaFileBits, HENHMETAFILE, HPALETTE},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
                GetClipboardOwner, GetClipboardSequenceNumber, OpenClipboard,
                RegisterClipboardFormatW, SetClipboardData,
            },
            Memory::{GHND, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{
                CF_BITMAP, CF_DIB, CF_DIBV5, CF_ENHMETAFILE, CF_HDROP, CF_METAFILEPICT, CF_PALETTE,
                CF_UNICODETEXT, CLIPBOARD_FORMAT, OleDuplicateData,
            },
        },
    },
    core::{Owned, PCWSTR, w},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, MSG, PM_NOREMOVE, PeekMessageW,
};

const MAX_BYTES: usize = 256 * 1024 * 1024;
const UNSUPPORTED: &str = "无法完整保留当前剪贴板，已取消回贴";

struct Owner(HWND);
struct Open;

impl Owner {
    fn new() -> Result<Self> {
        // EmptyClipboard needs a non-null owner. A message-only window
        // never takes focus and lives on this worker until restoration.
        let handle = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC").0,
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                std::ptr::null(),
            )
        };
        ensure!(!handle.is_null(), "无法创建临时剪贴板窗口");
        Ok(Self(HWND(handle)))
    }

    fn open(&self) -> Result<Open> {
        for _ in 0..40 {
            if unsafe { OpenClipboard(Some(self.0)) }.is_ok() {
                return Ok(Open);
            }
            // An intervening writer can be waiting for our message-only
            // window to process a synchronous WM_DESTROYCLIPBOARD.
            unsafe {
                PeekMessageW(&mut MSG::default(), self.0.0, 0, 0, PM_NOREMOVE);
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        anyhow::bail!("系统剪贴板正忙，请稍后重试")
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0.0);
        }
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

enum Data {
    Bytes(Owned<HGLOBAL>),
    Metafile(Owned<HENHMETAFILE>),
    Palette(Owned<HPALETTE>),
}
type Contents = Vec<(CLIPBOARD_FORMAT, Data)>;

fn registered(name: PCWSTR) -> Result<CLIPBOARD_FORMAT> {
    let id = unsafe { RegisterClipboardFormatW(name) };
    ensure!(id != 0, "无法注册剪贴板格式");
    Ok(CLIPBOARD_FORMAT(id.try_into()?))
}

fn bytes(data: &[u8]) -> Result<Data> {
    // GHND is movable and zero-initialized, including the string terminator.
    unsafe {
        let memory = Owned::new(GlobalAlloc(GHND, data.len() + 2)?);
        let p = GlobalLock(*memory);
        ensure!(!p.is_null(), "无法准备粘贴内容");
        std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast(), data.len());
        let _ = GlobalUnlock(*memory);
        Ok(Data::Bytes(memory))
    }
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn file_list(path: &str) -> Vec<u8> {
    // DROPFILES, followed by a double-NUL-terminated UTF-16 list.
    let mut data = vec![0u8; 20];
    data[0] = 20;
    data[16] = 1; // fWide
    data.extend(wide(path));
    data.extend([0u8; 2]); // bytes() supplies the final terminator.
    data
}

fn temporary(draft: &Draft) -> Result<Contents> {
    let mut result = vec![];
    match draft.kind {
        Kind::File => result.push((CF_HDROP, bytes(&file_list(&draft.text))?)),
        Kind::Image => {
            let png = &draft.image.as_ref().context("图片数据不存在")?.data;
            let image = super::bounded_image(png)?;
            let mut bmp = Cursor::new(Vec::new());
            image.write_to(&mut bmp, image::ImageFormat::Bmp)?;
            result.push((registered(w!("PNG"))?, bytes(png)?));
            // CF_DIB uses the BMP payload without the 14-byte file header.
            result.push((CF_DIB, bytes(&bmp.into_inner()[14..])?));
        }
        _ => {
            result.push((CF_UNICODETEXT, bytes(&wide(&draft.text))?));
            if let Some(html) = &draft.html {
                result.push((
                    registered(w!("HTML Format"))?,
                    bytes(crate::drag_out::html_format(html.clone()).as_bytes())?,
                ));
            }
            if let Some(rtf) = &draft.rtf {
                result.push((registered(w!("Rich Text Format"))?, bytes(rtf.as_bytes())?));
            }
        }
    }
    // Don't leave the transient payload in Windows history or cloud sync.
    result.push((
        registered(w!("ExcludeClipboardContentFromMonitorProcessing"))?,
        bytes(&[1, 0, 0, 0])?,
    ));
    Ok(result)
}

impl Open {
    fn snapshot(&self) -> Result<Contents> {
        let mut formats = Vec::new();
        let mut format = 0;
        loop {
            unsafe {
                SetLastError(ERROR_SUCCESS);
                format = EnumClipboardFormats(format);
                if format == 0 {
                    ensure!(GetLastError() == ERROR_SUCCESS, UNSUPPORTED);
                    break;
                }
            }
            ensure!(formats.len() < 1024, UNSUPPORTED);
            formats.push(CLIPBOARD_FORMAT(format.try_into()?));
        }
        let mut remaining = MAX_BYTES;
        let mut saved = vec![];
        let ole_owner = registered(w!("DataObject"))?;
        for &fmt in &formats {
            // An OLE provider belongs to the old owner. Restoring its live
            // endpoint could point at a different item by the time we paste.
            if fmt == ole_owner {
                continue;
            }
            // Windows synthesizes these native GDI handles from the
            // corresponding DIB or enhanced metafile on demand.
            match fmt {
                CF_BITMAP if formats.contains(&CF_DIB) || formats.contains(&CF_DIBV5) => {
                    continue;
                }
                CF_METAFILEPICT if formats.contains(&CF_ENHMETAFILE) => continue,
                CF_PALETTE => {
                    let source = unsafe { GetClipboardData(fmt.0.into())? };
                    let copy = unsafe { OleDuplicateData(source, fmt, GHND) };
                    ensure!(!copy.is_invalid(), UNSUPPORTED);
                    saved.push((fmt, Data::Palette(unsafe { Owned::new(HPALETTE(copy.0)) })));
                    continue;
                }
                CF_ENHMETAFILE => {
                    let handle = unsafe { GetClipboardData(fmt.0.into())? };
                    let file = HENHMETAFILE(handle.0);
                    let size = unsafe { GetEnhMetaFileBits(file, None) } as usize;
                    ensure!(size > 0 && size <= remaining, UNSUPPORTED);
                    remaining -= size;
                    let copy = unsafe { CopyEnhMetaFileW(file, PCWSTR::null()) };
                    ensure!(!copy.is_invalid(), UNSUPPORTED);
                    saved.push((fmt, Data::Metafile(unsafe { Owned::new(copy) })));
                    continue;
                }
                _ => {}
            }
            // Owner display, private handles and unknown formats are not
            // necessarily HGLOBALs. Abort before emptying the clipboard.
            ensure!(
                matches!(fmt.0, 1 | 4..=8 | 10..=13 | 15..=17 | 129 | 768..=1023 | 0xc000..=0xffff),
                UNSUPPORTED
            );
            unsafe {
                let source = GetClipboardData(fmt.0.into()).context(UNSUPPORTED)?;
                let size = GlobalSize(HGLOBAL(source.0));
                ensure!(size > 0 && size <= remaining, UNSUPPORTED);
                remaining -= size;
                let copy = OleDuplicateData(source, fmt, GHND);
                ensure!(!copy.is_invalid(), UNSUPPORTED);
                saved.push((fmt, Data::Bytes(Owned::new(HGLOBAL(copy.0)))));
            }
        }
        ensure!(formats.is_empty() || !saved.is_empty(), UNSUPPORTED);
        Ok(saved)
    }

    fn publish(&self, contents: Contents) -> Result<()> {
        let mut result = Ok(());
        for (fmt, data) in contents {
            let handle = match &data {
                Data::Bytes(memory) => HANDLE(memory.0),
                Data::Metafile(file) => HANDLE(file.0),
                Data::Palette(palette) => HANDLE(palette.0),
            };
            // SetClipboardData takes ownership on success only.
            match unsafe { SetClipboardData(fmt.0.into(), Some(handle)) } {
                Ok(_) => std::mem::forget(data),
                // Still try all other formats when one representation fails.
                Err(error) => result = Err(error.into()),
            }
        }
        result
    }
}

pub(super) struct Snapshot {
    owner: Owner,
    version: u64,
    saved: Contents,
}

fn sequence() -> Result<u64> {
    let n = unsafe { GetClipboardSequenceNumber() };
    ensure!(n != 0, "无法确认系统剪贴板状态");
    Ok(n.into())
}

impl Snapshot {
    pub(super) fn capture() -> Result<Self> {
        let owner = Owner::new()?;
        let lock = owner.open()?;
        let saved = lock.snapshot()?;
        // Materializing delayed formats may itself advance this number.
        let version = sequence()?;
        drop(lock);
        Ok(Self {
            owner,
            version,
            saved,
        })
    }

    pub(super) fn version(&self) -> u64 {
        self.version
    }

    pub(super) fn owns(&self, expected: u64) -> bool {
        sequence().ok() == Some(expected)
            && unsafe { GetClipboardOwner() }.ok() == Some(self.owner.0)
    }

    pub(super) fn write(&mut self, draft: &Draft, previous: Option<u64>) -> Result<Option<u64>> {
        let data = temporary(draft)?;
        let lock = self.owner.open()?;
        // Check again inside the lock, after decoding potentially large images.
        let unchanged = match previous {
            Some(version) => self.owns(version),
            None => sequence()? == self.version(),
        };
        if !unchanged {
            return Ok(None);
        }
        unsafe { EmptyClipboard()? };
        if let Err(error) = lock.publish(data) {
            unsafe { EmptyClipboard()? };
            lock.publish(std::mem::take(&mut self.saved))?;
            return Err(error);
        }
        drop(lock);
        // Windows can add synthesized formats when closing the clipboard.
        // Only accept a new sequence if the temporary window still owns it.
        let version = sequence()?;
        if unsafe { GetClipboardOwner() }.ok() != Some(self.owner.0) {
            return Ok(None);
        }
        Ok(Some(version))
    }

    pub(super) fn restore(self, expected: u64) -> Result<Option<u64>> {
        let lock = self.owner.open()?;
        if !self.owns(expected) {
            return Ok(None);
        }
        unsafe { EmptyClipboard()? };
        lock.publish(self.saved)?;
        drop(lock);
        let version = sequence()?;
        if unsafe { GetClipboardOwner() }.ok() != Some(self.owner.0) {
            return Ok(None);
        }
        Ok(Some(version))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Inspect only allocations owned by this test. No system clipboard access.
    fn read(data: &Data) -> Vec<u8> {
        let Data::Bytes(memory) = data else {
            panic!("expected HGLOBAL")
        };
        unsafe {
            let p = GlobalLock(**memory);
            assert!(!p.is_null());
            let copy = std::slice::from_raw_parts(p.cast::<u8>(), GlobalSize(**memory)).to_vec();
            let _ = GlobalUnlock(**memory);
            copy
        }
    }

    #[test]
    fn temporary_text_preserves_rich_formats_and_excludes_history() -> Result<()> {
        let mut draft = Draft::plain("中文 🦀".to_owned())?;
        draft.html = Some("<b>中文 🦀</b>".to_owned());
        draft.rtf = Some(r"{\rtf1 test}".to_owned());
        let data = temporary(&draft)?;
        assert_eq!(data.len(), 4);
        assert_eq!(data[0].0, CF_UNICODETEXT);
        assert!(read(&data[0].1).starts_with(&wide("中文 🦀\0")));
        assert_eq!(data[1].0, registered(w!("HTML Format"))?);
        assert!(read(&data[1].1).starts_with(b"Version:"));
        assert_eq!(data[2].0, registered(w!("Rich Text Format"))?);
        assert!(read(&data[2].1).starts_with(b"{\\rtf1 test}\0"));
        assert_eq!(
            data[3].0,
            registered(w!("ExcludeClipboardContentFromMonitorProcessing"))?
        );
        Ok(())
    }

    #[test]
    fn temporary_file_uses_wide_dropfiles_and_two_terminators() -> Result<()> {
        let path = r"C:\文档\demo.txt";
        let data = read(&bytes(&file_list(path))?);
        assert_eq!(data[0], 20);
        assert_eq!(data[16], 1);
        assert!(data[20..].starts_with(&wide(&format!("{path}\0\0"))));
        Ok(())
    }
}
