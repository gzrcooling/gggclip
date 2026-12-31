use super::*;

// One Windows clip can appear in multiple collections. Expand those memberships
// to GGGclip's per-category copies, leaving the PNG in the staging database for
// the normal image deduplication path. A hidden clip with no collection must
// remain recoverable in history, just like the original Windows importer.
pub(super) const CLIPS: &str = "
    WITH destinations(clip_id, category) AS (
        SELECT id, NULL FROM clips c
        WHERE NOT history_hidden OR NOT EXISTS (SELECT 1 FROM memberships WHERE clip_id=c.id)
        UNION ALL
        SELECT clip_id, cast(collection_id AS TEXT) FROM memberships
    )
    SELECT d.category, c.kind, c.content, NULL, NULL, nullif(c.title,''), c.captured, c.pinned,
           nullif(c.source,''), NULL, nullif(c.share_path,''), c.digest, c.digest,
           NULL, 0, NULL, NULL
    FROM destinations d JOIN clips c ON c.id=d.clip_id";

fn icon(value: &str) -> String {
    let symbol = match value.strip_prefix("auto:").unwrap_or(value) {
        "folder" => "folder",
        "text" => "doc.text",
        "image" => "photo",
        "link" => "link",
        "date" => "calendar",
        "color" => "paintpalette",
        "app" => "terminal",
        "play" => "music.note",
        _ => return "auto".into(),
    };
    if value.starts_with("auto:") {
        format!("suggested:{symbol}")
    } else {
        symbol.into()
    }
}

pub(super) fn categories(
    db: &Connection,
    backup: &Connection,
) -> Result<(HashMap<String, i64>, usize)> {
    // Windows collections have unique names but IDs are local. Index the
    // unambiguous local names once before changing the destination. Exclude
    // history itself and names already tied to a different Windows import.
    let mut local_names = db.prepare(
        "SELECT name,min(id) FROM categories WHERE id<>0 GROUP BY name
         HAVING count(*)=1 AND uuid NOT LIKE 'pastedepot-win-%'",
    )?;
    let names = local_names
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    let mut find = db.prepare("SELECT id FROM categories WHERE uuid=?")?;
    let mut insert = db.prepare(
        "INSERT INTO categories(name,color,icon,uuid) VALUES(?,'#3D8B83',?,?) RETURNING id",
    )?;
    let mut map = HashMap::new();
    let mut added = 0;
    let mut incoming = backup.prepare("SELECT id,name,icon FROM collections ORDER BY id")?;
    let mut rows = incoming.query([])?;
    while let Some(row) = rows.next()? {
        let original = row.get::<_, i64>(0)?;
        let name = row.get_ref(1)?.as_str()?;
        // Preserve a local rename when the original backup is imported again.
        let uuid = format!("pastedepot-win-{:x}", Sha256::digest(name.as_bytes()));
        let local = if let Some(id) = find.query_row([&uuid], |r| r.get(0)).optional()? {
            id
        } else if let Some(id) = names.get(name) {
            *id
        } else {
            added += 1;
            insert.query_row(params![name, icon(row.get_ref(2)?.as_str()?), uuid], |r| {
                r.get(0)
            })?
        };
        map.insert(original.to_string(), local);
    }
    Ok((map, added))
}

// Path::file_name on Unix does not understand Windows separators. Do not
// resolve, canonicalize or open any path supplied by an archive.
pub(super) fn file_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}
