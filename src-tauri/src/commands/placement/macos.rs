use super::*;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSEvent, NSScreen, NSWindow};
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSRect, NSSize, ns_string};

// Keep every position and size in AppKit points. Tao scales cursor coordinates
// by the primary display and window coordinates by the window's old display.
// Neither backing scale belongs in a move between two different displays.
fn screens() -> Result<(Retained<NSArray<NSScreen>>, f64)> {
    let mtm = MainThreadMarker::new().context("窗口定位需要在主线程执行")?;
    let screens = NSScreen::screens(mtm);
    // The first screen defines the global origin. mainScreen follows the key
    // window, which could still be on the previous screen or hidden.
    let primary = screens.firstObject().context("没有可用的显示器")?.frame();
    Ok((screens, primary.origin.y + primary.size.height))
}

fn from_appkit(r: NSRect, top: f64) -> Rect {
    Rect {
        x: r.origin.x,
        y: top - r.origin.y - r.size.height,
        w: r.size.width,
        h: r.size.height,
    }
}

fn to_appkit(r: Rect, top: f64) -> NSRect {
    NSRect::new(NSPoint::new(r.x, top - r.y - r.h), NSSize::new(r.w, r.h))
}

pub(super) fn desktop(_window: &WebviewWindow) -> Result<(Vec<Screen>, Point)> {
    let (screens, top) = screens()?;
    let mouse = NSEvent::mouseLocation();
    let cursor = Point {
        x: mouse.x,
        y: top - mouse.y,
    };
    let displays = screens
        .iter()
        .map(|screen| {
            let id = screen
                .deviceDescription()
                .objectForKey(ns_string!("NSScreenNumber"))
                .and_then(|value| value.downcast::<NSNumber>().ok())
                .map(|number| format!("cg:{}", number.unsignedIntValue()))
                .unwrap_or_else(|| screen.localizedName().to_string());
            Screen {
                id,
                bounds: from_appkit(screen.frame(), top),
                work: from_appkit(screen.visibleFrame(), top),
                scale: 1.0,
            }
        })
        .collect();
    Ok((displays, cursor))
}

pub(super) fn frame(window: &WebviewWindow) -> Result<Rect> {
    let (_, top) = screens()?;
    // SAFETY: screens() checked the main thread. Tauri owns the live NSWindow.
    let native = unsafe { &*window.ns_window()?.cast::<NSWindow>() };
    Ok(from_appkit(native.frame(), top))
}

pub(super) fn apply(window: &WebviewWindow, frame: Rect, min: Option<Size>) -> Result<()> {
    let (_, top) = screens()?;
    // SAFETY: screens() checked the main thread. Tauri owns the live NSWindow.
    let native = unsafe { &*window.ns_window()?.cast::<NSWindow>() };
    if let Some(min) = min {
        // Use the outer frame including the overlay title bar in a single operation
        // so a screen change cannot alter the meaning of the second operation.
        native.setMinSize(NSSize::new(min.w, min.h));
        native.setFrame_display(to_appkit(frame, top), true);
    } else {
        native.setFrameTopLeftPoint(NSPoint::new(frame.x, top - frame.y));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appkit_points_round_trip_on_negative_and_offset_displays() {
        let top = 982.0;
        for (x, y, expected_y) in [
            (0.0, 302.0, 24.0),
            (-1410.5, 1042.0, -716.0),
            (1610.0, -940.5, 1266.5),
        ] {
            let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(564.0, 656.0));
            let converted = from_appkit(frame, top);
            assert_eq!((converted.x, converted.y), (x, expected_y));
            assert_eq!(to_appkit(converted, top), frame);
        }
    }
}
