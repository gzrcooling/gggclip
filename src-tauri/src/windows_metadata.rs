//! Read only the version resource of an observed local process. Never use
//! clipboard text, imported source IDs, or a window title as a file name.
use std::{
    os::windows::ffi::OsStrExt,
    path::{Component, Path, Prefix},
    ptr,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};

const TRANSLATIONS: &str = r"\VarFileInfo\Translation";

pub(super) fn localized_description(path: &Path) -> Option<String> {
    if !path.is_absolute() || !path.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }
    let Component::Prefix(prefix) = path.components().next()? else {
        return None;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return None;
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    const DRIVE_FIXED: u32 = 3;
    // SAFETY: root is a terminated drive root. Skip mapped network drives too.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return None;
    }
    let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) || name.len() >= 32767 {
        return None;
    }
    name.push(0);
    let file = path.symlink_metadata().ok()?;
    if !file.is_file() || file.len() > 512 * 1024 * 1024 {
        return None;
    }
    // SAFETY: name is terminated and the handle output is optional.
    let size = unsafe { GetFileVersionInfoSizeW(name.as_ptr(), ptr::null_mut()) };
    if !(1..=1024 * 1024).contains(&size) {
        return None;
    }
    let mut data = vec![0u32; (size as usize).div_ceil(4)];
    // SAFETY: The DWORD-aligned buffer has at least size bytes available.
    if unsafe { GetFileVersionInfoW(name.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }

    // Each translation is a LANGID and a code page. Prefer Simplified Chinese
    // (neutral, mainland, Singapore) over the other Chinese resources.
    let mut languages = query(&mut data, TRANSLATIONS)?
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .take(64)
        .filter(|pair| pair[0] & 0x03ff == 4)
        .collect::<Vec<_>>();
    languages.sort_by_key(|[lang, _]| !matches!(*lang, 0x0004 | 0x0804 | 0x1004));
    for [lang, page] in languages {
        for field in ["FileDescription", "ProductName"] {
            let key = format!(r"\StringFileInfo\{lang:04X}{page:04X}\{field}");
            if let Some(label) = query(&mut data, &key).and_then(display_name) {
                return Some(label);
            }
        }
    }
    None
}

fn display_name(units: &[u16]) -> Option<String> {
    let units = units.strip_suffix(&[0]).unwrap_or(units);
    if units.len() > 128 {
        return None;
    }
    let label = String::from_utf16(units).ok()?;
    let label = label.trim();
    if !label
        .chars()
        .any(|c| matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'))
    {
        return None;
    }
    if label.chars().any(|c| {
        c.is_control()
            || matches!(c, '/' | '\\' | ':' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return None;
    }
    Some(label.to_owned())
}

fn query<'a>(data: &'a mut [u32], key: &str) -> Option<&'a [u16]> {
    let path: Vec<_> = key.encode_utf16().chain([0]).collect();
    let mut result = ptr::null_mut();
    let mut len = 0;
    // SAFETY: data came from GetFileVersionInfoW, path is terminated and both
    // outputs are writable. The returned pointer borrows the same buffer.
    if unsafe { VerQueryValueW(data.as_ptr().cast(), path.as_ptr(), &mut result, &mut len) } == 0 {
        return None;
    }
    // Binary translation lengths count bytes, string lengths count UTF-16 units.
    let count = if key == TRANSLATIONS { len / 2 } else { len } as usize;
    let offset = result.addr().checked_sub(data.as_ptr().addr())?;
    if !offset.is_multiple_of(2) || offset.checked_add(count.checked_mul(2)?)? > size_of_val(data) {
        return None;
    }
    // SAFETY: The aligned range lies entirely inside the initialized allocation.
    Some(unsafe { std::slice::from_raw_parts(result.cast::<u16>(), count) })
}
