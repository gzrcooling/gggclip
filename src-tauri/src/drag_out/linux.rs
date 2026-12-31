use super::Payload;
use crate::model::web_url;
use anyhow::{Context, Result};
use gtk::{TargetList, gdk, gdk_pixbuf::Pixbuf, glib::Propagation, prelude::*};
use std::{cell::Cell, io::Cursor, rc::Rc};

pub(super) fn start(
    native: &gtk::ApplicationWindow,
    payload: Payload,
    preview: Vec<u8>,
    hotspot: (i32, i32),
    done: impl FnOnce(bool) + 'static,
) -> Result<()> {
    const TEXT: u32 = 0;
    const HTML: u32 = 1;
    const RTF: u32 = 2;
    const URI: u32 = 3;

    let icon = Pixbuf::from_read(Cursor::new(preview))?;
    let targets = TargetList::new(&[]);
    // GTK expects an ASCII URI list, including for staged PNG files.
    let mut uris = Vec::new();
    match &payload {
        Payload::File(path) => uris.push(gtk::glib::filename_to_uri(path, None)?.to_string()),
        Payload::Files(paths) => {
            for path in paths {
                uris.push(gtk::glib::filename_to_uri(path, None)?.to_string());
            }
        }
        Payload::Text(d) => {
            if d.html.is_some() {
                targets.add(&gdk::Atom::intern("text/html"), 0, HTML);
            }
            if d.rtf.is_some() {
                for mime in ["text/rtf", "application/rtf"] {
                    targets.add(&gdk::Atom::intern(mime), 0, RTF);
                }
            }
            targets.add_text_targets(TEXT);
            if d.link
                && let Some(url) = web_url(d.text.trim())
            {
                uris.push(String::from(url));
            }
        }
    }
    if !uris.is_empty() {
        targets.add_uri_targets(URI);
    }

    // Start this gesture explicitly. Installing a permanent GTK drag source
    // would also intercept future attempts to move a card within the panel.
    let drag = native
        .drag_begin_with_coordinates(&targets, gdk::DragAction::COPY, 1, None, -1, -1)
        .context("无法开始拖动片段")?;
    drag.drag_set_icon_pixbuf(&icon, hotspot.0, hotspot.1);
    let session = drag.as_ptr();
    let data = native.connect_drag_data_get(move |_, ctx, selection, info, _| {
        if ctx.as_ptr() != session {
            return;
        }
        if info == URI {
            let refs: Vec<_> = uris.iter().map(String::as_str).collect();
            selection.set_uris(&refs);
        } else if let Payload::Text(d) = &payload {
            let bytes = match info {
                HTML => d.html.as_deref(),
                RTF => d.rtf.as_deref(),
                TEXT if d.text.contains('\0') => Some(d.text.as_str()),
                TEXT => {
                    selection.set_text(&d.text);
                    return;
                }
                _ => None,
            };
            if let Some(value) = bytes {
                selection.set(&selection.target(), 8, value.as_bytes());
            }
        }
    });

    // GTK may request several representations after the mouse is released.
    // Keep the snapshot until drag-end, including when the drag is cancelled.
    let failed = Rc::new(Cell::new(false));
    let cancelled = failed.clone();
    let failure = native.connect_drag_failed(move |_, ctx, _| {
        if ctx.as_ptr() == session {
            cancelled.set(true);
        }
        Propagation::Proceed
    });
    let done = Cell::new(Some(done));
    let handlers = Rc::new(Cell::new(None));
    let pending = handlers.clone();
    let end = native.connect_drag_end(move |window, ctx| {
        if ctx.as_ptr() == session
            && let Some(ids) = pending.take()
        {
            for id in ids {
                window.disconnect(id);
            }
            if let Some(done) = done.take() {
                done(!failed.get());
            }
        }
    });
    handlers.set(Some([data, failure, end]));
    Ok(())
}
