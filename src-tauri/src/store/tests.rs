use super::*;
use crate::model::Kind;

fn store(directory: &Path, name: &str) -> Store {
    let store = Store::open(&directory.join(name)).unwrap();
    store.initialize_functions().unwrap();
    store
}

fn search(store: &Store, query: &str, include_ocr: bool) -> Page {
    store
        .page(
            Filter {
                query: query.into(),
                ..Filter::default()
            },
            false,
            include_ocr,
            "",
            &[],
        )
        .unwrap()
}

#[test]
fn guide_is_for_new_profiles_and_installation_flags_are_local() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    let pending = "guide_pending";
    let initialized = "autostart_path";
    let fresh = Store::open(&path)?;
    assert!(fresh.local_value(pending)?.is_some());
    fresh.set_local_value(initialized, Some("/example"))?;
    drop(fresh);

    let reopened = Store::open(&path)?;
    assert!(reopened.local_value(pending)?.is_some());
    let backup = dir.path().join("local.gggclipbackup");
    reopened.export(&backup)?;
    assert!(!Connection::open(&backup)?.table_exists(None, "local_state")?);
    reopened.set_local_value(pending, None)?;
    drop(reopened);

    let completed = Store::open(&path)?;
    assert!(completed.local_value(pending)?.is_none());
    assert!(completed.local_value(initialized)?.is_some());
    // Earlier releases already had a v3 database without this table.
    completed.db.execute_batch("DROP TABLE local_state")?;
    drop(completed);
    let upgraded = Store::open(&path)?;
    assert!(upgraded.local_value(pending)?.is_none());
    assert!(upgraded.local_value(initialized)?.is_none());
    Ok(())
}

#[cfg(target_os = "windows")]
#[test]
fn windows_ocr_defaults_upgrade_once_and_respect_user_choices() -> Result<()> {
    let store = Store::open(Path::new(":memory:"))?;
    let initial = store.settings()?;
    assert!(initial.ocr);
    assert_eq!(initial.ocr_language, "chi_sim+eng");
    for (language, expected) in [("eng", "chi_sim+eng"), ("jpn+eng", "jpn+eng")] {
        store.db.execute(
            "INSERT OR REPLACE INTO preferences(id,settings) VALUES(1,?)",
            [serde_json::json!({"ocr":false, "ocrLanguage":language}).to_string()],
        )?;
        let mut prefs = store.settings()?;
        assert!(!prefs.ocr);
        assert_eq!(prefs.ocr_language, expected);
        prefs.ocr_language = "eng".into();
        store.save_settings(&prefs)?;
        assert_eq!(store.settings()?.ocr_language, "eng");
    }
    Ok(())
}

#[test]
fn desktop_paste_gesture_preserves_legacy_behavior_and_survives_restart() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("desktop-gesture.db");
    let old = Store::open(&file)?;
    old.db.execute(
        "INSERT OR REPLACE INTO preferences(id,settings,retention_set) VALUES(1,?,0)",
        [r#"{"autoPaste":false,"cardSource":false}"#],
    )?;
    let mut prefs = old.settings()?;
    assert!(!prefs.desktop_double_click);
    assert!(prefs.desktop_restore_clipboard);
    prefs.desktop_restore_clipboard = false;
    prefs.desktop_double_click = true;
    old.save_settings(&prefs)?;
    drop(old);

    let reopened = Store::open(&file)?;
    let mut prefs = reopened.settings()?;
    assert!(prefs.desktop_double_click);
    assert!(!prefs.desktop_restore_clipboard);
    assert!(!prefs.auto_paste && !prefs.card_source);
    prefs.desktop_double_click = false;
    reopened.save_settings(&prefs)?;
    assert!(!reopened.settings()?.desktop_double_click);
    Ok(())
}

#[test]
fn stale_preview_and_append_ids_cannot_rewrite_new_clips() {
    let directory = tempfile::tempdir().unwrap();
    let mut history = store(directory.path(), "identity.sqlite3");
    let old = history.append(None, "Old", None).unwrap();
    history.delete(old).unwrap();
    let replacement = history
        .capture(&Draft::plain("Other".into()).unwrap(), None)
        .unwrap();
    assert!(history.edit(old, "Stale draft".into()).is_err());
    let resumed = history.append(Some(old), "New", None).unwrap();
    assert_ne!(old, replacement);
    assert_ne!(resumed, replacement);
    assert_eq!(history.detail(replacement, "").unwrap().text, "Other");
    assert_eq!(history.detail(resumed, "").unwrap().text, "New");
}

const HISTORY_TABLES: &str = "
    CREATE TABLE categories(
        id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        color TEXT NOT NULL, icon TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS images(hash TEXT PRIMARY KEY, png BLOB NOT NULL);
    CREATE TABLE clips(
        id INTEGER PRIMARY KEY AUTOINCREMENT, category INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
        hash TEXT NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL, html TEXT, rtf TEXT,
        title TEXT, preview TEXT NOT NULL, search TEXT NOT NULL, captured INTEGER NOT NULL,
        used INTEGER, pinned INTEGER NOT NULL DEFAULT 0, source TEXT, image_hash TEXT REFERENCES images(hash),
        ocr TEXT, ai_category TEXT, summary TEXT, keywords TEXT,
        UNIQUE(category,hash)
    );
";
const SCHEMA: &str = "
    INSERT OR IGNORE INTO categories VALUES(0, '历史', '#4b806d', 'history');
    CREATE INDEX clips_recent ON clips(category,pinned DESC,captured DESC,id DESC);
    CREATE INDEX clips_image ON clips(image_hash);
    CREATE INDEX clips_source ON clips(category,source);
    CREATE VIRTUAL TABLE clip_search USING fts5(search, ocr, tokenize='trigram');
    CREATE TABLE IF NOT EXISTS preferences(id INTEGER PRIMARY KEY CHECK(id=1), settings TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS shares(id TEXT PRIMARY KEY, data TEXT NOT NULL);
";

// Materialize exact pre-upgrade schemas around rows generated by the current model.
fn downgrade(old: Store, version: i64) {
    let db = old.db;
    db.execute_batch(
        "PRAGMA foreign_keys=OFF;
        DROP TABLE clip_search; DROP TABLE clip_short;
        DROP INDEX clips_recent; DROP INDEX clips_image; DROP INDEX clips_source;
        ALTER TABLE clips RENAME TO fixture_clips;
        ALTER TABLE categories RENAME TO fixture_categories;
        ALTER TABLE images DROP COLUMN format;
        ALTER TABLE preferences DROP COLUMN retention_set;",
    )
    .unwrap();
    let v1 = HISTORY_TABLES.replace(" AUTOINCREMENT", "");
    db.execute_batch(if version == 1 { &v1 } else { HISTORY_TABLES })
        .unwrap();
    db.execute_batch("INSERT INTO categories SELECT id,name,color,icon FROM fixture_categories;
        INSERT INTO clips SELECT id,category,hash,kind,text,html,rtf,title,preview,search,captured,used,
        pinned,source,image_hash,ocr,ai_category,summary,keywords FROM fixture_clips;
        DROP TABLE fixture_clips; DROP TABLE fixture_categories;").unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.pragma_update(None, "user_version", version).unwrap();
}

#[test]
fn v1_backups_restore_with_fresh_ids_and_exports_remain_compatible() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("old.gggclipbackup");
    let mut old = Store::open(&path).unwrap();
    let saved = old
        .capture(&Draft::plain("Saved".into()).unwrap(), None)
        .unwrap();
    downgrade(old, 1);

    let mut live = store(directory.path(), "history.sqlite3");
    let stale = live
        .capture(&Draft::plain("Deleted".into()).unwrap(), None)
        .unwrap();
    assert_eq!(stale, saved);
    live.delete(stale).unwrap();
    assert_eq!(live.import(&path).unwrap(), (1, 0));
    assert_ne!(search(&live, "Saved", false).clips[0].id, stale);
    let exported = directory.path().join("new.gggclipbackup");
    live.export(&exported).unwrap();
    for backup in [path, exported] {
        let version: i64 = Connection::open(backup)
            .unwrap()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 1);
    }
}

#[test]
fn upgrade_keeps_history_and_never_reuses_deleted_category_or_clip_ids() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("v1.sqlite3");
    let mut old = Store::open(&path).unwrap();
    let id = old
        .capture(&Draft::plain("Old record".into()).unwrap(), Some("Test"))
        .unwrap();
    old.rename(id, "Title").unwrap();
    old.pin(id).unwrap();
    let category = old.category(None, "Saved", "#2455ac", "folder").unwrap();
    old.save_to(id, category).unwrap();
    let image = Draft::image(model::Image {
        data: vec![1, 2, 3],
        width: 1,
        height: 1,
    });
    let image_id = old.capture(&image, None).unwrap();
    old.set_ocr(&image.hash(), "Example OCR").unwrap();
    old.save_settings(&Settings {
        retention_days: 90,
        ..Settings::default()
    })
    .unwrap();
    downgrade(old, 1);

    let mut upgraded = store(directory.path(), "v1.sqlite3");
    let version: i64 = upgraded
        .db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 3);
    let page = search(&upgraded, "Title", false);
    assert_eq!(page.clips[0].id, id);
    assert!(page.clips[0].pinned);
    assert_eq!(page.clips[0].source.as_deref(), Some("Test"));
    assert_eq!(upgraded.settings().unwrap().retention_days, 90);
    assert_eq!(search(&upgraded, "Example OCR", true).clips[0].id, image_id);
    assert_eq!(upgraded.image(image_id).unwrap(), [1, 2, 3]);
    let saved = upgraded
        .page(
            Filter {
                category,
                ..Filter::default()
            },
            false,
            false,
            "",
            &[],
        )
        .unwrap();
    let snapshot_id = saved.clips[0].id;
    assert_eq!(upgraded.detail(snapshot_id, "").unwrap().text, "Old record");
    upgraded.delete_category(category).unwrap();
    assert!(upgraded.detail(snapshot_id, "").is_err());
    upgraded.delete(image_id).unwrap();
    drop(upgraded);

    let mut reopened = store(directory.path(), "v1.sqlite3");
    assert!(
        reopened
            .category(None, "Other", "#2455ac", "folder")
            .unwrap()
            > category
    );
    assert!(
        reopened
            .capture(&Draft::plain("New".into()).unwrap(), None)
            .unwrap()
            > image_id
    );
}

#[test]
fn interrupted_id_migration_preserves_the_original_database() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("broken.sqlite3");
    let mut old = Store::open(&path).unwrap();
    let id = old
        .capture(&Draft::plain("Keep me".into()).unwrap(), None)
        .unwrap();
    // An orphaned row forces copying into the new table to fail its foreign-key check.
    old.db
        .execute_batch("PRAGMA foreign_keys=OFF; UPDATE clips SET category=7;")
        .unwrap();
    downgrade(old, 1);

    assert!(Store::open(&path).is_err());
    let original = Connection::open(&path).unwrap();
    let version: i64 = original
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1);
    assert!(!original.table_exists(None, "clips_v1").unwrap());
    let text: String = original
        .query_row("SELECT text FROM clips WHERE id=?", [id], |row| row.get(0))
        .unwrap();
    assert_eq!(text, "Keep me");
}

#[test]
fn search_matches_folded_text_chinese_and_optional_ocr() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = store(directory.path(), "test.sqlite3");
    let draft = Draft::plain("Café 你好世界 \"quoted\"".into()).unwrap();
    let id = store.capture(&draft, Some("Example")).unwrap();
    assert_eq!(store.capture(&draft, Some("Other")).unwrap(), id);
    assert_eq!(
        search(&store, "CAFE", false).clips[0].source.as_deref(),
        Some("Other")
    );
    assert_eq!(search(&store, "你好", false).clips.len(), 1);
    assert_eq!(search(&store, "\"quoted\"", false).clips.len(), 1);
    store.set_ocr(&draft.hash(), "hidden OCR 中文").unwrap();
    assert!(search(&store, "hidden", false).clips.is_empty());
    assert!(search(&store, "中文", false).clips.is_empty());
    assert_eq!(search(&store, "hidden", true).clips.len(), 1);
    assert_eq!(search(&store, "中文", true).clips.len(), 1);
    store.edit(id, "Different text".into()).unwrap();
    assert!(search(&store, "CAFE", true).clips.is_empty());
    assert_eq!(search(&store, "Different", false).clips.len(), 1);
}

#[test]
fn categories_and_backups_keep_independent_snapshots() {
    let directory = tempfile::tempdir().unwrap();
    let mut original = store(directory.path(), "source.sqlite3");
    let category = original
        .category(None, "测试分类", "#497b65", "folder")
        .unwrap();
    let id = original
        .capture(&Draft::plain("Pinned example".into()).unwrap(), None)
        .unwrap();
    original.rename(id, "测试名称").unwrap();
    original.save_to(id, category).unwrap();
    original.pin(id).unwrap();
    original.edit(id, "Edited example".into()).unwrap();
    original
        .save_settings(&Settings {
            retention_days: 0,
            ..Settings::default()
        })
        .unwrap();
    let backup = directory.path().join("sample.gggclipbackup");
    original.export(&backup).unwrap();
    let mut restored = store(directory.path(), "target.sqlite3");
    assert_eq!(restored.import(&backup).unwrap(), (2, 1));
    let previous_name = directory.path().join("sample.gggclipboardbackup");
    std::fs::rename(&backup, &previous_name).unwrap();
    assert_eq!(restored.import(&previous_name).unwrap(), (0, 0));
    assert_eq!(restored.settings().unwrap().retention_days, 0);
    let base = search(&restored, "Edited", false);
    assert!(base.clips[0].pinned);
    let page = restored
        .page(
            Filter {
                category: restored.categories().unwrap()[1].id,
                query: "Pinned".into(),
                ..Filter::default()
            },
            false,
            false,
            "",
            &[],
        )
        .unwrap();
    assert_eq!(page.clips[0].title.as_deref(), Some("测试名称"));
    assert_eq!(
        restored.detail(page.clips[0].id, "").unwrap().text,
        "Pinned example"
    );
    restored
        .delete_category(restored.categories().unwrap()[1].id)
        .unwrap();
    assert_eq!(restored.categories().unwrap().len(), 1);
}

#[test]
fn append_reuses_the_active_clip_and_preserves_independent_categories() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = store(directory.path(), "append.sqlite3");
    let id = store.append(None, "第一段", Some("Example")).unwrap();
    let category = store
        .category(None, "工作", "#2455ac", "briefcase")
        .unwrap();
    store.save_to(id, category).unwrap();
    assert_eq!(store.append(Some(id), "第二段", Some("Other")).unwrap(), id);
    let clip = store.detail(id, "").unwrap();
    assert_eq!(clip.text, "第一段\n第二段");
    assert_eq!(clip.clip.source, None);
    let earlier = store
        .page(
            Filter {
                category,
                ..Filter::default()
            },
            false,
            false,
            "",
            &[],
        )
        .unwrap();
    assert_eq!(
        store.detail(earlier.clips[0].id, "").unwrap().text,
        "第一段"
    );
    assert_eq!(search(&store, "第二段", false).clips[0].id, id);
}

#[test]
fn history_refresh_can_keep_previously_loaded_pages() {
    let directory = tempfile::tempdir().unwrap();
    let mut history = store(directory.path(), "paging.sqlite3");
    for index in 0..56 {
        history
            .capture(&Draft::plain(format!("Snippet {index}")).unwrap(), None)
            .unwrap();
    }
    let page = history
        .page(Filter::default(), false, false, "", &[])
        .unwrap();
    let offset = page.clips.len() as u32;
    assert!(page.more);
    assert_eq!(offset, PAGE_SIZE);

    let next = history
        .page(
            Filter {
                offset,
                ..Filter::default()
            },
            false,
            false,
            "",
            &[],
        )
        .unwrap();
    assert_eq!(next.clips.len(), 6);
    let visible = next.clips.last().unwrap().id;
    history
        .capture(&Draft::plain("New snippet".into()).unwrap(), None)
        .unwrap();

    let refreshed = history
        .page(
            Filter {
                limit: Some(56),
                ..Filter::default()
            },
            false,
            false,
            "",
            &[],
        )
        .unwrap();
    assert!(refreshed.more);
    assert_eq!(refreshed.clips.len(), 56);
    assert_eq!(refreshed.clips[0].preview, "New snippet");
    let remaining = history
        .page(
            Filter {
                offset: 56,
                ..Filter::default()
            },
            false,
            false,
            "",
            &[],
        )
        .unwrap();
    assert_eq!(remaining.clips[0].id, visible);
}

#[test]
fn imports_pastedepot_backup() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("legacy.pastedepotbackup");
    let legacy = Connection::open(&path).unwrap();
    legacy
        .pragma_update(None, "application_id", LEGACY_ID)
        .unwrap();
    legacy.pragma_update(None, "user_version", 1).unwrap();
    legacy.execute_batch("
        CREATE TABLE categories(id TEXT,name TEXT,color TEXT,position INTEGER);
        CREATE TABLE entries(category_id TEXT,kind TEXT,text TEXT,html TEXT,title TEXT,captured_at REAL,
            pinned INTEGER,source_app_name TEXT,source_bundle_id TEXT,hash TEXT);
        CREATE TABLE IF NOT EXISTS images(hash TEXT,data BLOB);
        CREATE TABLE settings(key TEXT,value TEXT);
        INSERT INTO categories VALUES('folder','分类','#518067',0);
        INSERT INTO entries VALUES(NULL,'link','https://example.com/',NULL,'Sample',1234.5,1,NULL,'com.example','id');
        INSERT INTO settings VALUES('retention_days','9223372036854775807');
    ").unwrap();
    drop(legacy);
    let mut imported = store(directory.path(), "restored.sqlite3");
    assert_eq!(imported.import(&path).unwrap(), (1, 1));
    assert_eq!(imported.settings().unwrap().retention_days, 0);
    let page = search(&imported, "example.com", false);
    assert_eq!(page.clips[0].captured_at, 1_234_500);
    assert_eq!(page.clips[0].kind, Kind::Link.name());
}

fn plain(value: &str) -> Draft {
    Draft::plain(value.to_owned()).unwrap()
}

fn list(store: &Store, category: i64, recent: bool) -> Vec<Clip> {
    store
        .page(
            Filter {
                category,
                ..Filter::default()
            },
            recent,
            false,
            "",
            &[],
        )
        .unwrap()
        .clips
}

#[test]
fn rich_capture_preserves_title_pins_and_freshest_source() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "rich.db");
    let mut rich = plain("  working   text   ");
    rich.html = Some("<b>working text</b>".into());
    rich.kind = Kind::Html;
    let id = s.capture_with(&rich, Some("Editor"), Some("app.editor"), None)?;
    s.pin(id)?;
    s.rename(id, " Note ")?;
    assert_eq!(
        s.capture_with(&plain(&rich.text), Some("Other"), Some("app.other"), None)?,
        id
    );
    let d = s.detail(id, &plain(&rich.text).hash())?;
    assert_eq!(d.clip.kind, "html");
    assert_eq!(d.html, rich.html);
    assert_eq!(d.clip.title.as_deref(), Some("Note"));
    assert_eq!(d.clip.preview, "working text");
    assert!(d.clip.current && d.clip.pinned);
    assert_eq!(d.clip.source_id.as_deref(), Some("app.other"));
    assert_eq!(s.edit(id, rich.text.clone())?, id);
    assert_eq!(s.detail(id, "")?.html, rich.html);
    assert_eq!(search(&s, "富文本", false).clips.len(), 1);
    s.db.execute("UPDATE clips SET captured=9000000000000", [])?;
    s.capture(&rich, None)?;
    let d = s.detail(id, "")?;
    assert_eq!(d.clip.captured_at, 9000000000000);
    assert_eq!(d.clip.source.as_deref(), Some("Other"));
    Ok(())
}

#[test]
fn category_drops_copy_the_dragged_snapshot_and_leave_existing_matches_alone() -> Result<()> {
    let mut s = Store::open(Path::new(":memory:"))?;
    let work = s.category(None, "Work", "#557766", "folder")?;
    let archive = s.category(None, "Archive", "#557766", "folder")?;
    let mut rich = plain("project notes");
    rich.kind = Kind::Html;
    rich.html = Some("<b>project notes</b>".into());
    let history = s.capture_with(&rich, Some("Notes"), Some("app.notes"), None)?;
    s.save_to(history, work)?;
    let saved = list(&s, work, false)[0].id;
    s.rename(saved, "Work copy")?;
    s.pin(saved)?;
    assert_eq!(
        s.capture_with(&rich, Some("Browser"), Some("app.browser"), None)?,
        history
    );

    // Dragging from Work must use that exact card, not its newer history twin.
    let copy = s.save_to(saved, archive)?.expect("new category copy");
    assert_eq!(list(&s, archive, false)[0].id, copy);
    assert_ne!(copy, saved);
    let detail = s.detail(copy, "")?;
    assert_eq!(detail.html, rich.html);
    assert_eq!(detail.clip.title.as_deref(), Some("Work copy"));
    assert_eq!(detail.clip.source.as_deref(), Some("Notes"));
    assert_eq!(detail.clip.source_id.as_deref(), Some("app.notes"));
    assert!(!detail.clip.pinned);

    // A second drop of the same content must not reset title, order or source.
    s.rename(copy, "Archive copy")?;
    let other = s.capture(&plain("another card"), None)?;
    s.save_to(other, archive)?;
    assert_eq!(s.save_to(history, archive)?, None);
    let rows = list(&s, archive, false);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].id, copy);
    assert_eq!(rows[1].title.as_deref(), Some("Archive copy"));
    assert_eq!(rows[1].source_id.as_deref(), Some("app.notes"));
    assert!(s.detail(saved, "")?.clip.pinned);
    assert_eq!(
        s.detail(history, "")?.clip.source_id.as_deref(),
        Some("app.browser")
    );
    Ok(())
}

#[test]
fn category_drops_reject_history_same_scope_and_stale_ids_without_writes() -> Result<()> {
    let mut s = Store::open(Path::new(":memory:"))?;
    let work = s.category(None, "Work", "#557766", "folder")?;
    let removed = s.category(None, "Removed", "#557766", "folder")?;
    let history = s.capture(&plain("original"), None)?;
    s.save_to(history, work)?;
    let saved = list(&s, work, false)[0].id;
    s.edit(saved, "independent".into())?;
    s.delete_category(removed)?;
    let replacement = s.category(None, "Replacement", "#557766", "folder")?;
    assert!(s.save_to(saved, 0).is_err());
    assert!(s.save_to(saved, work).is_err());
    assert!(s.save_to(saved, removed).is_err());
    assert_eq!(list(&s, 0, false).len(), 1);
    assert_eq!(list(&s, work, false).len(), 1);
    s.delete(saved)?;
    assert!(s.save_to(saved, replacement).is_err());
    assert!(list(&s, replacement, false).is_empty());
    assert_eq!(s.detail(history, "")?.text, "original");
    Ok(())
}

#[test]
fn editing_duplicate_merges_metadata_without_crossing_category_boundaries() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "edit.db");
    let a = s.capture(&plain("alpha 简单"), None)?;
    let b = s.capture(&plain("beta"), None)?;
    let folder = s.category(None, "历史", "#557766", "doc.text")?;
    s.save_to(a, folder)?;
    s.rename(a, "Work")?;
    s.pin(a)?;
    let keep = s.edit(a, "beta".into())?;
    assert_eq!(keep, b);
    assert!(s.detail(a, "").is_err());
    let d = s.detail(b, "")?;
    assert!(d.clip.pinned);
    assert_eq!(d.clip.title.as_deref(), Some("Work"));
    assert_eq!(search(&s, "work", false).clips[0].id, b);
    assert!(search(&s, "简单", false).clips.is_empty());
    let snapshot = list(&s, folder, false)[0].id;
    assert_eq!(s.detail(snapshot, "")?.text, "alpha 简单");
    assert_eq!(s.edit(snapshot, "beta".into())?, snapshot);
    assert!(s.save_to(snapshot, folder).is_err());
    assert!(s.save_to(a, folder).is_err());
    Ok(())
}

#[test]
fn latest_copy_or_paste_orders_history_but_snapshots_have_save_time_and_position() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "sort.db");
    let a = s.capture(&plain("A"), None)?;
    let b = s.capture(&plain("B"), None)?;
    s.db.execute("UPDATE clips SET used=4,captured=6 WHERE id=?", [a])?;
    s.db.execute("UPDATE clips SET captured=5 WHERE id=?", [b])?;
    assert_eq!(list(&s, 0, true)[0].id, a);
    s.used(b)?;
    assert_eq!(list(&s, 0, true)[0].id, b);
    assert_eq!(list(&s, 0, false)[0].id, a);
    s.pin(b)?;
    s.pin(a)?;
    assert_eq!(list(&s, 0, true)[0].id, a);
    s.pin(b)?;
    s.pin(b)?;
    assert_eq!(list(&s, 0, false)[0].id, b);
    let folder = s.category(None, "Later", "#557766", "calendar")?;
    let before = now();
    s.save_to(a, folder)?;
    s.save_to(b, folder)?;
    let cards = list(&s, folder, true);
    assert_eq!(cards[0].preview, "B");
    assert!(cards.iter().all(|c| !c.pinned && c.captured_at >= before));
    s.used(cards[1].id)?;
    let count: i64 =
        s.db.query_row("SELECT count(used) FROM clips WHERE category<>0", [], |r| {
            r.get(0)
        })?;
    assert_eq!(count, 0);
    assert_eq!(list(&s, folder, true)[0].id, cards[0].id);
    Ok(())
}

#[cfg(target_os = "windows")]
#[test]
fn windows_history_localizes_the_name_but_preserves_the_icon_and_filter_key() -> Result<()> {
    let mut history = Store::open(Path::new(":memory:"))?;
    let id = history.capture_with(&plain("example"), Some("NotePad"), Some("NotePad"), None)?;
    let view = history.page(
        Filter {
            source_ids: vec!["notepad".into()],
            ..Filter::default()
        },
        false,
        false,
        "",
        &[],
    )?;
    assert_eq!(
        history.sources(0)?,
        vec![("NotePad".into(), "记事本".into())]
    );
    for clip in [
        &view.clips[0],
        &history.detail(id, "")?.clip,
        &history.pin_card(id, "")?,
    ] {
        assert_eq!(clip.source.as_deref(), Some("记事本"));
        assert_eq!(clip.source_id.as_deref(), Some("NotePad"));
    }
    Ok(())
}

#[test]
fn sources_use_case_insensitive_ids_not_labels_or_keyword_search() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "sources.db");
    for (text, source, id) in [
        ("one", "Editor", "App.A"),
        ("two", "Editor", "app.a"),
        ("three", "Editor", "app.b"),
    ] {
        s.capture_with(&plain(text), Some(source), Some(id), None)?;
    }
    s.capture(&plain("four"), None)?;
    assert_eq!(s.sources(0)?.len(), 2);
    let filtered = |source_ids, include_unknown| {
        s.page(
            Filter {
                source_ids,
                include_unknown,
                ..Filter::default()
            },
            false,
            false,
            "",
            &[],
        )
    };
    assert_eq!(filtered(vec![], false)?.clips.len(), 4);
    assert_eq!(filtered(vec!["APP.A".into()], false)?.clips.len(), 2);
    let unknown = filtered(vec![], true)?.clips;
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].preview, "four");
    assert!(search(&s, "Editor", false).clips.is_empty());
    assert_eq!(search(&s, "文本", false).clips.len(), 4);
    assert_eq!(search(&s, "TEXT", false).clips.len(), 4);
    Ok(())
}

#[test]
fn source_names_follow_copies_and_deletions_without_losing_case_insensitive_ids() -> Result<()> {
    let mut s = Store::open(Path::new(":memory:"))?;
    let item = s.capture_with(&plain("one"), Some("  Zulu  "), Some("qa.editor"), None)?;
    s.capture_with(&plain("two"), Some("Beta"), Some("QA.Editor"), None)?;
    s.capture_with(&plain("three"), Some("   "), Some("fallback"), None)?;
    s.capture(&plain("four"), None)?;
    s.capture_with(&plain("five"), Some("alpha"), Some("other"), None)?;
    let category = s.category(None, "Saved", "#abcdef", "folder")?;
    s.save_to(item, category)?;
    let names = s.sources(0)?;
    assert_eq!(names.len(), 3);
    assert_eq!(names[0], ("other".into(), "alpha".into()));
    assert_eq!(names[1], ("fallback".into(), "fallback".into()));
    assert!(names[2].0.eq_ignore_ascii_case("qa.editor"));
    assert_eq!(names[2].1, "Zulu");
    s.delete(item)?;
    assert_eq!(s.sources(0)?[1], ("QA.Editor".into(), "Beta".into()));
    assert_eq!(
        s.sources(category)?,
        vec![("qa.editor".into(), "Zulu".into())]
    );
    s.delete_category(category)?;
    assert!(s.sources(category)?.is_empty());
    Ok(())
}

#[test]
fn grouped_source_filter_includes_legacy_and_bundle_ids_before_paging() -> Result<()> {
    let mut s = Store::open(Path::new(":memory:"))?;
    let old = s.capture(&plain("旧消息"), Some("微信"))?;
    let new = s.capture_with(
        &plain("新消息"),
        Some("微信"),
        Some("com.tencent.xinWeChat"),
        None,
    )?;
    s.capture(&plain("其他应用"), Some("访达"))?;
    s.capture(&plain("未知"), None)?;
    let folder = s.category(None, "saved", "#3D8B83", "folder")?;
    s.save_to(old, folder)?;
    let page = |offset| {
        s.page(
            Filter {
                source_ids: vec!["com.tencent.xinwechat".into(), "微信".into()],
                limit: Some(1),
                offset,
                ..Filter::default()
            },
            false,
            false,
            "",
            &[],
        )
    };
    let first = page(0)?;
    let second = page(1)?;
    assert_eq!(first.clips[0].id, new);
    assert!(first.more);
    assert_eq!(second.clips[0].id, old);
    assert!(!second.more);
    assert_eq!(second.clips[0].source_id.as_deref(), Some("微信"));
    Ok(())
}

#[test]
fn mixed_sources_and_unknown_respect_scope_search_and_pins() -> Result<()> {
    let mut s = Store::open(Path::new(":memory:"))?;
    let a = s.capture(&plain("alpha A"), Some("App.A"))?;
    let b = s.capture(&plain("alpha B"), Some("App.B"))?;
    let blank = s.capture(&plain("alpha blank"), None)?;
    s.db.execute("UPDATE clips SET source_id='' WHERE id=?", [blank])?;
    let unknown = s.capture(&plain("alpha unknown"), None)?;
    s.capture(&plain("alpha C"), Some("App.C"))?;
    s.capture(&plain("beta"), None)?;
    s.capture(&plain("beta A"), Some("App.A"))?;
    s.pin(a)?;
    let folder = s.category(None, "saved", "#3D8B83", "folder")?;
    s.save_to(unknown, folder)?;
    let filter = serde_json::from_value(serde_json::json!({
        "category": 0, "query": "alpha", "kind": "text", "offset": 0,
        "sourceIds": ["APP.A", "app.b", "app.a"], "includeUnknown": true
    }))?;
    let page = s.page(filter, false, false, "", &[])?;
    let ids: Vec<_> = page.clips.iter().map(|clip| clip.id).collect();
    assert_eq!(ids, [a, unknown, blank, b]);
    Ok(())
}

#[test]
fn large_source_selection_does_not_exhaust_sqlite_parameters() -> Result<()> {
    let mut s = Store::open(Path::new(":memory:"))?;
    let selected = s.capture(&plain("selected"), Some("App.32768"))?;
    s.capture(&plain("other"), Some("App.32769"))?;
    let filter = Filter {
        source_ids: (0..=32768).map(|i| format!("app.{i}")).collect(),
        ..Filter::default()
    };
    let page = s.page(filter, false, false, "", &[])?;
    assert_eq!(page.clips.len(), 1);
    assert_eq!(page.clips[0].id, selected);
    Ok(())
}

#[test]
fn search_rechecks_exact_substrings_across_width_nul_and_stale_requests() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "search.db");
    let id = s.capture(&plain("ＡＢＣ 你好 甲\0中文说明"), None)?;
    for token in ["abc", "你好", "中文", "中文说", "甲\0中"] {
        assert_eq!(search(&s, token, false).clips[0].id, id);
    }
    assert!(search(&s, "甲 中", false).clips.is_empty());
    let stale = Store::begin_query();
    let fresh = Store::begin_query();
    assert!(
        s.page_latest(Filter::default(), false, false, "", &[], stale)
            .is_err()
    );
    assert_eq!(
        s.page_latest(Filter::default(), false, false, "", &[], fresh)?
            .clips[0]
            .id,
        id
    );
    s.rename(id, "替换标题")?;
    assert_eq!(search(&s, "替换", false).clips.len(), 1);
    s.delete(id)?;
    assert!(search(&s, "替换", false).clips.is_empty());
    Ok(())
}

#[test]
fn ai_and_image_indexes_are_distinct_and_respect_enabled_settings() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "intelligence.db");
    let d = Draft::image(model::Image {
        data: vec![1, 2, 3],
        width: 2,
        height: 2,
    });
    let id = s.capture(&d, None)?;
    let category = s.category(None, "测试", "#aabbcc", "photo")?;
    s.save_to(id, category)?;
    assert_eq!(s.index_progress()?, (0, 1, 0, 1));
    s.set_image_index(&d.hash(), "书本", "海滩 beach 海洋")?;
    assert_eq!(s.image_objects(&d.hash())?, "海滩 beach 海洋");
    assert_eq!(s.detail(id, "")?.ocr.as_deref(), Some("书本"));
    for query in ["书本", "海滩", "beach"] {
        assert!(search(&s, query, false).clips.is_empty());
        assert_eq!(search(&s, query, true).clips[0].id, id);
    }
    assert_eq!(search(&s, "图片", false).clips[0].id, id);
    assert_eq!(s.index_progress()?, (1, 1, 0, 1));
    assert!(s.needs_ai(id, &d.hash())?);
    s.set_ai(&d.hash(), "Travel", "Vacation", "旅行")?;
    assert!(!s.needs_ai(id, &d.hash())?);
    assert_eq!(s.index_progress()?, (1, 1, 1, 1));
    assert!(s.detail(id, "")?.summary.is_none());
    assert!(s.ai_categories(0)?.is_empty());
    assert!(search(&s, "Vacation", true).clips.is_empty());
    let mut settings = s.settings()?;
    settings.model.enabled = true;
    settings.model.model = "local".into();
    s.save_settings(&settings)?;
    assert_eq!(s.ai_categories(0)?, vec!["Travel"]);
    for term in ["Vacation", "旅行"] {
        assert_eq!(search(&s, term, false).clips[0].id, id);
    }
    let related = |s: &Store| {
        s.page(
            Filter {
                query: "unmatched".into(),
                ai_category: "TRAVEL".into(),
                ..Filter::default()
            },
            false,
            false,
            "",
            &["  vácation ".into()],
        )
    };
    assert_eq!(related(&s)?.clips[0].id, id);
    settings.model.enabled = false;
    s.save_settings(&settings)?;
    assert!(related(&s)?.clips.is_empty());
    assert!(list(&s, 0, false)[0].ai_category.is_none());
    assert!(s.detail(id, "")?.summary.is_none());
    s.reset_ai()?;
    assert_eq!(s.index_progress()?, (1, 1, 0, 1));
    Ok(())
}

#[test]
fn v3_profiles_backfill_progress_and_keep_it_in_sync_after_rollback_and_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("history.db");
    let mut old = Store::open(&path)?;
    let category = old.category(None, "Saved", "#abcdef", "folder")?;
    let image = Draft::image(model::Image {
        data: vec![1, 2, 3],
        width: 1,
        height: 1,
    });
    let image_id = old.capture(&image, Some("app"))?;
    let copy = old.save_to(image_id, category)?.unwrap();
    old.set_image_index(&image.hash(), "text", "")?;
    old.set_ai(&image.hash(), "Pictures", "description", "")?;
    let text = old.capture(&plain("draft"), Some("app"))?;
    // Materialize a pre-summary v3 database with analysis on just one copy.
    old.db.execute_batch(
        "DROP TRIGGER clip_progress_insert;
         DROP TRIGGER clip_progress_delete;
         DROP TRIGGER clip_progress_update;
         DROP TABLE clip_progress;
         DROP INDEX clips_source;
         CREATE INDEX clips_source ON clips(category,source_id);",
    )?;
    old.db.execute(
        "UPDATE clips SET objects=NULL,summary=NULL WHERE id=?",
        [copy],
    )?;
    drop(old);

    let mut s = Store::open(&path)?;
    assert_eq!(s.index_progress()?, (1, 1, 1, 2));
    assert_eq!(s.sources(0)?, vec![("app".into(), "app".into())]);
    // selection_action visits the last ID first. Deleting the analyzed
    // copy and then encountering a missing ID must roll back both changes.
    assert!(
        s.selection_action(&[999, image_id], "delete", None)
            .is_err()
    );
    assert_eq!(s.index_progress()?, (1, 1, 1, 2));
    s.delete(image_id)?;
    assert_eq!(s.index_progress()?, (0, 1, 0, 2));
    s.set_image_index(&image.hash(), "text", "objects")?;
    s.set_ai(&image.hash(), "Pictures", "another", "keywords")?;
    assert_eq!(s.index_progress()?, (1, 1, 1, 2));
    s.delete_category(category)?;
    assert_eq!(s.index_progress()?, (0, 0, 0, 1));
    s.edit(text, "changed".into())?;
    s.capture(&plain("changed"), None)?;
    drop(s);

    let mut reopened = Store::open(&path)?;
    assert_eq!(reopened.index_progress()?, (0, 0, 0, 1));
    reopened.delete(text)?;
    assert_eq!(reopened.index_progress()?, (0, 0, 0, 0));
    Ok(())
}

#[test]
fn append_identity_and_analysis_are_independent() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "append-identities.db");
    let first = s.append_with(None, "  same \n", Some("Editor"), Some("a.app"))?;
    let hash = s.hash(first)?;
    s.set_ai(&hash, "Test", "Short", "word")?;
    let second = s.append(None, "same", None)?;
    let third = s.capture(&plain("same"), None)?;
    assert_ne!(s.hash(second)?, hash);
    assert_eq!(s.index_progress()?, (0, 0, 1, 1));
    let preferred = s.page(Filter::default(), false, false, &format!("id:{third}"), &[])?;
    assert_eq!(preferred.clips.iter().filter(|c| c.current).count(), 1);
    assert_eq!(
        s.append_with(Some(first), "next", Some("Name"), Some("a.app"))?,
        first
    );
    let current = s.detail(first, "")?;
    assert_eq!(current.text, "same\nnext");
    assert_eq!(current.clip.source.as_deref(), Some("Name"));
    assert_eq!(s.index_progress()?, (0, 0, 1, 2));
    assert!(!s.needs_ai(first, &hash)?);
    Ok(())
}

#[test]
fn duplicate_categories_and_independent_append_sessions_round_trip_in_both_formats() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut source = store(dir.path(), "源 剪贴板.db");
    let a = source.category(None, "历史", "#3D8B83", "suggested:photo")?;
    let b = source.category(None, "历史", "#3D8B83", "music.note")?;
    assert_ne!(a, b);
    let max = "👨‍👩‍👧‍👦".repeat(40);
    assert!(
        source
            .category(None, &format!("{max}X"), "#3D8B83", "auto")
            .is_err()
    );
    source.category(None, &max, "#3D8B83", "lock")?;
    source.append(None, "same", None)?;
    source.append(None, "same", None)?;
    source.capture(&plain("same"), None)?;
    let path = "/Users/test/文件.txt";
    let link = source.capture_with(
        &plain("https://example.com/share"),
        Some("Editor"),
        Some("app.example"),
        Some(path),
    )?;
    source.save_to(link, a)?;
    source.pin(link)?;
    source.save_settings(&Settings {
        retention_days: 90,
        ..Settings::default()
    })?;
    source.save_share("x", "secret-share-entry")?;
    source.set_ai(
        &source.hash(link)?,
        "internal-class",
        "secret-model-entry",
        "secret-words",
    )?;
    for extension in ["gggclipbackup", "pastedepotbackup"] {
        let backup = dir.path().join(format!("snapshot.{extension}"));
        source.export(&backup)?;
        let bytes = std::fs::read(&backup)?;
        for secret in ["secret-share-entry", "secret-model-entry", "secret-words"] {
            assert!(!bytes.windows(secret.len()).any(|s| s == secret.as_bytes()));
        }
        assert_eq!(source.import(&backup)?, (0, 0));
        let mut restored = store(dir.path(), &format!("{extension}.db"));
        restored.save_settings(&Settings {
            card_pin: false,
            ..Settings::default()
        })?;
        assert_eq!(restored.import(&backup)?, (5, 3));
        assert_eq!(search(&restored, "same", false).clips.len(), 3);
        let categories = restored.categories()?;
        assert_eq!(categories[1].name, "历史");
        assert_eq!(categories[1].icon, "suggested:photo");
        assert_eq!(categories[2].icon, "music.note");
        assert_eq!(categories[3].name, max);
        let saved = list(&restored, categories[1].id, false);
        assert_eq!(saved[0].source.as_deref(), Some("Editor"));
        assert_eq!(saved[0].source_id.as_deref(), Some("app.example"));
        assert_eq!(saved[0].share_path.as_deref(), Some(path));
        assert!(list(&restored, 0, false)[0].pinned);
        let settings = restored.settings()?;
        assert_eq!(settings.retention_days, 90);
        assert!(!settings.card_pin);
        restored.category(Some(categories[1].id), "Renamed", "#3D8B83", "auto")?;
        restored.save_settings(&Settings {
            retention_days: 7,
            ..settings
        })?;
        assert_eq!(restored.import(&backup)?, (0, 0));
        assert_eq!(restored.categories()?[1].name, "Renamed");
        assert_eq!(restored.settings()?.retention_days, 7);
    }
    Ok(())
}

#[test]
fn legacy_backup_keeps_original_assets_and_hashes_after_conversion() -> Result<()> {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir()?;
    let mut source = store(dir.path(), "source.db");
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 2).write_to(&mut image, image::ImageFormat::Jpeg)?;
    let bytes = image.into_inner();
    let raw_hash = format!("{:x}", Sha256::digest(&bytes));
    let draft = Draft::image(model::Image {
        data: bytes.clone(),
        width: 3,
        height: 2,
    });
    source.capture(&draft, None)?;
    source.capture(&plain("fallback"), None)?;
    let backup = dir.path().join("data.pastedepotbackup");
    source.export(&backup)?;
    let original = Connection::open(&backup)?;
    let (key, format, raw): (String, String, Vec<u8>) =
        original.query_row("SELECT hash,type,data FROM images", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
    assert_eq!(key, raw_hash);
    assert_eq!(format, "public.jpeg");
    assert_eq!(raw, bytes);
    original.execute("UPDATE entries SET hash='missing' WHERE kind='text'", [])?;
    original.execute("UPDATE entries SET kind='image' WHERE hash='missing'", [])?;
    drop(original);
    let mut restored = store(dir.path(), "restore.db");
    assert_eq!(restored.import(&backup)?, (1, 0));
    let restored_data: Vec<u8> = restored
        .db
        .query_row("SELECT png FROM images", [], |r| r.get(0))?;
    assert_eq!(restored_data, bytes);
    let png = restored.image(list(&restored, 0, false)[0].id)?;
    assert_eq!(image::guess_format(&png)?, image::ImageFormat::Png);
    Ok(())
}

#[test]
fn backup_validation_blocks_live_database_and_rolls_back_malformed_rows() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let live = dir.path().join("live.gggclipbackup");
    let mut source = Store::open(&live)?;
    source.category(None, "New", "#112233", "folder")?;
    source.capture(&plain("First record"), None)?;
    source.capture(&plain("Bad record"), None)?;
    assert!(source.export(&live).is_err());
    assert!(source.import(&live).is_err());
    let link = dir.path().join("alias.gggclipbackup");
    std::fs::hard_link(&live, &link)?;
    assert!(source.export(&link).is_err());
    std::fs::remove_file(link)?;
    let backup = dir.path().join("snapshot.gggclipbackup");
    source.export(&backup)?;
    let mut restored = store(dir.path(), "restore.db");
    let broken = Connection::open(&backup)?;
    broken.execute(
        "UPDATE clips SET kind='invalid' WHERE text='Bad record'",
        [],
    )?;
    assert!(restored.import(&backup).is_err());
    assert!(list(&restored, 0, false).is_empty());
    assert_eq!(restored.categories()?.len(), 1);
    broken.execute_batch("DROP TABLE images; CREATE VIEW images AS SELECT 1 AS hash;")?;
    assert!(restored.import(&backup).is_err());
    assert_eq!(list(&source, 0, false).len(), 2);
    Ok(())
}

#[test]
fn upgrade_v2_preserves_old_variants_and_autoincrement_high_water_marks() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("live.db");
    let mut old = Store::open(&path)?;
    let first = old.capture(&plain("Original"), None)?;
    let second = old.capture(&plain("Placeholder"), None)?;
    old.rename(first, "Keep this version")?;
    downgrade(old, 2);
    let db = Connection::open(&path)?;
    db.execute(
        "UPDATE clips SET text='Original',html='<b>Original</b>',kind='html' WHERE id=?",
        [second],
    )?;
    db.execute_batch(
        "INSERT INTO categories VALUES(55,'removed','#112233','folder');
        DELETE FROM categories WHERE id=55;
        UPDATE sqlite_sequence SET seq=100 WHERE name='clips';",
    )?;
    drop(db);
    let mut upgraded = Store::open(&path)?;
    assert_eq!(list(&upgraded, 0, false).len(), 2);
    assert_eq!(
        upgraded.detail(first, "")?.clip.title.as_deref(),
        Some("Keep this version")
    );
    assert_eq!(upgraded.capture(&plain("Original"), None)?, second);
    assert_eq!(
        upgraded.detail(second, "")?.html.as_deref(),
        Some("<b>Original</b>")
    );
    assert!(upgraded.capture(&plain("Next"), None)? > 100);
    assert!(upgraded.category(None, "fresh", "#112233", "folder")? > 55);
    Ok(())
}

#[test]
fn suggestions_do_not_replace_manual_icons_or_renamed_categories() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = store(dir.path(), "category-icons.db");
    let id = s.category(None, "Group", "#112233", "auto")?;
    assert!(s.suggest_icon(id, "Group", "suggested:photo").is_err());
    assert!(!s.suggest_icon(id, "Old", "photo")?);
    assert!(s.suggest_icon(id, "Group", "photo")?);
    assert!(!s.suggest_icon(id, "Group", "folder")?);
    assert_eq!(s.categories()?[1].icon, "suggested:photo");
    s.category(Some(id), "New", "#112233", "auto")?;
    assert_eq!(s.categories()?[1].icon, "auto");
    s.category(Some(id), "New", "#112233", "lock")?;
    assert!(!s.suggest_icon(id, "New", "terminal")?);
    Ok(())
}

#[test]
fn old_native_backups_keep_format_variants_and_html_over_capture_limit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.gggclipboardbackup");
    let mut old = Store::open(&path)?;
    old.capture(&plain("original"), None)?;
    let second = old.capture(&plain("other"), None)?;
    downgrade(old, 1);
    let db = Connection::open(&path)?;
    let html = "x".repeat(model::MAX_TEXT + 1);
    db.execute(
        "UPDATE clips SET kind='html',text='original',html=? WHERE id=?",
        params![html, second],
    )?;
    drop(db);
    let mut live = store(dir.path(), "live.sqlite3");
    assert_eq!(live.import(&path)?, (2, 0));
    assert_eq!(live.import(&path)?, (0, 0));
    let kept = live.capture(&plain("original"), None)?;
    assert_eq!(live.detail(kept, "")?.html.as_deref(), Some(html.as_str()));
    assert_eq!(list(&live, 0, false).len(), 2);
    Ok(())
}

#[test]
fn combined_source_kind_date_and_text_filters_apply_before_page_limits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "filter.db");
    let a = s.capture_with(&plain("alpha"), Some("Editor"), Some("app.test"), None)?;
    let b = s.capture_with(&plain("beta"), Some("Editor"), Some("app.test"), None)?;
    s.db.execute("UPDATE clips SET captured=100 WHERE id=?", [a])?;
    s.db.execute("UPDATE clips SET captured=200 WHERE id=?", [b])?;
    s.capture(&plain("ignored"), None)?;
    let scope = Filter {
        category: 0,
        query: "文本".into(),
        source_ids: vec!["APP.TEST".into()],
        kind: "text".into(),
        from: Some(100),
        until: Some(200),
        limit: Some(1),
        ..Filter::default()
    };
    let results = s.page(scope, false, false, "", &[])?;
    assert_eq!(results.clips[0].id, a);
    assert!(!results.more);
    Ok(())
}

#[test]
fn swift_reexport_keeps_append_identity_without_gggclip_extension_columns() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = store(dir.path(), "source.db");
    s.append(None, "same", None)?;
    s.append(None, "same", None)?;
    s.capture(&plain("same"), None)?;
    let path = dir.path().join("swift.pastedepotbackup");
    s.export(&path)?;
    let backup = Connection::open(&path)?;
    // HistoryBackup.merge uses an explicit column list. Swift re-export
    // consequently preserves the standard hash but neither extension.
    backup.execute_batch(
        "ALTER TABLE entries DROP COLUMN ggg_key;
        ALTER TABLE entries DROP COLUMN ggg_rtf;",
    )?;
    drop(backup);
    assert_eq!(s.import(&path)?, (0, 0));
    let mut target = store(dir.path(), "target.db");
    assert_eq!(target.import(&path)?, (3, 0));
    assert_eq!(target.import(&path)?, (0, 0));
    Ok(())
}

#[test]
fn group_actions_cross_categories_skip_duplicates_and_rollback_missing_rows() -> Result<()> {
    let mut store = Store::open(Path::new(":memory:"))?;
    let first = store.capture(&Draft::plain("test a".into())?, None)?;
    let second = store.capture(&Draft::plain("test b".into())?, None)?;
    let third = store.capture(&Draft::plain("#123456".into())?, None)?;
    let a = store.category(None, "工作", "#123456", "auto")?;
    let b = store.category(None, "备忘", "#345678", "auto")?;
    let from_a = store.save_to(first, a)?.unwrap();
    let from_b = store.save_to(second, b)?.unwrap();
    let ids = [from_b, from_a, third];
    assert_eq!(store.selection_action(&ids, "category", Some(a))?, 2);
    assert_eq!(store.selection_action(&ids, "category", Some(a))?, 0);
    let order = store
        .db
        .prepare("SELECT text FROM clips WHERE category=? ORDER BY position")?
        .query_map([a], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(order, ["test b", "#123456", "test a"]);
    store.pin(third)?;
    assert_eq!(store.selection_action(&ids, "pin", None)?, 2);
    assert_eq!(store.selection_action(&ids, "unpin", None)?, 3);
    assert!(
        store
            .selection_action(&[-1, from_b], "delete", None)
            .is_err()
    );
    assert_eq!(store.existing_selection(&ids)?, ids);
    assert_eq!(store.selection_action(&ids, "delete", None)?, 3);
    assert_eq!(
        store.existing_selection(&[first, from_b, second, third])?,
        [first, second]
    );
    Ok(())
}

mod performance;
