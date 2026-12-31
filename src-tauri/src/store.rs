use crate::model::{
    self, Category, Clip, Detail, Draft, Filter, Kind, PAGE_SIZE, Page, Settings, fold, now,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use unicode_segmentation::UnicodeSegmentation;
use uuid::Uuid;

mod backup;
mod schema;
mod search;
#[cfg(test)]
mod tests;

use search::{reindex, remove_index};

const APP_ID: i64 = 0x47474342;
const LEGACY_ID: i64 = 0x4950424B;
const BACKUP_VERSION: i64 = 1;

// Small, transient fingerprint for a desktop window. Re-check the displayed
// entry on edits/append/deletion without fetching all text and image bytes.
#[derive(PartialEq, Eq)]
pub(crate) struct PinRevision {
    hash: String,
    original: String,
    pinned: bool,
    captured: i64,
    ai_category: String,
    source_id: Option<String>,
    title: Option<String>,
    source: Option<String>,
    kind: String,
}

impl PinRevision {
    pub fn current(&self, id: i64, current: &str) -> bool {
        current == self.hash || current == self.original || current == format!("id:{id}")
    }
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let mut store = Self {
            db: Connection::open(path)?,
        };
        store.initialize_functions()?;
        schema::install(&mut store.db)?;
        Ok(store)
    }

    // Local lifecycle markers are intentionally excluded from clipboard backups.
    pub(crate) fn local_value(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT value FROM local_state WHERE name=?",
                [name],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub(crate) fn set_local_value(&self, name: &str, value: Option<&str>) -> Result<()> {
        if let Some(value) = value {
            self.db.execute(
                "INSERT OR REPLACE INTO local_state(name, value) VALUES(?,?)",
                [name, value],
            )?;
        } else {
            self.db
                .execute("DELETE FROM local_state WHERE name=?", [name])?;
        }
        Ok(())
    }

    pub fn settings(&self) -> Result<Settings> {
        let json: Option<String> = self
            .db
            .query_row("SELECT settings FROM preferences WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let settings: Settings = json
            .map(|json| serde_json::from_str(&json))
            .transpose()?
            .unwrap_or_default();
        #[cfg(target_os = "windows")]
        let settings = {
            let mut prefs = settings;
            // Older releases wrote "eng" even when Tesseract was unavailable.
            // Keep opt-outs and custom languages. After the next save an
            // explicit English-only selection must survive every restart.
            if !prefs.bundled_ocr_defaults && prefs.ocr_language == "eng" {
                prefs.ocr_language = Settings::default().ocr_language;
            }
            prefs.bundled_ocr_defaults = true;
            prefs
        };
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let changed = self.settings()?.retention_days != settings.retention_days;
        self.db.execute(
            "INSERT INTO preferences(id,settings,retention_set) VALUES(1,?,?)
             ON CONFLICT(id) DO UPDATE SET settings=excluded.settings,retention_set=max(retention_set,excluded.retention_set)",
            params![serde_json::to_string(settings)?,changed])?;
        Ok(())
    }

    pub fn capture(&mut self, draft: &Draft, source: Option<&str>) -> Result<i64> {
        self.capture_with(draft, source, None, None)
    }

    pub fn capture_with(
        &mut self,
        draft: &Draft,
        source: Option<&str>,
        source_id: Option<&str>,
        share_path: Option<&str>,
    ) -> Result<i64> {
        let hash = draft.hash();
        let source_id = source_id.or(source).filter(|name| !name.is_empty());
        let share_path = valid_share_path(draft.kind.name(), share_path);
        let tx = self.db.transaction()?;
        let image_hash = if let Some(image) = &draft.image {
            tx.execute(
                "INSERT OR IGNORE INTO images(hash,png,format) VALUES(?,?,?)",
                params![hash, image.data, model::Image::type_id(&image.data)],
            )?;
            Some(&hash)
        } else {
            None
        };
        let id=tx.prepare_cached(
            "INSERT INTO clips(category,hash,content_hash,kind,text,html,rtf,preview,captured,source,source_id,image_hash,share_path)
             VALUES(0,?1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(category,hash) DO UPDATE SET
               captured=max(captured,excluded.captured),text=excluded.text,preview=excluded.preview,
               kind=CASE WHEN excluded.html IS NULL AND excluded.rtf IS NULL AND (html IS NOT NULL OR rtf IS NOT NULL)
                    THEN kind ELSE excluded.kind END,
               html=coalesce(excluded.html,html),rtf=coalesce(excluded.rtf,rtf),
               source=CASE WHEN excluded.captured>=captured THEN excluded.source ELSE source END,
               source_id=CASE WHEN excluded.captured>=captured THEN excluded.source_id ELSE source_id END,
               share_path=coalesce(excluded.share_path,share_path)
             RETURNING id")?.query_row(
            params![hash,draft.kind.name(),draft.text,draft.html,draft.rtf,draft.preview(),now(),source.or(source_id),source_id,image_hash,share_path],
            |row|row.get(0))?;
        index_new_content(&tx, id)?;
        tx.commit()?;
        Ok(id)
    }

    #[cfg(test)]
    pub fn append(&mut self, entry: Option<i64>, text: &str, source: Option<&str>) -> Result<i64> {
        self.append_with(entry, text, source, None)
    }

    pub fn append_with(
        &mut self,
        entry: Option<i64>,
        text: &str,
        source: Option<&str>,
        source_id: Option<&str>,
    ) -> Result<i64> {
        let source_id = source_id.or(source);
        let text = text.trim();
        ensure!(!text.is_empty(), "追加内容不能为空");
        let tx = self.db.transaction()?;
        let previous=tx.query_row("SELECT id,text,source_id FROM clips WHERE id=? AND category=0 AND kind='text' AND hash LIKE 'append:%'",
            [entry],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?))).optional()?;
        let combined = previous.as_ref().map_or_else(
            || text.to_owned(),
            |(_, previous, _)| format!("{}\n{}", previous.trim_matches(['\r', '\n']), text),
        );
        let mut draft = Draft::plain(combined)?;
        draft.kind = Kind::Text;
        let hash = backup::append_key(&Uuid::new_v4().to_string());
        let id = if let Some((id, _, previous_source)) = previous {
            let same = previous_source.as_deref() == source_id;
            tx.execute(
                "UPDATE clips SET hash=?,content_hash=?,text=?,preview=?,captured=?,source=?,source_id=?,
                 ai_category=NULL,summary=NULL,keywords=NULL WHERE id=?",
                params![hash,draft.hash(),draft.text,draft.preview(),now(),source.or(source_id).filter(|_|same),source_id.filter(|_|same),id])?;
            id
        } else {
            tx.query_row(
                "INSERT INTO clips(category,hash,content_hash,kind,text,title,preview,captured,source,source_id)
                 VALUES(0,?,?,'text',?,'追加复制',?,?,?,?) RETURNING id",
                params![hash,draft.hash(),draft.text,draft.preview(),now(),source.or(source_id),source_id],|r|r.get(0))?
        };
        index_new_content(&tx, id)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn categories(&self) -> Result<Vec<Category>> {
        Ok(self
            .db
            .prepare("SELECT id,name,color,icon FROM categories ORDER BY id")?
            .query_map([], |row| {
                Ok(Category {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    color: row.get(2)?,
                    icon: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn category(&self, id: Option<i64>, name: &str, color: &str, icon: &str) -> Result<i64> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.graphemes(true).count() <= 40,
            "分类名称应为 1 至 40 字"
        );
        let color = model::color_value(color).context("无效的分类颜色")?;
        ensure!(valid_icon(icon), "无效的分类图标");
        if let Some(id) = id {
            ensure!(id > 0, "历史分类不能编辑");
            ensure!(self.db.execute(
                "UPDATE categories SET icon=CASE WHEN ?1='auto' AND name=?2 AND icon LIKE 'suggested:%' THEN icon
                    WHEN name<>?2 AND ?1 LIKE 'suggested:%' THEN 'auto' ELSE ?1 END, name=?2,color=?3 WHERE id=?4",
                params![icon,name,color,id])?>0,"找不到分类");
            return Ok(id);
        }
        Ok(self.db.query_row(
            "INSERT INTO categories(name,color,icon,uuid) VALUES(?,?,?,?) RETURNING id",
            params![name, color, icon, Uuid::new_v4().to_string()],
            |r| r.get(0),
        )?)
    }

    pub fn suggest_icon(&self, id: i64, name: &str, symbol: &str) -> Result<bool> {
        ensure!(
            valid_icon(symbol) && symbol != "auto" && !symbol.starts_with("suggested:"),
            "无效的分类图标"
        );
        Ok(self.db.execute(
            "UPDATE categories SET icon='suggested:'||?3 WHERE id=?1 AND name=?2 AND icon='auto' AND id>0",
            params![id,name,symbol])?>0)
    }

    pub fn delete_category(&mut self, id: i64) -> Result<()> {
        ensure!(id > 0, "历史分类不能删除");
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM clip_search WHERE rowid IN (SELECT id FROM clips WHERE category=?)",
            [id],
        )?;
        tx.execute(
            "DELETE FROM clip_short WHERE rowid IN (SELECT id FROM clips WHERE category=?)",
            [id],
        )?;
        tx.execute("DELETE FROM categories WHERE id=?", [id])?;
        remove_unused_images(&tx)?;
        tx.commit()?;
        Ok(())
    }

    // The inserted row identifies a new copy. None means the destination
    // already contains this hash and its existing copy is unchanged.
    pub fn save_to(&mut self, id: i64, category: i64) -> Result<Option<i64>> {
        ensure!(category > 0, "请选择自定义分类");
        let tx = self.db.transaction()?;
        let source: i64 = tx
            .query_row("SELECT category FROM clips WHERE id=?", [id], |r| r.get(0))
            .context("找不到片段")?;
        ensure!(source != category, "片段已在此分类");
        let inserted = Self::copy_into(&tx, id, category)?;
        tx.commit()?;
        Ok(inserted)
    }

    fn copy_into(tx: &Connection, id: i64, category: i64) -> Result<Option<i64>> {
        let inserted=tx.query_row(
            "INSERT INTO clips(category,hash,content_hash,kind,text,html,rtf,title,preview,captured,source,source_id,
                image_hash,ocr,objects,ai_category,summary,keywords,share_path,position)
             SELECT ?1,hash,content_hash,kind,text,html,rtf,title,preview,?2,source,source_id,image_hash,ocr,objects,
                ai_category,summary,keywords,share_path,(SELECT coalesce(min(position)-1,0) FROM clips WHERE category=?1)
             FROM clips WHERE id=?3 ON CONFLICT(category,hash) DO NOTHING RETURNING id",
             params![category,now(),id],|r|r.get(0)).optional()?;
        if let Some(id) = inserted {
            search::insert_index(tx, id)?;
        }
        Ok(inserted)
    }

    pub fn existing_selection(&self, ids: &[i64]) -> Result<Vec<i64>> {
        let mut query = self.db.prepare_cached("SELECT 1 FROM clips WHERE id=?")?;
        let mut existing = vec![];
        for &id in ids {
            if query.exists([id])? {
                existing.push(id);
            }
        }
        Ok(existing)
    }

    // A context menu can span history and several categories. Commit one
    // transaction so a missing card never leaves a partially applied change.
    pub fn selection_action(
        &mut self,
        ids: &[i64],
        action: &str,
        category: Option<i64>,
    ) -> Result<usize> {
        crate::selection::validate(ids)?;
        let tx = self.db.transaction()?;
        let mut changed = 0;
        // New category/pinned items sort first. Insert in reverse click order.
        for &id in ids.iter().rev() {
            let source: i64 = tx
                .query_row("SELECT category FROM clips WHERE id=?", [id], |r| r.get(0))
                .context("找不到片段")?;
            changed += match action {
                "category" => {
                    let destination = category.filter(|v| *v > 0).context("请选择自定义分类")?;
                    usize::from(destination != source && Self::copy_into(&tx, id, destination)?.is_some())
                }
                "pin" => tx.execute("UPDATE clips AS c SET pinned=1,pin_order=(
                  SELECT coalesce(max(pin_order),0)+1 FROM clips WHERE category=c.category AND pinned=1
                  ) WHERE id=? AND pinned=0", [id])?,
                "unpin" => tx.execute("UPDATE clips SET pinned=0,pin_order=NULL WHERE id=? AND pinned=1", [id])?,
                "delete" => {
                    remove_index(&tx, id)?;
                    tx.execute("DELETE FROM clips WHERE id=?", [id])?
                }
                _ => bail!("无效的片段操作"),
            };
        }
        if action == "delete" {
            remove_unused_images(&tx)?;
        }
        tx.commit()?;
        Ok(changed)
    }

    pub fn delete(&mut self, id: i64) -> Result<()> {
        let tx = self.db.transaction()?;
        remove_index(&tx, id)?;
        tx.execute("DELETE FROM clips WHERE id=?", [id])?;
        remove_unused_images(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn prune(&mut self, days: u32) -> Result<()> {
        if days == 0 {
            return Ok(());
        }
        let cutoff = now() - i64::from(days) * 86_400_000;
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM clip_search WHERE rowid IN (SELECT id FROM clips WHERE category=0 AND pinned=0 AND captured<?)",[cutoff])?;
        tx.execute("DELETE FROM clip_short WHERE rowid IN (SELECT id FROM clips WHERE category=0 AND pinned=0 AND captured<?)",[cutoff])?;
        if tx.execute(
            "DELETE FROM clips WHERE category=0 AND pinned=0 AND captured<?",
            [cutoff],
        )? > 0
        {
            remove_unused_images(&tx)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn pin_revision(&self, id: i64) -> Result<Option<PinRevision>> {
        Ok(self
            .db
            .prepare_cached("SELECT content_hash,title,source,kind,hash,pinned,captured,coalesce(ai_category,''),source_id FROM clips WHERE id=?")?
            .query_row([id], |row| {
                Ok(PinRevision {
                    hash: row.get(0)?,
                    title: row.get(1)?,
                    source: row.get(2)?,
                    kind: row.get(3)?,
                    original: row.get(4)?,
                    pinned: row.get(5)?,
                    captured: row.get(6)?,
                    ai_category: row.get(7)?,
                    source_id: row.get(8)?,
                })
            })
            .optional()?)
    }

    pub fn pin(&self, id: i64) -> Result<()> {
        ensure!(self.db.execute(
            "UPDATE clips AS c SET pinned=NOT pinned,pin_order=CASE WHEN pinned=0 THEN
               (SELECT coalesce(max(pin_order),0)+1 FROM clips WHERE category=c.category AND pinned=1) END
             WHERE id=?",[id])?>0,"找不到片段");
        Ok(())
    }

    pub fn used(&self, id: i64) -> Result<()> {
        self.db.execute(
            "UPDATE clips SET used=max(coalesce(used,?1),?1) WHERE id=?2 AND category=0",
            params![now(), id],
        )?;
        Ok(())
    }

    pub fn rename(&mut self, id: i64, title: &str) -> Result<()> {
        let title: String = title.trim().graphemes(true).take(120).collect();
        let tx = self.db.transaction()?;
        ensure!(
            tx.execute(
                "UPDATE clips SET title=nullif(?,'') WHERE id=?",
                params![title, id]
            )? > 0,
            "找不到片段"
        );
        reindex(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    pub fn edit(&mut self, id: i64, text: String) -> Result<i64> {
        let draft = Draft::plain(text)?;
        let tx = self.db.transaction()?;
        let (category, kind, unchanged): (i64, String, bool) = tx
            .query_row(
                "SELECT category,kind,text=? FROM clips WHERE id=?",
                params![draft.text, id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .context("找不到片段")?;
        ensure!(
            matches!(kind.as_str(), "text" | "link" | "color" | "html"),
            "此片段类型不能编辑"
        );
        if unchanged {
            return Ok(id);
        }
        let hash = draft.hash();
        let duplicate = tx
            .query_row(
                "SELECT id FROM clips WHERE category=? AND hash=? AND id<>?",
                params![category, hash, id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        let kept = if let Some(other) = duplicate {
            tx.execute(
                "UPDATE clips AS target SET
                    title=coalesce(target.title,old.title),
                    pinned=max(target.pinned,old.pinned),
                    pin_order=CASE WHEN target.pinned OR old.pinned
                        THEN max(coalesce(target.pin_order,0),coalesce(old.pin_order,0)) END,
                    captured=CASE WHEN target.category=0 THEN max(target.captured,?) ELSE target.captured END
                 FROM clips AS old WHERE old.id=? AND target.id=?",
                params![now(),id,other])?;
            remove_index(&tx, id)?;
            tx.execute("DELETE FROM clips WHERE id=?", [id])?;
            reindex(&tx, other)?;
            other
        } else {
            tx.execute(
                "UPDATE clips SET hash=?1,content_hash=?1,kind=?2,text=?3,html=NULL,rtf=NULL,
                preview=?4,ai_category=NULL,summary=NULL,keywords=NULL,share_path=NULL WHERE id=?5",
                params![hash, draft.kind.name(), draft.text, draft.preview(), id],
            )?;
            index_new_content(&tx, id)?;
            id
        };
        tx.commit()?;
        Ok(kept)
    }

    #[cfg(test)]
    pub fn hash(&self, id: i64) -> Result<String> {
        Ok(self
            .db
            .query_row("SELECT hash FROM clips WHERE id=?", [id], |r| r.get(0))?)
    }

    pub fn image_bytes(&self, id: i64) -> Result<Vec<u8>> {
        // Keep the original encoded payload in the existing BLOB column. Never
        // copy a very large imported image into the UI process just to reject it.
        self.db
            .query_row(
                "SELECT png FROM images JOIN clips ON clips.image_hash=images.hash
             WHERE clips.id=? AND length(png)<=?",
                params![id, model::MAX_IMAGE],
                |r| r.get(0),
            )
            .context("图片不存在或超过读取上限")
    }

    pub fn image(&self, id: i64) -> Result<Vec<u8>> {
        let data = self.image_bytes(id)?;
        if model::Image::type_id(&data) == "public.png" {
            Ok(data)
        } else {
            Ok(crate::clipboard::decode_image(&data)?.data)
        }
    }

    pub fn image_job(&self) -> Result<Option<(i64, String)>> {
        Ok(self
            .db
            .query_row(
                "SELECT id,hash FROM clips WHERE image_hash IS NOT NULL
            AND (ocr IS NULL OR objects IS NULL) ORDER BY captured DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn needs_ai(&self, id: i64, hash: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM clips WHERE id=? AND hash=? AND summary IS NULL)",
            params![id, hash],
            |r| r.get(0),
        )?)
    }

    pub fn ai_job(&self, include_images: bool) -> Result<Option<(i64, String)>> {
        Ok(self.db.query_row("SELECT id,hash FROM clips WHERE summary IS NULL AND
            (kind!='image' OR ? OR length(ocr)>0 OR length(objects)>0) ORDER BY captured DESC,id DESC LIMIT 1",
            [include_images],|row|Ok((row.get(0)?,row.get(1)?))).optional()?)
    }

    pub fn index_progress(&self) -> Result<(u64, u64, u64, u64)> {
        Ok(self
            .db
            .prepare_cached("SELECT recognized,images,analyzed,total FROM clip_progress")?
            .query_row([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?)
    }

    pub fn image_objects(&self, hash: &str) -> Result<String> {
        Ok(self.db.query_row(
            "SELECT coalesce(max(objects),'') FROM clips WHERE hash=?",
            [hash],
            |r| r.get(0),
        )?)
    }

    pub fn set_image_index(&mut self, hash: &str, ocr: &str, objects: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        let ids = tx
            .prepare("UPDATE clips SET ocr=?,objects=? WHERE hash=? RETURNING id")?
            .query_map(params![ocr, objects, hash], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            reindex(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }

    #[cfg(test)]
    pub fn set_ocr(&mut self, hash: &str, ocr: &str) -> Result<()> {
        self.set_image_index(hash, ocr, "")
    }

    pub fn set_ai(
        &mut self,
        hash: &str,
        category: &str,
        summary: &str,
        keywords: &str,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        // Different append sessions own distinct identities but can share analysis.
        let ids=tx.prepare("UPDATE clips SET ai_category=?,summary=?,keywords=?
              WHERE (content_hash,kind) IN (SELECT content_hash,kind FROM clips WHERE hash=?) RETURNING id")?
            .query_map(params![category,summary,keywords,hash],|r|r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            reindex(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn reset_ai(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        let ids=tx.prepare("UPDATE clips SET ai_category=NULL,summary=NULL,keywords=NULL
            WHERE summary IS NOT NULL OR ai_category IS NOT NULL OR keywords IS NOT NULL RETURNING id")?
            .query_map([],|r|r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            reindex(&tx, id)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn save_share(&self, id: &str, data: &str) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO shares VALUES(?,?)",
            params![id, data],
        )?;
        Ok(())
    }

    pub fn share_history(&self) -> Result<Vec<String>> {
        Ok(self
            .db
            .prepare("SELECT data FROM shares")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn remove_share(&self, id: &str) -> Result<()> {
        self.db.execute("DELETE FROM shares WHERE id=?", [id])?;
        Ok(())
    }
}

fn valid_icon(icon: &str) -> bool {
    icon == "auto"
        || matches!(
            icon.strip_prefix("suggested:").unwrap_or(icon),
            "folder"
                | "lock"
                | "shield"
                | "checklist"
                | "calendar"
                | "link"
                | "terminal"
                | "photo"
                | "envelope"
                | "briefcase"
                | "paintpalette"
                | "star"
                | "doc.text"
                | "chart.bar"
                | "music.note"
                | "code"
                | "bookmark"
                | "heart"
        )
}

fn valid_share_path<'a>(kind: &str, path: Option<&'a str>) -> Option<&'a str> {
    path.filter(|p| {
        kind == "link"
            && !p.contains('\0')
            && (Path::new(p).is_absolute()
                || p.starts_with('/')
                || (p.as_bytes().get(1) == Some(&b':') && p.as_bytes().get(2) == Some(&b'\\')))
    })
}

fn stored_text(
    kind: &str,
    text: String,
    html: Option<String>,
    rtf: Option<String>,
) -> Result<Draft> {
    let kind = match kind {
        "file" => Kind::File,
        "link" => Kind::Link,
        "html" => Kind::Html,
        "text" => Kind::Text,
        "color" => Kind::Color,
        _ => bail!("不支持的片段类型"),
    };
    Ok(Draft {
        kind,
        text,
        html,
        rtf,
        image: None,
    })
}

fn index_new_content(db: &Connection, id: i64) -> Result<()> {
    reuse_analysis(db, id)?;
    reindex(db, id)
}

fn reuse_analysis(db: &Connection, id: i64) -> Result<()> {
    // Most new captures have no existing analysis. Avoid rewriting the row
    // and running update triggers when there is nothing to copy.
    db.prepare_cached(
        "UPDATE clips AS e SET (ai_category,summary,keywords)=(
            SELECT ai_category,summary,keywords FROM clips c WHERE c.content_hash=e.content_hash
            AND c.kind=e.kind AND c.summary IS NOT NULL LIMIT 1)
        WHERE e.id=? AND e.summary IS NULL AND EXISTS (
            SELECT 1 FROM clips c WHERE c.content_hash=e.content_hash
            AND c.kind=e.kind AND c.summary IS NOT NULL)",
    )?
    .execute([id])?;
    db.prepare_cached("UPDATE clips AS e SET (ocr,objects)=(
            SELECT ocr,objects FROM clips c WHERE c.image_hash=e.image_hash AND c.ocr IS NOT NULL LIMIT 1)
        WHERE e.id=? AND e.kind='image' AND e.ocr IS NULL AND EXISTS (
            SELECT 1 FROM clips c WHERE c.image_hash=e.image_hash AND c.ocr IS NOT NULL)")?
        .execute([id])?;
    Ok(())
}

fn remove_unused_images(db: &Connection) -> Result<()> {
    db.execute(
        "DELETE FROM images WHERE NOT EXISTS(SELECT 1 FROM clips WHERE image_hash=images.hash)",
        [],
    )?;
    Ok(())
}
