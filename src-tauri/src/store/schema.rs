use super::*;
use rusqlite::TransactionBehavior;

const VERSION: i64 = 3;

// Integer IDs are local handles held by open previews and append sessions. Never reuse
// them. A separate stable category ID survives backup, rename and merge across devices.
const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS categories(
        id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
        color TEXT NOT NULL, icon TEXT NOT NULL, uuid TEXT NOT NULL UNIQUE
    );
    CREATE TABLE IF NOT EXISTS images(hash TEXT PRIMARY KEY, png BLOB NOT NULL, format TEXT);
    CREATE TABLE IF NOT EXISTS clips(
        id INTEGER PRIMARY KEY AUTOINCREMENT, category INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
        hash TEXT NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL, html TEXT, rtf TEXT,
        title TEXT, preview TEXT NOT NULL, search TEXT NOT NULL DEFAULT '', captured INTEGER NOT NULL,
        used INTEGER, pinned INTEGER NOT NULL DEFAULT 0, source TEXT, image_hash TEXT REFERENCES images(hash),
        ocr TEXT, ai_category TEXT, summary TEXT, keywords TEXT,
        pin_order INTEGER, position INTEGER NOT NULL DEFAULT 0, source_id TEXT COLLATE NOCASE,
        share_path TEXT, objects TEXT, content_hash TEXT NOT NULL,
        UNIQUE(category,hash)
    );
    CREATE TABLE IF NOT EXISTS preferences(id INTEGER PRIMARY KEY CHECK(id=1), settings TEXT NOT NULL,
        retention_set INTEGER NOT NULL DEFAULT 0);
    CREATE TABLE IF NOT EXISTS local_state(name TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS shares(id TEXT PRIMARY KEY, data TEXT NOT NULL);
    INSERT OR IGNORE INTO categories VALUES(0, '历史', '#4b806d', 'history','history');
";
const INDEXES: &str = "
    CREATE INDEX IF NOT EXISTS clips_recent ON clips(category,pinned DESC,pin_order DESC,position,captured DESC,id DESC);
    CREATE INDEX IF NOT EXISTS clips_used ON clips(category,pinned DESC,pin_order DESC,max(captured,coalesce(used,captured)) DESC,id DESC);
    CREATE INDEX IF NOT EXISTS clips_image ON clips(image_hash);
    CREATE INDEX IF NOT EXISTS clips_source ON clips(category,source_id,nullif(trim(source),''));
    CREATE INDEX IF NOT EXISTS clips_content ON clips(content_hash,kind);
    CREATE INDEX IF NOT EXISTS clips_hash ON clips(hash);
    CREATE VIRTUAL TABLE IF NOT EXISTS clip_search USING fts5(body,ocr,ai,tokenize='trigram case_sensitive 1',content='',contentless_delete=1);
    CREATE VIRTUAL TABLE IF NOT EXISTS clip_short USING fts5(body,ocr,ai,detail=column,content='',contentless_delete=1);
";

pub(super) fn install(db: &mut Connection) -> Result<()> {
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;
        PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;",
    )?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let app: i64 = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    ensure!(
        matches!(app, 0 | APP_ID) && (0..=VERSION).contains(&version),
        "历史数据库格式或版本不受支持"
    );
    let upgrade = version < 3 && tx.table_exists(None, "clips")?;
    if upgrade {
        tx.execute_batch(
            "ALTER TABLE clips RENAME TO old_clips;
            ALTER TABLE categories RENAME TO old_categories;
            ALTER TABLE preferences ADD COLUMN retention_set INTEGER NOT NULL DEFAULT 0;
            ALTER TABLE images ADD COLUMN format TEXT;
            DROP TABLE IF EXISTS clip_search;",
        )?;
    }
    tx.execute_batch(TABLES)?;
    // Only brand-new profiles need the guide. Upgrades and backup merges
    // must not make existing users repeat the first-run flow.
    if version == 0 && !upgrade {
        tx.execute(
            "INSERT OR IGNORE INTO local_state VALUES('guide_pending','1')",
            [],
        )?;
    }
    if upgrade {
        migrate_history(&tx)?;
    }
    // The summary and covering index are derived data. Install them together
    // on existing v3 profiles, without making the database unreadable by v3.
    let backfill = upgrade || !tx.table_exists(None, "clip_progress")?;
    if backfill {
        tx.execute_batch("DROP INDEX IF EXISTS clips_source;")?;
    }
    tx.execute_batch(INDEXES)?;
    if backfill {
        install_progress(&tx)?;
    }
    if upgrade {
        search::rebuild(&tx)?;
    }
    if app != APP_ID {
        tx.pragma_update(None, "application_id", APP_ID)?;
    }
    if version != VERSION {
        tx.pragma_update(None, "user_version", VERSION)?;
    }
    tx.commit()?;
    Ok(())
}

// Count each (content_hash, kind) once, even across categories and append
// sessions. A row contributes a unit only if no *other* row provides it.
// These probes use clips_content. SQLite rolls the counters back with the
// clips, including cascaded category deletes and aborted imports.
fn install_progress(tx: &Connection) -> Result<()> {
    fn delta(row: &str, op: &str) -> String {
        let others = format!(
            "SELECT 1 FROM clips WHERE content_hash={row}.content_hash
             AND kind={row}.kind AND id<>{row}.id"
        );
        format!(
            "UPDATE clip_progress SET
                recognized=recognized {op} ({row}.kind='image' AND {row}.ocr IS NOT NULL
                    AND {row}.objects IS NOT NULL
                    AND NOT EXISTS({others} AND ocr IS NOT NULL AND objects IS NOT NULL)),
                images=images {op} ({row}.kind='image' AND NOT EXISTS({others})),
                analyzed=analyzed {op} ({row}.summary IS NOT NULL
                    AND NOT EXISTS({others} AND summary IS NOT NULL)),
                total=total {op} NOT EXISTS({others});"
        )
    }
    let add = delta("NEW", "+");
    let remove = delta("OLD", "-");
    tx.execute_batch(&format!(
        "DROP TABLE IF EXISTS clip_progress;
         CREATE TABLE clip_progress(recognized INTEGER, images INTEGER, analyzed INTEGER, total INTEGER);
         INSERT INTO clip_progress
            WITH progress AS (
                SELECT kind, max(ocr IS NOT NULL AND objects IS NOT NULL) AS recognized,
                       max(summary IS NOT NULL) AS analyzed FROM clips GROUP BY content_hash,kind)
            SELECT count(*) FILTER (WHERE kind='image' AND recognized),
                   count(*) FILTER (WHERE kind='image'),count(*) FILTER (WHERE analyzed),count(*) FROM progress;
         CREATE TRIGGER clip_progress_insert AFTER INSERT ON clips BEGIN {add} END;
         CREATE TRIGGER clip_progress_delete AFTER DELETE ON clips BEGIN {remove} END;
         CREATE TRIGGER clip_progress_update AFTER UPDATE OF content_hash,kind,ocr,objects,summary ON clips
         WHEN OLD.content_hash<>NEW.content_hash OR OLD.kind<>NEW.kind
              OR (OLD.ocr IS NOT NULL AND OLD.objects IS NOT NULL)<>
                 (NEW.ocr IS NOT NULL AND NEW.objects IS NOT NULL)
              OR (OLD.summary IS NULL)<>(NEW.summary IS NULL)
         BEGIN {remove} {add} END;"
    ))?;
    Ok(())
}

fn migrate_history(tx: &Connection) -> Result<()> {
    // Old releases serialized all preferences, including unchanged defaults.
    tx.execute_batch(
        "UPDATE preferences SET retention_set=1
            WHERE json_extract(settings,'$.retentionDays')<>30;",
    )?;
    {
        let mut categories =
            tx.prepare("SELECT id,name,color,icon FROM old_categories WHERE id<>0")?;
        let mut rows = categories.query([])?;
        while let Some(row) = rows.next()? {
            let name = row.get_ref(1)?.as_str()?;
            tx.execute(
                "INSERT INTO categories(id,name,color,icon,uuid) VALUES(?,?,?,?,?)",
                params![
                    row.get::<_, i64>(0)?,
                    name,
                    row.get_ref(2)?.as_str()?,
                    row.get_ref(3)?.as_str()?,
                    backup::old_category_id(row.get::<_, i64>(0)?, name)
                ],
            )?;
        }
    }
    // Preserve every old row. A rich variant owns the new plain-text identity.
    // Other pre-existing variants keep separate identities instead of losing data.
    let mut entries = tx.prepare(
        "SELECT id,category,hash,kind,text,html,rtf FROM old_clips
         ORDER BY (html IS NOT NULL OR rtf IS NOT NULL) DESC,captured DESC,id DESC",
    )?;
    let mut insert = tx.prepare(
        "INSERT INTO clips(id,category,hash,kind,text,html,rtf,title,preview,captured,used,pinned,source,image_hash,
            ocr,ai_category,summary,keywords,source_id,content_hash)
         SELECT id,category,?1,kind,text,html,rtf,title,coalesce(?2,preview),captured,used,pinned,source,image_hash,
            ocr,ai_category,summary,keywords,source,?3 FROM old_clips WHERE id=?4",
    )?;
    let mut rows = entries.query([])?;
    while let Some(row) = rows.next()? {
        let old = row.get_ref(2)?.as_str()?;
        let kind = row.get_ref(3)?.as_str()?;
        let (content, preview) = if kind == "image" {
            (old.to_owned(), None)
        } else {
            let draft = stored_text(kind, row.get(4)?, row.get(5)?, row.get(6)?)?;
            (draft.hash(), Some(draft.preview()))
        };
        let key = if old.starts_with("append:") {
            backup::append_key(old)
        } else if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM clips WHERE category=? AND hash=?)",
            params![row.get::<_, i64>(1)?, content],
            |r| r.get::<_, bool>(0),
        )? {
            format!("variant:{old}")
        } else {
            content.clone()
        };
        insert.execute(params![key, preview, content, row.get::<_, i64>(0)?])?;
    }
    // A v2 database can have a high-water mark above the largest surviving ID.
    // Keep it even if all clips have been deleted before the upgrade.
    tx.execute_batch(
        "
        INSERT INTO sqlite_sequence(name,seq)
            SELECT 'clips',0 WHERE NOT EXISTS(SELECT 1 FROM sqlite_sequence WHERE name='clips');
        UPDATE sqlite_sequence SET seq=max(seq,coalesce(
            (SELECT seq FROM sqlite_sequence o WHERE o.name='old_'||sqlite_sequence.name),0))
            WHERE name IN ('clips','categories');
        DROP TABLE old_clips;
        DROP TABLE old_categories;",
    )?;
    Ok(())
}
