use super::*;
use rusqlite::{Row, types::Value};
use std::{
    fmt::Write,
    sync::atomic::{AtomicU64, Ordering},
};

static QUERY_TICKET: AtomicU64 = AtomicU64::new(0);

const COLUMNS: &str =
    "e.id,e.category,e.kind,e.title,e.preview,e.captured,e.pinned,e.source,e.ai_category,
    e.hash,e.content_hash,e.source_id,e.share_path,CASE WHEN e.kind='file' THEN e.text END,
    CASE WHEN e.kind IN ('text','html','link','color') THEN ggg_caption(e.text)
         WHEN e.kind='image' THEN e.preview END";

fn clip(row: &Row<'_>, current: &str, ai: bool) -> rusqlite::Result<Clip> {
    let id = row.get(0)?;
    let active = match current.strip_prefix("id:") {
        Some(preferred) => preferred.parse::<i64>().ok() == Some(id),
        None => row.get_ref(9)?.as_str()? == current || row.get_ref(10)?.as_str()? == current,
    };
    let source_id: Option<String> = row.get(11)?;
    let source: Option<String> = row.get(7)?;
    #[cfg(target_os = "windows")]
    let source = source.map(|name| {
        crate::platform::windows_sources::display(source_id.as_deref().unwrap_or_default(), name)
    });
    Ok(Clip {
        id,
        category: row.get(1)?,
        kind: row.get(2)?,
        title: row.get(3)?,
        preview: row.get(4)?,
        captured_at: row.get(5)?,
        pinned: row.get(6)?,
        source,
        ai_category: if ai { row.get(8)? } else { None },
        source_id,
        share_path: row.get(12)?,
        file_path: row.get(13)?,
        current: active,
        caption: row.get(14)?,
    })
}

fn caption(text: &str) -> String {
    match text.len() {
        0..=16_384 => format!("{} 字符", text.graphemes(true).count()),
        16_385..=999_999 => format!("{:.0} KB", text.len() as f64 / 1000.0),
        _ => format!("{:.1} MB", text.len() as f64 / 1_000_000.0),
    }
}

impl Store {
    pub fn initialize_functions(&self) -> Result<()> {
        use rusqlite::functions::FunctionFlags;
        let flags = FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS;
        self.db
            .create_scalar_function("ggg_fold", 1, flags, |ctx| {
                Ok(fold(ctx.get_raw(0).as_str()?))
            })?;
        self.db
            .create_scalar_function("ggg_caption", 1, flags, |ctx| {
                Ok(caption(ctx.get_raw(0).as_str()?))
            })?;
        Ok(())
    }

    fn ai_enabled(&self) -> Result<bool> {
        let model = self.settings()?.model;
        Ok(model.enabled && model.endpoint().is_ok())
    }

    // A desktop card needs exactly one list row. Leave the full text, image
    // and rich formats in the store until the user actually clicks to paste.
    pub(crate) fn pin_card(&self, id: i64, current: &str) -> Result<Clip> {
        let ai = self.ai_enabled()?;
        self.db
            .prepare_cached(&format!("SELECT {COLUMNS} FROM clips e WHERE e.id=?"))?
            .query_row([id], |row| clip(row, current, ai))
            .context("找不到片段")
    }

    pub fn detail(&self, id: i64, current: &str) -> Result<Detail> {
        let ai = self.ai_enabled()?;
        self.db
            .query_row(
                &format!(
                    "SELECT {COLUMNS},e.text,e.html,e.rtf,e.ocr,e.summary FROM clips e WHERE e.id=?"
                ),
                [id],
                |row| {
                    let clip = clip(row, current, ai)?;
                    let text: String = row.get(15)?;
                    let color = (clip.kind == "color")
                        .then(|| model::color_value(&text))
                        .flatten();
                    Ok(Detail {
                        clip,
                        text,
                        html: row.get(16)?,
                        rtf: row.get(17)?,
                        ocr: row.get(18)?,
                        summary: if ai { row.get(19)? } else { None },
                        color,
                    })
                },
            )
            .context("找不到片段")
    }

    pub fn sources(&self, category: i64) -> Result<Vec<(String, String)>> {
        // Seek directly to the next distinct ID and the largest nonempty
        // label in clips_source. Work scales with apps, not history length.
        let sql = "WITH RECURSIVE sources(id) AS (
                    SELECT min(source_id) FROM clips WHERE category=?1 AND source_id>''
                    UNION ALL
                    SELECT (SELECT min(source_id) FROM clips WHERE category=?1 AND source_id>s.id)
                    FROM sources s WHERE s.id IS NOT NULL)
                   SELECT id,coalesce((SELECT max(nullif(trim(source),'')) FROM clips
                                        WHERE category=?1 AND source_id=s.id),id)
                   FROM sources s WHERE s.id IS NOT NULL ORDER BY 2 COLLATE NOCASE,1";
        Ok(self
            .db
            .prepare_cached(sql)?
            .query_map([category], |r| {
                let id: String = r.get(0)?;
                let name: String = r.get(1)?;
                #[cfg(target_os = "windows")]
                let name = crate::platform::windows_sources::display(&id, name);
                Ok((id, name))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn ai_categories(&self, category: i64) -> Result<Vec<String>> {
        if !self.ai_enabled()? {
            return Ok(vec![]);
        }
        Ok(self.db.prepare("SELECT min(ai_category) FROM clips
            WHERE category=? AND ai_category<>'' GROUP BY ai_category COLLATE NOCASE ORDER BY 1 COLLATE NOCASE")?
            .query_map([category],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    // The history panel is the only list consumer. Allocate the ticket before
    // waiting for the store mutex so the running SQLite query can stop early.
    pub fn begin_query() -> u64 {
        QUERY_TICKET.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    pub fn page_latest(
        &self,
        filter: Filter,
        recent_use: bool,
        include_ocr: bool,
        current: &str,
        related: &[String],
        ticket: u64,
    ) -> Result<Page> {
        ensure!(QUERY_TICKET.load(Ordering::Relaxed) == ticket, "搜索已更新");
        self.db.progress_handler(
            2000,
            Some(move || QUERY_TICKET.load(Ordering::Relaxed) != ticket),
        );
        let result = self.page(filter, recent_use, include_ocr, current, related);
        self.db.progress_handler(0, None::<fn() -> bool>);
        result
    }

    pub fn page(
        &self,
        filter: Filter,
        recent_use: bool,
        include_ocr: bool,
        current: &str,
        related: &[String],
    ) -> Result<Page> {
        let ai = self.ai_enabled()?;
        let mut clause = String::from("e.category=?");
        let mut values = vec![Value::Integer(filter.category)];
        if filter.kind == "text" {
            clause.push_str(" AND e.kind IN ('text','html')");
        } else if !filter.kind.is_empty() {
            clause.push_str(" AND e.kind=?");
            values.push(filter.kind.into());
        }
        if ai && !filter.ai_category.trim().is_empty() {
            clause.push_str(" AND e.ai_category=? COLLATE NOCASE");
            values.push(filter.ai_category.into());
        }
        if !filter.source_ids.is_empty() || filter.include_unknown {
            clause.push_str(" AND (");
            // Use the NOCASE source index for one app. Bind larger selections
            // as one JSON array to keep the SQL and parameter count fixed.
            match filter.source_ids.as_slice() {
                [] => {}
                [id] => {
                    clause.push_str("e.source_id=? COLLATE NOCASE");
                    values.push(id.clone().into());
                }
                ids => {
                    clause
                        .push_str("e.source_id COLLATE NOCASE IN (SELECT value FROM json_each(?))");
                    values.push(serde_json::to_string(ids)?.into());
                }
            }
            if filter.include_unknown {
                if !filter.source_ids.is_empty() {
                    clause.push_str(" OR ");
                }
                clause.push_str("e.source_id IS NULL OR e.source_id=''");
            }
            clause.push(')');
        }
        if let Some(from) = filter.from {
            clause.push_str(" AND e.captured>=?");
            values.push(from.into());
        }
        if let Some(until) = filter.until {
            clause.push_str(" AND e.captured<?");
            values.push(until.into());
        }
        let query = fold(filter.query.trim());
        if !query.is_empty() {
            let mut terms = vec![query];
            if ai {
                for text in related.iter().take(8).filter(|t| t.len() <= 80) {
                    let term = fold(text.trim());
                    if !term.is_empty() && !terms.contains(&term) {
                        terms.push(term);
                    }
                }
            }
            clause.push_str(" AND (");
            for (idx, term) in terms.iter().enumerate() {
                if idx > 0 {
                    clause.push_str(" OR ");
                }
                search_term(&mut clause, &mut values, term, include_ocr, ai);
            }
            clause.push(')');
        }
        let limit = filter.limit.unwrap_or(PAGE_SIZE).clamp(1, 10_000);
        values.push(i64::from(limit + 1).into());
        values.push(i64::from(filter.offset).into());
        let order = if recent_use && filter.category == 0 {
            "max(e.captured,coalesce(e.used,e.captured)) DESC"
        } else {
            "e.position,e.captured DESC"
        };
        let sql = format!(
            "SELECT {COLUMNS} FROM clips e WHERE {clause}
             ORDER BY e.pinned DESC,e.pin_order DESC,{order},e.id DESC LIMIT ? OFFSET ?"
        );
        let mut statement = self.db.prepare_cached(&sql)?;
        let mut clips = statement
            .query_map(rusqlite::params_from_iter(values), |row| {
                clip(row, current, ai)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let more = clips.len() > limit as usize;
        clips.truncate(limit as usize);
        Ok(Page { clips, more })
    }
}

const OCR: &str = "ggg_fold(coalesce(ocr,'')||char(10)||coalesce(objects,''))";
const AI: &str = "ggg_fold(coalesce(ai_category,'')||char(10)||coalesce(summary,'')||char(10)||coalesce(keywords,''))";

fn search_term(clause: &mut String, values: &mut Vec<Value>, term: &str, ocr: bool, ai: bool) {
    // FTS narrows the candidates. Verify the actual substring, especially for
    // token boundaries and text containing an embedded NUL.
    clause.push('(');
    let index = if term.len() > 1024 || term.contains('\0') {
        None
    } else if term.chars().count() >= 3 {
        Some(("clip_search", term.replace('"', r#""""#)))
    } else {
        let token = short_tokens(term);
        (!token.is_empty()).then_some(("clip_short", token))
    };
    if let Some((table, needle)) = index {
        let mut columns = String::from("body");
        if ocr {
            columns.push_str(" ocr");
        }
        if ai {
            columns.push_str(" ai");
        }
        let _ = write!(
            clause,
            "e.id IN (SELECT rowid FROM {table} WHERE {table} MATCH ?) AND "
        );
        values.push(format!(r#"{{{columns}}} : "{needle}""#).into());
    }
    clause.push_str("(instr(e.search,?)>0");
    values.push(term.to_owned().into());
    if ocr {
        let _ = write!(
            clause,
            " OR ((ocr IS NOT NULL OR objects IS NOT NULL) AND instr({OCR},?)>0)"
        );
        values.push(term.to_owned().into());
    }
    if ai {
        let _ = write!(
            clause,
            " OR ((ai_category IS NOT NULL OR summary IS NOT NULL OR keywords IS NOT NULL) AND instr({AI},?)>0)"
        );
        values.push(term.to_owned().into());
    }
    clause.push_str("))");
}

fn ideograph(c: char) -> bool {
    matches!(c as u32,0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x323af)
}

fn short_tokens(text: &str) -> String {
    let mut out = String::new();
    let mut previous = None;
    for c in text.chars() {
        if ideograph(c) {
            if let Some(p) = previous {
                if !out.is_empty() {
                    out.push(' ');
                }
                let _ = write!(out, "c{:x}", ((p as u64) << 21) | c as u64);
            }
            previous = Some(c);
        } else {
            previous = None;
        }
    }
    out
}

pub(super) fn remove_index(db: &Connection, id: i64) -> Result<()> {
    db.prepare_cached("DELETE FROM clip_search WHERE rowid=?")?
        .execute([id])?;
    db.prepare_cached("DELETE FROM clip_short WHERE rowid=?")?
        .execute([id])?;
    Ok(())
}

pub(super) fn reindex(db: &Connection, id: i64) -> Result<()> {
    remove_index(db, id)?;
    insert_index(db, id)
}

// Fresh AUTOINCREMENT IDs cannot have stale FTS entries.
pub(super) fn insert_index(db: &Connection, id: i64) -> Result<()> {
    db.prepare_cached(
        "UPDATE clips SET search=ggg_fold(kind||char(10)||CASE kind
           WHEN 'text' THEN '文本' WHEN 'link' THEN '链接' WHEN 'color' THEN '颜色'
           WHEN 'html' THEN '富文本' WHEN 'image' THEN '图片' WHEN 'file' THEN '文件' ELSE '' END
           ||char(10)||coalesce(title,'')||char(10)||preview||char(10)||text)
         WHERE id=?",
    )?
    .execute([id])?;
    let sql = format!("SELECT search,{OCR},{AI} FROM clips WHERE id=?");
    let mut stmt = db.prepare_cached(&sql)?;
    let mut rows = stmt.query([id])?;
    if let Some(row) = rows.next()? {
        let body = row.get_ref(0)?.as_str()?;
        let ocr = row.get_ref(1)?.as_str()?;
        let ai = row.get_ref(2)?.as_str()?;
        db.prepare_cached("INSERT INTO clip_search(rowid,body,ocr,ai) VALUES(?,?,?,?)")?
            .execute(params![
                id,
                body.replace('\0', " "),
                ocr.replace('\0', " "),
                ai.replace('\0', " ")
            ])?;
        let tokens = [short_tokens(body), short_tokens(ocr), short_tokens(ai)];
        if tokens.iter().any(|t| !t.is_empty()) {
            db.prepare_cached("INSERT INTO clip_short(rowid,body,ocr,ai) VALUES(?,?,?,?)")?
                .execute(params![id, tokens[0], tokens[1], tokens[2]])?;
        }
    }
    Ok(())
}

pub(super) fn rebuild(db: &Connection) -> Result<()> {
    let ids = db
        .prepare("SELECT id FROM clips")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        reindex(db, id)?;
    }
    Ok(())
}
