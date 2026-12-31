//! A display's full bounds select the screen. Its work area constrains the
//! panel. Coordinates are top-left AppKit points on macOS, physical pixels
//! elsewhere. Only sizes and screen-relative offsets are persisted in DIPs.
use super::AppState;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{Manager, WebviewWindow};

#[cfg(target_os = "macos")]
#[path = "placement/macos.rs"]
mod native;
#[cfg(not(target_os = "macos"))]
#[path = "placement/other.rs"]
mod native;

const GAP: f64 = 12.;
const MIN: Size = Size { w: 360., h: 654. };
const DEFAULT: Size = Size { w: 564., h: 660. };
const KEY: &str = "panel_placement";

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Size {
    w: f64,
    h: f64,
}

impl Size {
    fn scaled(self, scale: f64) -> Self {
        Self {
            w: (self.w * scale).round(),
            h: (self.h * scale).round(),
        }
    }
    fn fit(self, area: Rect) -> Self {
        Self {
            w: self.w.min(area.w),
            h: self.h.min(area.h),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn origin(self) -> Point {
        Point {
            x: self.x,
            y: self.y,
        }
    }
    fn size(self) -> Size {
        Size {
            w: self.w,
            h: self.h,
        }
    }
    fn right(self) -> f64 {
        self.x + self.w
    }
    fn bottom(self) -> f64 {
        self.y + self.h
    }
    fn contains(self, p: Point) -> bool {
        (self.x..self.right()).contains(&p.x) && (self.y..self.bottom()).contains(&p.y)
    }
    fn overlap(self, other: Rect) -> f64 {
        (self.right().min(other.right()) - self.x.max(other.x)).max(0.)
            * (self.bottom().min(other.bottom()) - self.y.max(other.y)).max(0.)
    }
    fn distance(self, point: Point) -> f64 {
        let dx = point.x.clamp(self.x, self.right()) - point.x;
        let dy = point.y.clamp(self.y, self.bottom()) - point.y;
        dx * dx + dy * dy
    }
    fn inset(self, gap: f64, minimum: Size) -> Self {
        let dx = if self.w >= minimum.w + 2. * gap {
            gap
        } else {
            0.
        };
        let dy = if self.h >= minimum.h + 2. * gap {
            gap
        } else {
            0.
        };
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: self.w - dx * 2.,
            h: self.h - dy * 2.,
        }
    }
    fn place(self, x: f64, y: f64, size: Size) -> Rect {
        Rect {
            x: x.round().clamp(self.x, (self.right() - size.w).max(self.x)),
            y: y.round()
                .clamp(self.y, (self.bottom() - size.h).max(self.y)),
            w: size.w,
            h: size.h,
        }
    }
}

#[derive(Clone, Debug)]
struct Screen {
    id: String,
    bounds: Rect,
    work: Rect,
    scale: f64,
}

fn at_cursor(screens: &[Screen], cursor: Point) -> Option<&Screen> {
    screens
        .iter()
        .find(|s| s.bounds.contains(cursor))
        .or_else(|| {
            // Screen layout can change between the mouse sample and enumeration.
            screens.iter().min_by(|a, b| {
                a.bounds
                    .distance(cursor)
                    .total_cmp(&b.bounds.distance(cursor))
            })
        })
}

fn under_window(screens: &[Screen], frame: Rect) -> Option<&Screen> {
    screens
        .iter()
        .filter(|s| s.work.overlap(frame) > 0.)
        .max_by(|a, b| a.work.overlap(frame).total_cmp(&b.work.overlap(frame)))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    display: String,
    // Also disambiguates two monitors that report the same name.
    screen_origin: Point,
    offset: Point,
    preferred: Size,
    maximized: bool,
}

impl Saved {
    fn new(screen: &Screen, frame: Rect, preferred: Size, maximized: bool) -> Self {
        Self {
            display: screen.id.clone(),
            screen_origin: screen.bounds.origin(),
            offset: Point {
                x: (frame.x - screen.bounds.x) / screen.scale,
                y: (frame.y - screen.bounds.y) / screen.scale,
            },
            preferred,
            maximized,
        }
    }
    fn restore<'a>(&self, screens: &'a [Screen]) -> Option<(&'a Screen, Point)> {
        let mut candidates = screens.iter().filter(|s| s.id == self.display);
        let first = candidates.next()?;
        let exact = |s: &Screen| s.bounds.origin() == self.screen_origin;
        let s = if exact(first) {
            first
        } else if self.display.is_empty() || candidates.clone().next().is_some() {
            candidates.find(|s| exact(s))?
        } else {
            first
        };
        Some((
            s,
            Point {
                x: s.bounds.x + self.offset.x * s.scale,
                y: s.bounds.y + self.offset.y * s.scale,
            },
        ))
    }
}

#[derive(Debug, PartialEq)]
struct Plan {
    frame: Rect,
    minimum: Size,
    scale: f64,
}

fn plan(screens: &[Screen], cursor: Point, mode: &str, last: Option<&Saved>) -> Option<Plan> {
    let restored = last
        .filter(|_| mode == "last")
        .and_then(|p| p.restore(screens));
    let screen = match restored {
        Some((screen, _)) => screen,
        None => at_cursor(screens, cursor)?,
    };
    let scale = screen.scale;
    let minimum = MIN.scaled(scale).fit(screen.work);
    let gap = (GAP * scale).round();
    let area = if restored.is_some() {
        screen.work
    } else {
        screen.work.inset(gap, minimum)
    };
    let size = last
        .map_or(DEFAULT, |p| p.preferred)
        .scaled(scale)
        .fit(area);
    let (x, y) = if let Some((_, p)) = restored {
        (p.x, p.y)
    } else if mode == "top" {
        (area.x + (area.w - size.w) / 2., area.y)
    } else {
        let beside = |v: f64, end: f64, length: f64| {
            if v + gap + length <= end {
                v + gap
            } else {
                v - gap - length
            }
        };
        (
            beside(cursor.x, area.right(), size.w),
            beside(cursor.y, area.bottom(), size.h),
        )
    };
    Some(Plan {
        frame: area.place(x, y, size),
        minimum,
        scale,
    })
}

#[derive(Default)]
pub(super) struct Memory {
    saved: Option<Saved>,
    fitted: Option<Size>,
}

impl Memory {
    fn remember(&mut self, screen: &Screen, frame: Rect, maximized: bool) -> bool {
        let old = self.saved.as_ref().map_or(DEFAULT, |s| s.preferred);
        let actual = Size {
            w: frame.w / screen.scale,
            h: frame.h / screen.scale,
        };
        // Do not turn a temporary small-display fit or a DPI rounding error
        // into a permanent user resize. Preserve each dimension independently.
        let fitted = self.fitted.unwrap_or(old);
        let dimension = |value: f64, expected: f64, old: f64, min: f64| {
            if maximized || (value - expected).abs() <= 1. {
                old
            } else {
                value.max(min)
            }
        };
        let preferred = Size {
            w: dimension(actual.w, fitted.w, old.w, MIN.w),
            h: dimension(actual.h, fitted.h, old.h, MIN.h),
        };
        let next = Saved::new(screen, frame, preferred, maximized);
        if self.saved.as_ref() == Some(&next) {
            return false;
        }
        self.saved = Some(next);
        true
    }
}

// Versions through 1.0.2 saved a physical frame without a display identifier.
// Only import it if a real work area intersects it. The hidden window's
// default position (or an arbitrary zero-overlap monitor) isn't a last frame.
#[derive(Deserialize)]
struct Legacy {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    #[serde(default)]
    maximized: bool,
}

fn legacy(window: &WebviewWindow) -> Option<Saved> {
    let path = window
        .app_handle()
        .path()
        .app_config_dir()
        .ok()?
        .join("panel-window-state.json");
    let state = std::fs::File::open(path).ok()?;
    #[derive(Deserialize)]
    struct File {
        main: Legacy,
    }
    let File { main: old } = serde_json::from_reader(state).ok()?;
    if old.width == 0 || old.height == 0 {
        return None;
    }
    let (screens, _) = native::desktop(window).ok()?;
    let frame = Rect {
        x: old.x.into(),
        y: old.y.into(),
        w: old.width.into(),
        h: old.height.into(),
    };
    // The old macOS coordinates were multiplied by the window's backing scale.
    #[cfg(target_os = "macos")]
    let frame = {
        let monitors = window.available_monitors().ok()?;
        let scale = monitors
            .iter()
            .max_by_key(|m| {
                let area = m.work_area();
                let bounds = Rect {
                    x: area.position.x.into(),
                    y: area.position.y.into(),
                    w: area.size.width.into(),
                    h: area.size.height.into(),
                };
                bounds.overlap(frame) as u64
            })?
            .scale_factor();
        Rect {
            x: frame.x / scale,
            y: frame.y / scale,
            w: frame.w / scale,
            h: frame.h / scale,
        }
    };
    let screen = under_window(&screens, frame)?;
    let preferred = Size {
        w: (frame.w / screen.scale).max(MIN.w),
        h: (frame.h / screen.scale).max(MIN.h),
    };
    Some(Saved::new(screen, frame, preferred, old.maximized))
}

pub(super) fn load(app: &tauri::AppHandle, store: &crate::store::Store) -> Memory {
    if crate::platform::wayland() {
        return Memory::default();
    }
    let saved = store
        .local_value(KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Saved>(&s).ok())
        .filter(|s| s.preferred.w >= MIN.w && s.preferred.h >= MIN.h)
        .or_else(|| legacy(&app.get_webview_window("main")?));
    Memory {
        saved,
        fitted: None,
    }
}

pub(super) fn persist(state: &AppState) -> Result<()> {
    // Take the database lock first, then write the latest sample. Two fast
    // hide/show cycles must never race to commit an older frame last.
    let store = state.store.lock().unwrap();
    let saved = state.placement.lock().unwrap().saved.clone();
    if let Some(saved) = saved {
        store.set_local_value(KEY, Some(&serde_json::to_string(&saved)?))?;
    }
    Ok(())
}

pub(super) fn remember(window: &WebviewWindow) -> Result<()> {
    if window.label() != "main"
        || crate::platform::wayland()
        || !window.is_visible()?
        || window.is_minimized()?
        || window.is_fullscreen()?
    {
        return Ok(());
    }
    let frame = native::frame(window)?;
    let (screens, _) = native::desktop(window)?;
    let Some(screen) = under_window(&screens, frame) else {
        return Ok(());
    };
    let maximized = window.is_maximized()?;
    let state = window.state::<Arc<AppState>>();
    let changed = state
        .placement
        .lock()
        .unwrap()
        .remember(screen, frame, maximized);
    if changed {
        let state = state.inner().clone();
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(e) = persist(&state) {
                eprintln!("Cannot save history panel position: {e}");
            }
        });
    }
    Ok(())
}

// Run on the UI thread. No mutable guard is held across a call into AppKit,
// Win32 or GTK. Native resizes can synchronously fire window callbacks.
pub(super) fn position(window: &WebviewWindow, state: &AppState, mode: &str) -> Result<()> {
    if crate::platform::wayland() || window.is_fullscreen()? {
        return Ok(());
    }
    let (screens, cursor) = native::desktop(window)?;
    let saved = state.placement.lock().unwrap().saved.clone();
    let plan = plan(&screens, cursor, mode, saved.as_ref()).context("没有可用的显示器")?;
    if window.is_maximized()? {
        window.unmaximize()?;
    }
    native::apply(window, plan.frame, Some(plan.minimum))?;
    state.placement.lock().unwrap().fitted = Some(Size {
        w: plan.frame.w / plan.scale,
        h: plan.frame.h / plan.scale,
    });
    if mode == "last" && saved.is_some_and(|s| s.maximized && s.restore(&screens).is_some()) {
        window.maximize()?;
    }
    Ok(())
}

// Place a newly opened auxiliary window beside the panel using its actual
// monitor. Opening Settings or Preview must never change the saved panel.
pub(super) fn beside(window: &WebviewWindow, main: &WebviewWindow) -> Result<()> {
    if crate::platform::wayland() {
        return Ok(());
    }
    let (screens, _) = native::desktop(main)?;
    let anchor = native::frame(main)?;
    let Some(screen) = under_window(&screens, anchor) else {
        return Ok(());
    };
    let area = screen.work;
    let size = native::frame(window)?.size();
    #[cfg(not(target_os = "macos"))]
    let size = size.scaled(screen.scale / window.scale_factor()?);
    let gap = (10. * screen.scale).round();
    let right = anchor.right() + gap;
    let left = anchor.x - size.w - gap;
    let x = if right + size.w <= area.right() || right + size.w - area.right() < area.x - left {
        right
    } else {
        left
    };
    native::apply(window, area.place(x, anchor.y, size), None)
}

#[cfg(test)]
mod tests;
