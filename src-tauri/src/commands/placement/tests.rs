use super::*;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

fn screen(id: &str, bounds: Rect, scale: f64) -> Screen {
    Screen {
        id: id.into(),
        bounds,
        work: bounds,
        scale,
    }
}

fn primary() -> Screen {
    screen("main", rect(0., 0., 1920., 1440.), 1.)
}

fn left() -> Screen {
    let mut s = screen("left", rect(-2560., -200., 2560., 1440.), 1.5);
    s.work = rect(-2500., -170., 2500., 1360.);
    s
}

#[test]
fn fixed_uses_pointer_display_even_over_its_taskbar() {
    let screens = [primary(), left()];
    let saved = Saved::new(&screens[0], rect(40., 20., 564., 660.), DEFAULT, false);
    let fixed = |x| {
        plan(&screens, Point { x, y: 50. }, "top", Some(&saved))
            .unwrap()
            .frame
    };
    // The taskbar belongs to the display, but the panel centers in the work area.
    assert_eq!(fixed(-2550.), rect(-1673., -152., 846., 990.));
    assert_eq!(fixed(-0.5), fixed(-2550.));
    assert_eq!(fixed(0.), rect(678., 12., 564., 660.));
    assert_eq!(fixed(1900.), fixed(0.));
}

#[test]
fn cursor_flips_each_axis_only_when_the_gap_no_longer_fits() {
    let screens = [primary(), left()];
    let origin = |x, y| {
        plan(&screens, Point { x, y }, "cursor", None)
            .unwrap()
            .frame
            .origin()
    };
    // An exact fit still opens below and to the right.
    assert_eq!(origin(1332., 756.), Point { x: 1344., y: 768. });
    assert_eq!(origin(1333., 756.), Point { x: 757., y: 768. });
    assert_eq!(origin(1332., 757.), Point { x: 1344., y: 85. });
    assert_eq!(origin(1333., 757.), Point { x: 757., y: 85. });
    assert_eq!(origin(-50., 1150.), Point { x: -914., y: 142. });
}

#[test]
fn last_tracks_the_original_display_after_rearrangement_and_dpi_change() {
    let saved = Saved::new(&left(), rect(-2260., -50., 846., 990.), DEFAULT, false);
    let above = screen("left", rect(0., -1440., 2560., 1440.), 1.25);
    let cursor = Point { x: 100., y: 200. };
    let last = |screens: &[Screen]| plan(screens, cursor, "last", Some(&saved)).unwrap().frame;
    assert_eq!(last(&[primary(), left()]), rect(-2260., -50., 846., 990.));
    assert_eq!(last(&[above, primary()]), rect(250., -1315., 705., 825.));
    // A reduced work area can force restoration flush with the screen edges.
    let small = screen("left", rect(0., -620., 700., 620.), 1.);
    assert_eq!(last(&[small, primary()]), rect(136., -620., 564., 620.));
}

#[test]
fn missing_or_disconnected_history_falls_back_to_the_pointer() {
    let screens = [primary(), left()];
    let cursor = Point {
        x: -2000.,
        y: -100.,
    };
    let expected = plan(&screens, cursor, "cursor", None);
    let gone = screen("gone", rect(1920., 0., 1200., 900.), 1.);
    let saved = Saved::new(&gone, gone.bounds, DEFAULT, false);
    assert_eq!(plan(&screens, cursor, "last", None), expected);
    assert_eq!(plan(&screens, cursor, "last", Some(&saved)), expected);
    assert!(plan(&[], cursor, "last", Some(&saved)).is_none());
    assert_eq!(
        at_cursor(&screens, Point { x: -750., y: -250. })
            .unwrap()
            .id,
        "left"
    );
}

#[test]
fn spanning_window_uses_largest_overlap_and_distinguishes_identical_names() {
    let mut other = left();
    other.id = primary().id;
    let screens = [primary(), other];
    let frame = rect(-650., 30., 846., 990.);
    let hit = under_window(&screens, frame).unwrap();
    assert_eq!(hit.bounds, left().bounds);
    let saved = Saved::new(hit, frame, DEFAULT, false);
    let result = plan(&screens, Point { x: 20., y: 50. }, "last", Some(&saved)).unwrap();
    assert_eq!(result.frame, rect(-846., 30., 846., 990.));
    assert!(under_window(&screens, rect(1920., 100., 500., 700.)).is_none());
}

#[test]
fn a_temporary_fit_preserves_preferred_height_when_the_user_changes_width() {
    let large = primary();
    let small = screen("short", rect(0., 0., 900., 620.), 1.);
    let mut memory = Memory::default();
    let frame = rect(20., 20., 800., 1100.);
    assert!(memory.remember(&large, frame, false));
    let top = |s: &Screen, m: &Memory| {
        plan(
            std::slice::from_ref(s),
            s.bounds.origin(),
            "top",
            m.saved.as_ref(),
        )
        .unwrap()
    };
    let fitted = top(&small, &memory);
    assert_eq!(fitted.minimum, Size { w: 360., h: 620. });
    memory.fitted = Some(fitted.frame.size());
    assert!(memory.remember(&small, fitted.frame, false));
    assert!(!memory.remember(&small, fitted.frame, false));
    assert_eq!(top(&large, &memory).frame.size(), frame.size());
    let resized = Rect {
        w: 650.,
        ..fitted.frame
    };
    assert!(memory.remember(&small, resized, false));
    assert_eq!(
        top(&large, &memory).frame.size(),
        Size { w: 650., h: 1100. }
    );
}

#[test]
fn oversized_windows_remain_inside_even_a_tiny_work_area() {
    for s in [
        primary(),
        left(),
        screen("tiny", rect(30., -350., 300., 350.), 2.),
    ] {
        let area = s.work;
        let huge = rect(-200., -300., 8000., 9000.);
        let saved = Saved::new(&s, huge, huge.size(), false);
        for mode in ["cursor", "last", "top"] {
            let p = plan(
                std::slice::from_ref(&s),
                s.bounds.origin(),
                mode,
                Some(&saved),
            )
            .unwrap();
            let f = p.frame;
            assert!(f.w >= p.minimum.w && f.h >= p.minimum.h);
            assert!(f.x >= area.x && f.y >= area.y);
            assert!(f.right() <= area.right() && f.bottom() <= area.bottom());
        }
    }
}
