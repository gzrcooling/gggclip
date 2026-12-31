//! Source names may come from imported backups. They are lookup keys only.
//! Icon pixels are obtained from windows we actually observed in foreground.
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::{
    collections::VecDeque,
    io::Cursor,
    sync::Mutex,
    time::{Duration, Instant},
};

const SIZE: usize = 32;
const MAX_SOURCES: usize = 160;
static ICONS: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());

struct Entry {
    name: String,
    icon: Option<Vec<u8>>,
    checked: Instant,
}

pub(super) fn get(name: &str) -> Option<Vec<u8>> {
    ICONS
        .lock()
        .ok()?
        .iter()
        .find(|entry| entry.name == name)?
        .icon
        .clone()
}

pub(super) fn remember(name: &str, load: impl FnOnce() -> Option<RgbaImage>) {
    if name.is_empty() || name.chars().count() > 256 || name.contains(char::is_control) {
        return;
    }
    {
        let Ok(mut icons) = ICONS.lock() else {
            return;
        };
        if let Some(index) = icons.iter().position(|entry| entry.name == name) {
            let fresh = icons[index].icon.is_some()
                || icons[index].checked.elapsed() < Duration::from_secs(30);
            if fresh {
                if index != 0
                    && let Some(entry) = icons.remove(index)
                {
                    icons.push_front(entry);
                }
                return;
            }
            icons.remove(index);
        }
        // Reserve the slot before making a bounded native request. Other
        // threads should neither wait for the window nor request it again.
        if icons.len() >= MAX_SOURCES {
            icons.pop_back();
        }
        icons.push_front(Entry {
            name: name.into(),
            icon: None,
            checked: Instant::now(),
        });
    }
    let Some(image) = load() else {
        return;
    };
    let mut data = Cursor::new(Vec::new());
    let image = DynamicImage::ImageRgba8(image).thumbnail(SIZE as u32, SIZE as u32);
    if image.write_to(&mut data, ImageFormat::Png).is_ok()
        && let Ok(mut icons) = ICONS.lock()
        && let Some(entry) = icons.iter_mut().find(|entry| entry.name == name)
    {
        entry.icon = Some(data.into_inner());
    }
}

// Each EWMH image is a width, height and a tightly packed array of ARGB words.
// A truncated final candidate must not invalidate earlier complete images.
#[cfg(any(target_os = "linux", test))]
pub(super) fn x11_pixels(mut words: &[u32]) -> Option<RgbaImage> {
    let mut best = None;
    let mut distance = usize::MAX;
    while let [width, height, rest @ ..] = words {
        let Some(count) = width.checked_mul(*height).map(|value| value as usize) else {
            break;
        };
        if count == 0 || count > rest.len() {
            break;
        }
        let (pixels, tail) = rest.split_at(count);
        let edge = (*width).max(*height) as usize;
        let score = edge.abs_diff(SIZE) + if edge < SIZE { SIZE } else { 0 };
        if edge <= 512 && score < distance {
            best = Some((*width, *height, pixels));
            distance = score;
        }
        if distance == 0 {
            break;
        }
        words = tail;
    }
    let (width, height, pixels) = best?;
    let rgba = pixels
        .iter()
        .flat_map(|word| {
            let [a, r, g, b] = word.to_be_bytes();
            [r, g, b, a]
        })
        .collect();
    RgbaImage::from_raw(width, height, rgba)
}

// Drawing onto both backgrounds recovers alpha for both legacy mask-based
// icons and modern premultiplied HICONs, without copying the window contents.
#[cfg(any(target_os = "windows", test))]
fn rgba(black: &[u8], white: &[u8]) -> Vec<u8> {
    black
        .as_chunks::<4>()
        .0
        .iter()
        .zip(white.as_chunks::<4>().0.iter())
        .flat_map(|(b, w)| {
            let alpha = 255
                - (0..3)
                    .map(|i| w[i].saturating_sub(b[i]))
                    .max()
                    .unwrap_or_default();
            let channel =
                |value: u8| ((u32::from(value) * 255) / u32::from(alpha.max(1))).min(255) as u8;
            [channel(b[2]), channel(b[1]), channel(b[0]), alpha]
        })
        .collect()
}

#[cfg(target_os = "windows")]
pub(super) fn windows_icon(window: windows_sys::Win32::Foundation::HWND) -> Option<RgbaImage> {
    use std::{mem::size_of, ptr::null_mut};
    use windows_sys::Win32::{
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, SelectObject,
        },
        UI::WindowsAndMessaging::{
            DI_NORMAL, DrawIconEx, GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, HICON, ICON_BIG,
            ICON_SMALL2, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETICON,
        },
    };
    // SAFETY: HWND was read from GetForegroundWindow. WM_GETICON accepts an
    // integer flag and returns a borrowed icon. No pointer crosses processes.
    let icon = unsafe {
        let mut handle = 0;
        for kind in [ICON_BIG, ICON_SMALL2] {
            if SendMessageTimeoutW(
                window,
                WM_GETICON,
                kind as usize,
                0,
                SMTO_ABORTIFHUNG,
                20,
                &mut handle,
            ) != 0
                && handle != 0
            {
                break;
            }
            handle = 0;
        }
        if handle == 0 {
            handle = GetClassLongPtrW(window, GCLP_HICON);
        }
        if handle == 0 {
            handle = GetClassLongPtrW(window, GCLP_HICONSM);
        }
        handle as HICON
    };
    if icon.is_null() {
        return None;
    }
    let side = SIZE as i32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: A 32-bit top-down DIB is exactly SIZE*SIZE*4 bytes. Select the
    // bitmap into our private memory DC, flush before reading and restore the
    // previous object before deletion. Never destroy the borrowed window icon.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            DeleteDC(dc);
            return None;
        }
        let previous = SelectObject(dc, bitmap);
        let mut black = [0_u8; SIZE * SIZE * 4];
        let mut white = [0_u8; SIZE * SIZE * 4];
        let draw = |color: u8, output: &mut [u8]| {
            std::ptr::write_bytes(bits.cast::<u8>(), color, output.len());
            if DrawIconEx(dc, 0, 0, icon, side, side, 0, null_mut(), DI_NORMAL) == 0
                || GdiFlush() == 0
            {
                return false;
            }
            std::ptr::copy_nonoverlapping(bits.cast::<u8>(), output.as_mut_ptr(), output.len());
            true
        };
        let success =
            !bits.is_null() && !previous.is_null() && draw(0, &mut black) && draw(255, &mut white);
        if !previous.is_null() {
            SelectObject(dc, previous);
        }
        DeleteObject(bitmap);
        DeleteDC(dc);
        if !success {
            return None;
        }
        RgbaImage::from_raw(SIZE as u32, SIZE as u32, rgba(&black, &white))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_and_decodes_x11_icon_candidates() {
        assert!(x11_pixels(&[u32::MAX, u32::MAX, 0]).is_none());
        assert!(x11_pixels(&[0, 0]).is_none());
        let mut words = vec![1, 1, 0, 32, 32];
        words.extend([0xaabbccdd; 1024]);
        words.extend([256, 256, 2]);
        let icon = x11_pixels(&words).unwrap();
        assert_eq!(icon.dimensions(), (32, 32));
        assert_eq!(icon.get_pixel(0, 0).0, [0xbb, 0xcc, 0xdd, 0xaa]);
        assert!(x11_pixels(&[8, 8, 1]).is_none());
    }

    #[test]
    fn old_and_alpha_icons_produce_straight_rgba() {
        let black = [0, 0, 0, 0, 0, 0, 128, 0, 255, 0, 0, 0];
        let white = [255, 255, 255, 0, 127, 127, 255, 0, 255, 0, 0, 0];
        assert_eq!(
            rgba(&black, &white),
            [0, 0, 0, 0, 255, 0, 0, 128, 0, 0, 255, 255]
        );
    }

    #[test]
    fn only_observed_apps_have_icons() {
        assert_eq!(get("not-a-file.png"), None);
        remember("synthetic-app", || Some(RgbaImage::new(32, 32)));
        remember("synthetic-app", || {
            panic!("cached icons should not be read twice")
        });
        assert!(get("synthetic-app").unwrap().starts_with(b"\x89PNG"));
    }
}
