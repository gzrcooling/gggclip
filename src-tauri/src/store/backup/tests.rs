use super::*;

#[test]
fn early_mac_backups_merge_without_optional_columns_or_overwriting_local_history() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("剪贴板 #1.PasteDepotBackup");
    let snapshot = Connection::open(&path)?;
    snapshot.pragma_update(None, "application_id", LEGACY_ID)?;
    snapshot.pragma_update(None, "user_version", 1)?;
    snapshot.execute_batch(
        "CREATE TABLE categories(id TEXT PRIMARY KEY,name TEXT,color TEXT,position INTEGER);
         CREATE TABLE entries(id TEXT PRIMARY KEY,category_id TEXT,kind TEXT,hash TEXT,
            text TEXT,captured_at REAL,pinned INTEGER);
         CREATE TABLE images(hash TEXT PRIMARY KEY,data BLOB);
         CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT);
         INSERT INTO categories VALUES('custom','历史','#3D8B83',0);
         INSERT INTO settings VALUES('retention_days','90');
         INSERT INTO entries VALUES('file','custom','file','f','/tmp/原始路径.txt',1234.5,1);",
    )?;
    let draft = Draft::plain("existing".to_owned())?;
    snapshot.execute(
        "INSERT INTO entries VALUES('note',NULL,'text',?1,?2,1234.0,0)",
        params![draft.hash(), draft.text],
    )?;
    drop(snapshot);
    let original = std::fs::read(&path)?;
    let mut store = Store::open(Path::new(":memory:"))?;
    let id = store.capture(&draft, Some("local"))?;
    store.rename(id, "local title")?;
    assert_eq!(store.import(&path)?, (1, 1));
    let local = store.detail(id, "")?.clip;
    assert_eq!(local.title.as_deref(), Some("local title"));
    assert_eq!(local.source.as_deref(), Some("local"));
    let folder = &store.categories()?[1];
    assert_eq!(folder.name, "历史");
    assert_eq!(folder.icon, "auto");
    let file = store
        .db
        .query_row("SELECT id FROM clips WHERE category=?", [folder.id], |r| {
            r.get(0)
        })?;
    let item = store.detail(file, "")?;
    assert_eq!(item.text, "/tmp/原始路径.txt");
    assert_eq!(item.clip.preview, "原始路径.txt");
    assert_eq!(item.clip.captured_at, 1_234_500);
    assert!(item.clip.pinned);
    assert_eq!(store.settings()?.retention_days, 90);
    store.category(Some(folder.id), "本机名称", "#3D8B83", "lock")?;
    assert_eq!(store.import(&path)?, (0, 0));
    assert_eq!(store.categories()?[1].name, "本机名称");
    assert_eq!(std::fs::read(&path)?, original);
    Ok(())
}

#[test]
fn mac_import_rejects_unknown_versions_and_rolls_back_broken_category_references() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mac.pastedepotbackup");
    let mut source = Store::open(&dir.path().join("source.db"))?;
    let id = source.capture(&Draft::plain("new".to_owned())?, None)?;
    let folder = source.category(None, "saved", "#3D8B83", "folder")?;
    source.save_to(id, folder)?;
    source.export(&path)?;
    let archive = Connection::open(&path)?;
    let mut store = Store::open(Path::new(":memory:"))?;
    let old = store.capture(&Draft::plain("keep".to_owned())?, None)?;
    archive.pragma_update(None, "user_version", 2)?;
    assert!(store.import(&path).is_err());
    archive.pragma_update(None, "user_version", 1)?;
    archive.execute(
        "UPDATE entries SET category_id='unknown' WHERE category_id IS NOT NULL",
        [],
    )?;
    assert!(store.import(&path).is_err());
    assert_eq!(store.categories()?.len(), 1);
    assert_eq!(store.detail(old, "")?.text, "keep");
    assert_eq!(
        store
            .db
            .query_row("SELECT count(*) FROM clips", [], |r| r.get::<_, i64>(0))?,
        1
    );
    Ok(())
}
