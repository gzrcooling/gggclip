use super::*;
use rusqlite::{OpenFlags, functions::FunctionFlags};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;
mod windows;
mod windows_merge;

const NATIVE: &str = "gggclipbackup";
const PREVIOUS: &str = "gggclipboardbackup";
const LEGACY: &str = "pastedepotbackup";
const WINDOWS: &str = "pastedepotwinbackup";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Native,
    PasteDepot,
    Windows,
}

// Swift re-exports only its own columns. Carry independent append identities
// in the standard 64-digit hash, including when upgrading a legacy local UUID.
pub(super) fn append_key(value: &str) -> String {
    let id = value.strip_prefix("append:").unwrap_or(value);
    if id.len() == 64 && id.bytes().all(|ch| ch.is_ascii_hexdigit()) {
        return format!("append:{id}");
    }
    format!(
        "append:{:x}",
        Sha256::digest(format!("ipaste:append\0{id}"))
    )
}

impl Store {
    fn check_path(&self, path: &Path) -> Result<()> {
        if let Some(live) = self.db.path() {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let db = format!("{live}{suffix}");
                ensure!(
                    path != Path::new(&db)
                        && !(path.exists()
                            && Path::new(&db).exists()
                            && same_file::is_same_file(path, &db)?),
                    "请选择历史数据库和日志以外的文件"
                );
            }
        }
        Ok(())
    }

    pub fn export(&self, path: &Path) -> Result<()> {
        let extension = extension(path);
        let legacy = extension == LEGACY;
        ensure!(
            legacy || extension == NATIVE,
            "请选择 .gggclipbackup 或 .pastedepotbackup 文件"
        );
        self.check_path(path)?;
        let directory = path.parent().context("请选择有效的备份目录")?;
        // Build a clean snapshot from a read transaction. Copy only allowlisted
        // fields so neither indexes, model data, shares nor credentials reach disk.
        let stage = tempfile::NamedTempFile::new_in(directory)?;
        let mut out = Connection::open(stage.path())?;
        out.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA journal_mode=DELETE;")?;
        let live = self.db.path().context("历史数据库路径不可用")?;
        let mut uri =
            url::Url::from_file_path(live).map_err(|_| anyhow::anyhow!("历史数据库路径无效"))?;
        uri.set_query(Some("mode=ro"));
        out.execute("ATTACH DATABASE ? AS src", [uri.as_str()])?;
        let tx = out.transaction()?;
        let days = self.settings()?.retention_days;
        if legacy {
            export_legacy(&tx, days)?;
        } else {
            export_native(&tx, days)?;
        }
        tx.pragma_update(
            Some("main"),
            "application_id",
            if legacy { LEGACY_ID } else { APP_ID },
        )?;
        tx.pragma_update(Some("main"), "user_version", BACKUP_VERSION)?;
        tx.commit()?;
        out.close().map_err(|(_, error)| error)?;
        stage.as_file().sync_all()?;
        self.check_path(path)?;
        stage.persist(path)?;
        Ok(())
    }

    pub fn import(&mut self, path: &Path) -> Result<(usize, usize)> {
        ensure!(path.is_file(), "请选择备份文件");
        self.check_path(path)?;
        let format = match extension(path).as_str() {
            NATIVE | PREVIOUS => Format::Native,
            LEGACY => Format::PasteDepot,
            WINDOWS => Format::Windows,
            _ => bail!("不支持的备份文件扩展名"),
        };
        let mut source = if format == Format::Windows {
            // The Windows reader checks every record before the live transaction.
            windows::read(path)?
        } else {
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?
        };
        source.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
        let backup = source.transaction()?;
        let legacy = format == Format::PasteDepot;
        if format != Format::Windows {
            validate(&backup, legacy)?;
        }
        let tx = self.db.transaction()?;
        let (categories, added) = if format == Format::Windows {
            windows_merge::categories(&tx, &backup)?
        } else {
            merge_categories(&tx, &backup, legacy)?
        };
        let clips = merge_clips(&tx, &backup, &categories, format)?;
        if format != Format::Windows {
            merge_retention(&tx, &backup, legacy)?;
        }
        tx.commit()?;
        Ok((clips, added))
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn export_native(tx: &Connection, days: u32) -> Result<()> {
    tx.execute_batch("
        CREATE TABLE main.categories AS SELECT id,name,color,icon,uuid FROM src.categories;
        CREATE TABLE main.clips AS SELECT id,category,hash,kind,text,html,rtf,title,preview,captured,
            pinned,pin_order,position,source,source_id,share_path,image_hash FROM src.clips;
        CREATE TABLE main.images(hash TEXT PRIMARY KEY,png BLOB NOT NULL,format TEXT);
        INSERT INTO main.images SELECT hash,png,format FROM src.images
            WHERE EXISTS(SELECT 1 FROM src.clips WHERE image_hash=src.images.hash);
        CREATE TABLE main.preferences(id INTEGER PRIMARY KEY,settings TEXT NOT NULL);
        CREATE TABLE main.backup_info(format TEXT NOT NULL);
        INSERT INTO main.backup_info VALUES('gggclip-history-v1');")?;
    tx.execute(
        "INSERT INTO main.preferences VALUES(1,?)",
        [serde_json::json!({"retentionDays":days}).to_string()],
    )?;
    Ok(())
}

fn export_legacy(tx: &Connection, days: u32) -> Result<()> {
    // PasteDepot hashes the original bytes and uses fixed prefixes for files
    // and HTML without a plain-text representation. Keep append sessions distinct.
    let flags = FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS;
    tx.create_scalar_function("legacy_hash", 2, flags, |ctx| {
        let prefix = ctx.get_raw(0).as_str()?;
        let data = ctx.get_raw(1).as_bytes()?;
        let mut hash = Sha256::new();
        hash.update(prefix);
        if !prefix.is_empty() {
            hash.update([0]);
        }
        hash.update(data);
        Ok(format!("{:x}", hash.finalize()))
    })?;
    tx.execute_batch("
        CREATE TABLE main.categories(id TEXT PRIMARY KEY,name TEXT NOT NULL,color TEXT NOT NULL,
            position INTEGER NOT NULL,icon_choice TEXT);
        INSERT INTO main.categories SELECT uuid,name,color,id,
            CASE WHEN icon='auto' THEN NULL WHEN icon LIKE 'suggested:%' THEN icon
            ELSE 'manual:'||CASE icon WHEN 'code' THEN 'terminal' WHEN 'bookmark' THEN 'link'
            WHEN 'heart' THEN 'star' ELSE icon END END FROM src.categories WHERE id<>0;
        CREATE TABLE main.entries(id TEXT PRIMARY KEY, category_id TEXT,kind TEXT NOT NULL,hash TEXT NOT NULL,
            title TEXT,preview TEXT NOT NULL,text TEXT NOT NULL,html TEXT,captured_at REAL NOT NULL,
            pinned INTEGER NOT NULL,pin_order INTEGER,position INTEGER NOT NULL,search_text TEXT NOT NULL,
            source_bundle_id TEXT,source_app_name TEXT,lan_share_path TEXT,ggg_key TEXT,ggg_rtf TEXT);
        CREATE TABLE main.images(hash TEXT PRIMARY KEY,type TEXT NOT NULL,data BLOB NOT NULL);
        CREATE TABLE main.settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
        CREATE TEMP TABLE image_keys(old TEXT PRIMARY KEY,new TEXT NOT NULL);
        INSERT INTO image_keys SELECT hash,legacy_hash('',png) FROM src.images
            WHERE EXISTS(SELECT 1 FROM src.clips WHERE image_hash=src.images.hash);
        INSERT OR IGNORE INTO main.images
            SELECT k.new,coalesce(i.format,'public.png'),i.png FROM src.images i JOIN image_keys k ON k.old=i.hash;
        INSERT INTO main.entries
            SELECT lower(hex(randomblob(16))),CASE WHEN c.id<>0 THEN c.uuid END,e.kind,
                CASE WHEN e.kind='image' THEN k.new
                     WHEN e.kind='file' THEN legacy_hash('ipaste:file-reference',e.text)
                     WHEN e.hash LIKE 'append:%' THEN substr(e.hash,8)
                     WHEN e.hash LIKE 'variant:%' THEN legacy_hash('ipaste:append',e.hash)
                     WHEN e.kind='html' AND trim(e.text)='' THEN legacy_hash('ipaste:html',coalesce(e.html,e.rtf,''))
                     ELSE e.content_hash END,
                e.title,e.preview,CASE WHEN e.kind='image' THEN '' ELSE e.text END,e.html,
                e.captured/1000.0,e.pinned,e.pin_order,e.position,e.search,e.source_id,e.source,
                e.share_path,e.hash,e.rtf
            FROM src.clips e JOIN src.categories c ON c.id=e.category LEFT JOIN image_keys k ON k.old=e.image_hash;")?;
    let value = if days == 0 {
        i64::MAX.to_string()
    } else {
        days.to_string()
    };
    tx.execute(
        "INSERT INTO main.settings VALUES('retention_days',?)",
        [value],
    )?;
    Ok(())
}

fn validate(backup: &Connection, legacy: bool) -> Result<()> {
    let app: i64 = backup.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i64 = backup.pragma_query_value(None, "user_version", |r| r.get(0))?;
    ensure!(
        version == BACKUP_VERSION && app == if legacy { LEGACY_ID } else { APP_ID },
        "备份格式或版本不受支持"
    );
    let tables = backup
        .prepare("SELECT name FROM pragma_table_list WHERE schema='main' AND type='table'")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    let required = if legacy {
        ["categories", "entries", "images", "settings"]
    } else {
        ["categories", "clips", "images", "preferences"]
    };
    ensure!(
        required.iter().all(|t| tables.contains(*t)),
        "备份缺少必要的数据表"
    );
    let check: String = backup.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    ensure!(check == "ok", "备份完整性检查未通过");
    if !legacy && tables.contains("backup_info") {
        let format: String =
            backup.query_row("SELECT format FROM backup_info", [], |r| r.get(0))?;
        ensure!(format == "gggclip-history-v1", "备份标识无效");
    }
    Ok(())
}

fn columns(db: &Connection, table: &str) -> Result<HashSet<String>> {
    Ok(db
        .prepare("SELECT name FROM pragma_table_info(?)")?
        .query_map([table], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn optional(names: &HashSet<String>, column: &'static str, fallback: &'static str) -> &'static str {
    if names.contains(column) {
        column
    } else {
        fallback
    }
}

pub(super) fn old_category_id(id: i64, name: &str) -> String {
    // v1/v2 had no portable ID. A deterministic fallback makes importing the
    // same old file idempotent even after the local category has been renamed.
    format!("ggg-v1-{:x}", Sha256::digest(format!("{id}:{name}")))
}

fn merge_categories(
    db: &Connection,
    backup: &Connection,
    legacy: bool,
) -> Result<(HashMap<String, i64>, usize)> {
    let columns = columns(backup, "categories")?;
    let sql = if legacy {
        format!(
            "SELECT id,name,color,{},id FROM categories ORDER BY position,id",
            optional(&columns, "icon_choice", "NULL")
        )
    } else {
        format!(
            "SELECT cast(id AS TEXT),name,color,icon,{} FROM categories WHERE id<>0 ORDER BY id",
            optional(&columns, "uuid", "NULL")
        )
    };
    let mut categories = HashMap::new();
    let mut added = 0;
    let mut stmt = backup.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let original: String = row.get(0)?;
        let name: String = row.get(1)?;
        let uuid = match row.get::<_, Option<String>>(4)? {
            Some(stable) => stable,
            None => old_category_id(original.parse()?, &name),
        };
        ensure!(!uuid.is_empty() && uuid != "history", "备份的分类标识无效");
        let color =
            model::color_value(row.get_ref(2)?.as_str()?).unwrap_or_else(|| "#3D8B83".into());
        let icon = row.get::<_, Option<String>>(3)?.unwrap_or_default();
        let icon = icon.strip_prefix("manual:").unwrap_or(&icon);
        let icon = if valid_icon(icon) { icon } else { "auto" };
        added += db.execute(
            "INSERT INTO categories(name,color,icon,uuid) VALUES(?,?,?,?)
            ON CONFLICT(uuid) DO NOTHING",
            params![name, color, icon, uuid],
        )?;
        let id = db.query_row("SELECT id FROM categories WHERE uuid=?", [uuid], |r| {
            r.get(0)
        })?;
        ensure!(
            categories.insert(original, id).is_none(),
            "备份存在重复分类标识"
        );
    }
    Ok((categories, added))
}

fn merge_clips(
    db: &Connection,
    backup: &Connection,
    categories: &HashMap<String, i64>,
    format: Format,
) -> Result<usize> {
    let legacy = format == Format::PasteDepot;
    let names = columns(backup, if legacy { "entries" } else { "clips" })?;
    let old_native = format == Format::Native && !names.contains("source_id");
    let col = |name| optional(&names, name, "NULL");
    let sql = if format == Format::Windows {
        windows_merge::CLIPS.to_owned()
    } else if legacy {
        format!(
            "SELECT category_id,kind,text,{},{},{},round(captured_at*1000),pinned,{},{},
            {},hash,hash,{},{},{},{} FROM entries",
            col("html"),
            col("ggg_rtf"),
            col("title"),
            col("source_app_name"),
            col("source_bundle_id"),
            col("lan_share_path"),
            col("pin_order"),
            optional(&names, "position", "0"),
            col("preview"),
            col("ggg_key")
        )
    } else {
        let order = if old_native {
            "(html IS NOT NULL OR rtf IS NOT NULL) DESC,captured DESC,id DESC"
        } else {
            "id"
        };
        format!("SELECT CASE WHEN category<>0 THEN cast(category AS TEXT) END,kind,text,html,rtf,title,captured,
            pinned,source,{}, {},hash,image_hash,{},{},preview,hash FROM clips ORDER BY {order}",
            col("source_id"),col("share_path"),col("pin_order"),optional(&names,"position","0"))
    };
    let image_cols = columns(backup, "images")?;
    let image_sql = if format == Format::Windows {
        "SELECT image,'public.png' FROM clips WHERE digest=? AND kind='image'".to_owned()
    } else if legacy {
        format!(
            "SELECT data,{} FROM images WHERE hash=?",
            optional(&image_cols, "type", "NULL")
        )
    } else {
        format!(
            "SELECT png,{} FROM images WHERE hash=?",
            optional(&image_cols, "format", "NULL")
        )
    };
    let mut insert = db.prepare(
        "INSERT INTO clips(category,hash,content_hash,kind,text,html,rtf,title,preview,captured,pinned,source,
                 source_id,share_path,image_hash,pin_order,position)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(category,hash) DO NOTHING RETURNING id",
    )?;
    let mut images = HashMap::<String, String>::new();
    let mut old_content = HashSet::new();
    let mut added = 0;
    let mut stmt = backup.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let category = row
            .get::<_, Option<String>>(0)?
            .map(|id| {
                categories
                    .get(&id)
                    .copied()
                    .context("找不到备份片段所属分类")
            })
            .transpose()?
            .unwrap_or(0);
        let kind = row.get_ref(1)?.as_str()?;
        let raw_hash = row.get_ref(11)?.as_str()?;
        let mut text: String = row.get(2)?;
        let (content, preview, image_hash) = if kind == "image" {
            let Some(key) = row.get::<_, Option<String>>(12)? else {
                continue;
            };
            let image = if let Some(existing) = images.get(&key) {
                existing.clone()
            } else {
                let mut image = backup.prepare_cached(&image_sql)?;
                let mut blobs = image.query([&key])?;
                // Orphaned media in an old backup must not prevent recovery of other entries.
                let Some(blob) = blobs.next()? else {
                    continue;
                };
                let bytes = blob.get_ref(0)?.as_blob()?;
                let format = blob
                    .get::<_, Option<String>>(1)?
                    .unwrap_or_else(|| model::Image::type_id(bytes).into());
                let mut hash = Sha256::new();
                hash.update(b"image\0");
                hash.update(bytes);
                let hash = format!("{:x}", hash.finalize());
                db.execute(
                    "INSERT OR IGNORE INTO images(hash,png,format) VALUES(?,?,?)",
                    params![hash, bytes, format],
                )?;
                images.insert(key, hash.clone());
                hash
            };
            let preview = row
                .get::<_, Option<String>>(15)?
                .unwrap_or_else(|| text.clone());
            if text.is_empty() {
                text = preview.clone();
            }
            (image.clone(), preview, Some(image))
        } else {
            let draft = stored_text(kind, text, row.get(3)?, row.get(4)?)?;
            let digest = draft.hash();
            let preview = if kind == "file" && format == Format::Windows {
                windows_merge::file_name(&draft.text).to_owned()
            } else {
                draft.preview()
            };
            text = draft.text;
            (digest, preview, None)
        };
        let saved = row.get::<_, Option<String>>(16)?;
        let hash = match saved.as_deref() {
            Some(key) if kind == "text" && key.starts_with("append:") => append_key(key),
            Some(key) if key.starts_with("variant:") => key.to_owned(),
            _ if legacy && kind == "text" && raw_hash != content => append_key(raw_hash),
            // Pre-v3 backups and Windows (whose digest includes the kind)
            // can hold separate items with identical plain text.
            _ if (old_native
                || (format == Format::Windows && !matches!(kind, "image" | "file")))
                && !old_content.insert((category, content.clone())) =>
            {
                format!("variant:{raw_hash}")
            }
            _ => content.clone(),
        };
        let source: Option<String> = row.get(8)?;
        let source_id: Option<String> = row.get(9)?;
        let link: Option<String> = row.get(10)?;
        let captured = if legacy {
            row.get::<_, f64>(6)? as i64
        } else {
            row.get(6)?
        };
        let id = insert
            .query_row(
                params![
                    category,
                    hash,
                    content,
                    kind,
                    text,
                    row.get_ref(3)?.as_str_or_null()?,
                    row.get_ref(4)?.as_str_or_null()?,
                    row.get_ref(5)?.as_str_or_null()?,
                    preview,
                    captured,
                    row.get::<_, bool>(7)?,
                    source.as_ref().or(source_id.as_ref()),
                    source_id.as_ref().or(source.as_ref()),
                    valid_share_path(kind, link.as_deref()),
                    image_hash,
                    row.get::<_, Option<i64>>(13)?,
                    row.get::<_, i64>(14)?
                ],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = id {
            reuse_analysis(db, id)?;
            search::insert_index(db, id)?;
            added += 1;
        }
    }
    Ok(added)
}

fn merge_retention(db: &Connection, backup: &Connection, legacy: bool) -> Result<()> {
    let local: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM preferences WHERE retention_set=1)",
        [],
        |r| r.get(0),
    )?;
    if local {
        return Ok(());
    }
    let days = if legacy {
        backup
            .query_row(
                "SELECT value FROM settings WHERE key='retention_days'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|s| match s.as_str() {
                "0" | "unlimited" | "9223372036854775807" => Some(0),
                _ => s
                    .parse::<u32>()
                    .ok()
                    .filter(|x| matches!(x, 7 | 14 | 30 | 90)),
            })
    } else {
        backup
            .query_row("SELECT settings FROM preferences WHERE id=1", [], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|json| json["retentionDays"].as_u64())
            .filter(|value| *value <= 3650)
            .map(|value| value as u32)
    };
    if let Some(days) = days {
        db.execute("INSERT INTO preferences(id,settings,retention_set) VALUES(1,json_object('retentionDays',?1),1)
            ON CONFLICT(id) DO UPDATE SET settings=json_set(settings,'$.retentionDays',?1),retention_set=1",[days])?;
    }
    Ok(())
}
