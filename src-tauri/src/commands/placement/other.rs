use super::*;
use tauri::{PhysicalPosition, PhysicalSize};

fn rect(pos: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> Rect {
    Rect {
        x: pos.x.into(),
        y: pos.y.into(),
        w: size.width.into(),
        h: size.height.into(),
    }
}

pub(super) fn desktop(window: &WebviewWindow) -> Result<(Vec<Screen>, Point)> {
    // Both cursor_position and the enumerated rectangles use physical pixels.
    // monitor_from_point on GTK passes its input to GDK as logical coordinates.
    let cursor = window.cursor_position();
    let screens: Vec<_> = window
        .available_monitors()?
        .into_iter()
        .filter_map(|monitor| {
            let bounds = rect(*monitor.position(), *monitor.size());
            let scale = monitor.scale_factor();
            if bounds.w == 0. || bounds.h == 0. || !scale.is_finite() || scale <= 0. {
                return None;
            }
            let area = monitor.work_area();
            let work = rect(area.position, area.size);
            Some(Screen {
                id: monitor.name().cloned().unwrap_or_default(),
                bounds,
                work: if work.w > 0. && work.h > 0. {
                    work
                } else {
                    bounds
                },
                scale,
            })
        })
        .collect();
    let first = screens.first().context("No display available")?;
    let point = match cursor {
        Ok(p) => Point { x: p.x, y: p.y },
        // A missing pointer device should not prevent restoring a saved frame.
        Err(_) => first.work.origin(),
    };
    Ok((screens, point))
}

pub(super) fn frame(window: &WebviewWindow) -> Result<Rect> {
    #[cfg(target_os = "linux")]
    // Prior to the first GTK configure event Tao 0.38 seeds outer_size with
    // the root origin. Main has no decorations, so its client size is exact.
    let size = if window.label() == "main" || !window.is_visible()? {
        window.inner_size()?
    } else {
        window.outer_size()?
    };
    #[cfg(not(target_os = "linux"))]
    let size = window.outer_size()?;
    Ok(rect(window.outer_position()?, size))
}

fn pixels(size: Size) -> PhysicalSize<u32> {
    PhysicalSize::new(size.w.round() as u32, size.h.round() as u32)
}

#[cfg(not(target_os = "windows"))]
pub(super) fn apply(window: &WebviewWindow, frame: Rect, min: Option<Size>) -> Result<()> {
    // Keep GTK window requests in order with the subsequent show() request.
    if let Some(min) = min {
        window.set_min_size(Some(pixels(min)))?;
        window.set_size(pixels(frame.size()))?;
    }
    window.set_position(PhysicalPosition::new(
        frame.x.round() as i32,
        frame.y.round() as i32,
    ))?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub(super) fn apply(window: &WebviewWindow, target: Rect, min: Option<Size>) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };

    let hwnd = window.hwnd()?.0;
    let place = || -> Result<()> {
        let mut flags = SWP_NOACTIVATE | SWP_NOZORDER;
        if min.is_none() {
            flags |= SWP_NOSIZE;
        }
        // SAFETY: called on the window's UI thread with Tauri's live handle.
        // Set the entire outer rectangle synchronously, before showing it.
        let moved = unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                target.x.round() as i32,
                target.y.round() as i32,
                target.w.round() as i32,
                target.h.round() as i32,
                flags,
            )
        };
        if moved == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    };
    place()?;
    if let Some(min) = min {
        // Tauri takes a client minimum. Even a borderless window can have
        // invisible resize borders whose thickness depends on the new DPI.
        let outer = window.outer_size()?;
        let inner = window.inner_size()?;
        let mut minimum = pixels(min);
        minimum.width = minimum
            .width
            .saturating_sub(outer.width.saturating_sub(inner.width));
        minimum.height = minimum
            .height
            .saturating_sub(outer.height.saturating_sub(inner.height));
        window.set_min_size(Some(minimum))?;
    }
    // WM_DPICHANGED may have applied a suggested rectangle, or the old
    // minimum may have clamped the first move. Correct once at the new DPI.
    let actual = frame(window)?;
    if actual.origin() != target.origin() || (min.is_some() && actual.size() != target.size()) {
        place()?;
    }
    Ok(())
}
