//! X11 selections live on the owner's window. Reuse the long-lived Writer
//! context so the restored formats remain available after the click returns.
use super::{Draft, Kind, Writer, context, paste_and_wait, platform};
use anyhow::{Context, Result, anyhow, ensure};
use clipboard_rs::{Clipboard, ClipboardContent, ClipboardContext};
use url::Url;
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{Event, xfixes, xproto::ConnectionExt},
};

const MARKER: &str = "application/x-gggclip-temporary-paste";
const CHANGED: &str = "剪贴板已变更，已取消粘贴";
const UNSUPPORTED: &str = "无法完整保留原剪贴板，已取消粘贴";

fn contents(draft: &Draft, token: &[u8], limit: usize) -> Result<Vec<ClipboardContent>> {
    let mut data = vec![];
    match draft.kind {
        Kind::File => {
            let uri = Url::from_file_path(&draft.text).map_err(|_| anyhow!("无效的文件路径"))?;
            data.push(ClipboardContent::Files(vec![uri.into()]));
        }
        Kind::Image => {
            let png = &draft.image.as_ref().context("图片数据不存在")?.data;
            ensure!(png.len() <= limit, "图片数据超过大小限制");
            data.push(ClipboardContent::Other("image/png".into(), png.clone()));
        }
        _ => {
            ensure!(draft.text.len() <= limit, "文字过长");
            data.push(ClipboardContent::Text(draft.text.clone()));
            if let Some(html) = &draft.html {
                ensure!(html.len() <= limit, "文字过长");
                data.push(ClipboardContent::Html(html.clone()));
            }
            if let Some(rtf) = &draft.rtf {
                ensure!(rtf.len() <= limit, "文字过长");
                data.push(ClipboardContent::Rtf(rtf.clone()));
            }
        }
    }
    data.push(ClipboardContent::Other(MARKER.into(), token.to_vec()));
    Ok(data)
}

fn snapshot(ctx: &ClipboardContext, owner: u32, limit: usize) -> Result<Vec<ClipboardContent>> {
    if owner == 0 {
        return Ok(Vec::new());
    }
    let formats = ctx.available_formats().map_err(|_| anyhow!(UNSUPPORTED))?;
    ensure!(formats.len() <= 128, UNSUPPORTED);
    let mut remaining = 128 * 1024 * 1024;
    let mut saved = vec![];
    for format in &formats {
        // Selection operations are commands, not data. In particular,
        // requesting DELETE would modify the user's original application.
        if matches!(
            format.as_str(),
            "DELETE"
                | "INSERT_SELECTION"
                | "INSERT_PROPERTY"
                | "SAVE_TARGETS"
                | "MULTIPLE"
                | "TARGETS"
                | "TIMESTAMP"
                | MARKER
        ) {
            continue;
        }
        let data = match ctx.get_buffer(format) {
            Ok(bytes) => bytes,
            // TEXT is a request to choose a concrete encoding. GTK may
            // respond with another type, rejected by clipboard-rs.
            Err(_) if format == "TEXT" && formats.iter().any(|s| s == "UTF8_STRING") => continue,
            Err(_) => anyhow::bail!(UNSUPPORTED),
        };
        ensure!(data.len() <= limit && data.len() <= remaining, UNSUPPORTED);
        remaining -= data.len();
        saved.push(ClipboardContent::Other(format.clone(), data));
    }
    ensure!(formats.is_empty() || !saved.is_empty(), UNSUPPORTED);
    Ok(saved)
}

impl Writer {
    pub(super) fn paste_x11(
        &mut self,
        drafts: &[Draft],
        mut paste: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        if self.context.is_none() {
            self.context = Some(context()?);
        }
        let ctx = self.context.as_ref().unwrap();
        let (conn, screen) = x11rb::connect(None)?;
        // clipboard-rs serves each format in one ChangeProperty request.
        let limit = conn.maximum_request_bytes().saturating_sub(32);

        // A second copy from the same window keeps its XID. Watch selection
        // changes while fetching the original formats as well as checking it.
        let atom = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
        xfixes::query_version(&conn, 5, 0)?.reply()?;
        xfixes::select_selection_input(
            &conn,
            conn.setup().roots[screen].root,
            atom,
            xfixes::SelectionEventMask::SET_SELECTION_OWNER,
        )?
        .check()?;
        let before = platform::clipboard_owner().context(UNSUPPORTED)?;
        let saved = snapshot(ctx, before, limit)?;
        let unchanged = |last: Option<(u32, uuid::Uuid)>| -> Result<bool> {
            let owner = if let Some((owner, token)) = last {
                if platform::clipboard_owner() != Some(owner)
                    || !ctx.get_buffer(MARKER).is_ok_and(|v| v == token.as_bytes())
                {
                    return Ok(false);
                }
                owner
            } else {
                before
            };
            if conn.get_selection_owner(atom)?.reply()?.owner != owner {
                return Ok(false);
            }
            // After the first write our own SetSelectionOwner also sends
            // notifications. Never accept a handoff through a different XID.
            while let Some(event) = conn.poll_for_event()? {
                if let Event::XfixesSelectionNotify(change) = event
                    && (last.is_none() || change.owner != owner)
                {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let mut last = None;
        let result = drafts.iter().try_for_each(|draft| {
            let token = uuid::Uuid::new_v4();
            let temporary = contents(draft, token.as_bytes(), limit)?;
            ensure!(unchanged(last)?, CHANGED);
            ctx.set(temporary).map_err(|e| anyhow!("{e}"))?;
            self.restored_owner = None;
            self.suppress = None;
            let owner = platform::clipboard_owner()
                .filter(|id| *id != 0)
                .context(CHANGED)?;
            ensure!(unchanged(Some((owner, token)))?, CHANGED);
            last = Some((owner, token));
            paste_and_wait(draft, drafts.len(), &mut paste)
        });
        // Restore on a failed shortcut too. A new copy always takes priority.
        if let Some((owner, _)) = last
            && unchanged(last)?
        {
            if saved.is_empty() {
                ctx.clear()
            } else {
                ctx.set(saved)
            }
            .map_err(|_| anyhow!("无法恢复原剪贴板"))?;
            // Only suppress our own selection. An external clipboard
            // manager can immediately claim the restored formats.
            self.restored_owner = platform::clipboard_owner().filter(|id| *id == owner);
        }
        result
    }
}
