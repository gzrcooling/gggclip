//! X11 is pull-based: a new owner replaces the previous data, not just its
//! notification. Block on XFixes while idle and fetch ordinary text promptly.
use super::MAX_TEXT;
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};
use x11rb::{
    COPY_DEPTH_FROM_PARENT, CURRENT_TIME,
    connection::Connection,
    protocol::{
        Event, xfixes,
        xproto::{
            Atom, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, Property, WindowClass,
        },
    },
    rust_connection::RustConnection,
};

fn subscribe(conn: &RustConnection, screen: usize, clipboard: Atom) -> Result<()> {
    xfixes::query_version(conn, 5, 0)?.reply()?;
    xfixes::select_selection_input(
        conn,
        conn.setup().roots[screen].root,
        clipboard,
        xfixes::SelectionEventMask::SET_SELECTION_OWNER
            | xfixes::SelectionEventMask::SELECTION_CLIENT_CLOSE
            | xfixes::SelectionEventMask::SELECTION_WINDOW_DESTROY,
    )?
    .check()?;
    Ok(())
}

pub(super) fn watch(changed: impl Fn()) -> Result<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let clipboard = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
    subscribe(&conn, screen, clipboard)?;
    loop {
        if let Event::XfixesSelectionNotify(event) = conn.wait_for_event()?
            && event.selection == clipboard
        {
            changed();
        }
    }
}

// clipboard-rs fetches formats and data through separate requests. Even a
// single owner window can replace its clipboard contents between requests.
// Discard a mixed read and let the watch notification trigger a fresh one.
pub(super) fn stable<T>(read: impl FnOnce() -> Result<Option<T>>) -> Result<Option<T>> {
    let (conn, screen) = x11rb::connect(None)?;
    let clipboard = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
    subscribe(&conn, screen, clipboard)?;
    let result = read();
    // Synchronize with the server before checking for queued changes.
    conn.get_selection_owner(clipboard)?.reply()?;
    while let Some(event) = conn.poll_for_event()? {
        if matches!(event, Event::XfixesSelectionNotify(_)) {
            return Ok(None);
        }
    }
    result
}

x11rb::atom_manager! {
    Atoms: Cookies {
        CLIPBOARD,
        GGGCLIP_SELECTION,
        TARGETS,
        INCR,
        TIMESTAMP,
        SAVE_TARGETS,
        MULTIPLE,
        TEXT,
        COMPOUND_TEXT,
        UTF8_STRING,
        PLAIN: b"text/plain",
        UTF8: b"text/plain;charset=utf-8",
        UTF8_UPPER: b"text/plain;charset=UTF-8",
    }
}

// Only take the shortcut when *all* targets are plain text or standard
// selection operations. Anything else goes through the full format checks,
// including concealed/private data, files, images and rich-text alternatives.
fn text_target(atoms: &Atoms, targets: &[Atom]) -> Option<Atom> {
    let utf8 = [atoms.UTF8_STRING, atoms.UTF8, atoms.UTF8_UPPER];
    let allowed = [
        atoms.TARGETS,
        atoms.TIMESTAMP,
        atoms.SAVE_TARGETS,
        atoms.MULTIPLE,
        atoms.TEXT,
        atoms.COMPOUND_TEXT,
        atoms.PLAIN,
        AtomEnum::STRING.into(),
    ];
    if targets
        .iter()
        .any(|id| !utf8.contains(id) && !allowed.contains(id))
    {
        return None;
    }
    utf8.into_iter().find(|id| targets.contains(id))
}

// A short-lived requestor isolates late replies and abandoned INCR transfers.
// Recheck XFixes on the same connection to avoid combining an old TARGETS list
// with data from a later (possibly private) copy, even from the same XID.
pub(super) fn plain_text() -> Result<Option<String>> {
    let (conn, screen) = x11rb::connect(None)?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let window = conn.generate_id()?;
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        conn.setup().roots[screen].root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    subscribe(&conn, screen, atoms.CLIPBOARD)?;
    let property = atoms.GGGCLIP_SELECTION;
    let request = |target: Atom, limit: usize| -> Result<Vec<u8>> {
        conn.convert_selection(window, atoms.CLIPBOARD, target, property, CURRENT_TIME)?;
        conn.flush()?;
        let start = Instant::now();
        let mut incremental = false;
        let mut data = Vec::new();
        loop {
            ensure!(
                start.elapsed() < Duration::from_millis(500),
                "X11 clipboard timeout"
            );
            match conn.poll_for_event()? {
                None => {
                    // Only while a transfer is outstanding. clipboard-rs sleeps
                    // 50 ms per reply and can miss the next selection entirely.
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Some(Event::XfixesSelectionNotify(_)) => anyhow::bail!("X11 selection changed"),
                Some(Event::SelectionNotify(e))
                    if !incremental
                        && e.requestor == window
                        && e.selection == atoms.CLIPBOARD
                        && e.target == target =>
                {
                    ensure!(e.property == property, "X11 conversion refused");
                }
                Some(Event::PropertyNotify(e))
                    if incremental
                        && e.window == window
                        && e.atom == property
                        && e.state == Property::NEW_VALUE => {}
                _ => continue,
            }
            let reply = conn
                .get_property(
                    true,
                    window,
                    property,
                    AtomEnum::ANY,
                    0,
                    (limit - data.len()).div_ceil(4) as u32,
                )?
                .reply()?;
            ensure!(
                reply.bytes_after == 0 && reply.value.len() <= limit - data.len(),
                "X11 data too large"
            );
            if !incremental && reply.type_ == atoms.INCR {
                incremental = true;
                continue;
            }
            let valid = if target == atoms.TARGETS {
                reply.type_ == Atom::from(AtomEnum::ATOM) && reply.format == 32
            } else {
                reply.type_ == target && reply.format == 8
            };
            ensure!(valid, "X11 data type mismatch");
            if !incremental || reply.value.is_empty() {
                data.extend_from_slice(&reply.value);
                return Ok(data);
            }
            data.extend_from_slice(&reply.value);
        }
    };
    let formats = request(atoms.TARGETS, 4096)?;
    let targets = formats
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_ne_bytes(*v))
        .collect::<Vec<_>>();
    let Some(target) = text_target(&atoms, &targets) else {
        return Ok(None);
    };
    let bytes = request(target, MAX_TEXT)?;
    while let Some(event) = conn.poll_for_event()? {
        ensure!(
            !matches!(event, Event::XfixesSelectionNotify(_)),
            "X11 selection changed"
        );
    }
    Ok(Some(String::from_utf8(bytes)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_rich_targets_must_reach_full_privacy_and_format_checks() {
        // X11 allocates non-core atoms dynamically; their values have no
        // significance beyond distinctness within one display.
        let atoms = Atoms {
            CLIPBOARD: 101,
            GGGCLIP_SELECTION: 102,
            TARGETS: 103,
            INCR: 104,
            TIMESTAMP: 105,
            SAVE_TARGETS: 106,
            MULTIPLE: 107,
            TEXT: 108,
            COMPOUND_TEXT: 109,
            UTF8_STRING: 110,
            PLAIN: 111,
            UTF8: 112,
            UTF8_UPPER: 113,
        };
        let mut targets = vec![atoms.TARGETS, atoms.UTF8, atoms.TIMESTAMP];
        assert_eq!(text_target(&atoms, &targets), Some(atoms.UTF8));
        targets.push(atoms.UTF8_STRING);
        assert_eq!(text_target(&atoms, &targets), Some(atoms.UTF8_STRING));
        targets.push(200); // e.g. application/x-kde-passwordManagerHint
        assert_eq!(text_target(&atoms, &targets), None);
        targets[4] = 201; // e.g. text/html
        assert_eq!(text_target(&atoms, &targets), None);
        assert_eq!(text_target(&atoms, &[atoms.TEXT, atoms.PLAIN]), None);
    }
}
