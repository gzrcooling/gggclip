//! PasteDepot Windows uses .NET BinaryWriter, not the macOS SQLite format.
//! Stage validated rows privately so only a complete backup reaches the merge.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, Statement, params};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, Read, Take},
    path::Path,
};

const SIGNATURE: &[u8] = b"PasteDepot Windows Backup\0";
const KINDS: [&str; 6] = ["text", "image", "link", "file", "color", "html"];
const MAX_TEXT: usize = 16 * 1024 * 1024;
const MAX_PNG: usize = 32 * 1024 * 1024;

pub(super) fn read(path: &Path) -> Result<Connection> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    ensure!(size <= 8 * 1024 * 1024 * 1024, "Windows 备份超过 8 GB");
    let mut reader = Reader(BufReader::new(file).take(size));
    ensure!(
        reader.bytes::<{ SIGNATURE.len() }>()? == SIGNATURE,
        "不是 PasteDepot Windows 备份"
    );
    let version = reader.i32()?;
    ensure!(matches!(version, 1 | 2), "不支持此 Windows 备份版本");
    reader
        .decode(version)
        .context("PasteDepot Windows 备份不完整或内容已损坏")
}

struct Reader(Take<BufReader<File>>);

impl Reader {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut buf = [0; N];
        self.0.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.bytes()?))
    }

    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.bytes()?))
    }

    fn flag(&mut self) -> Result<bool> {
        let [n] = self.bytes()?;
        ensure!(n <= 1, "无效的布尔值");
        Ok(n == 1)
    }

    fn count(&mut self, min_bytes: u64) -> Result<i32> {
        let n = self.i32()?;
        ensure!(
            (0..=10_000_000).contains(&n) && n as u64 <= self.0.limit() / min_bytes,
            "备份记录数异常"
        );
        Ok(n)
    }

    fn payload(&mut self, len: i32, max: usize) -> Result<Vec<u8>> {
        let len = usize::try_from(len)?;
        ensure!(
            len <= max && len as u64 <= self.0.limit(),
            "备份字段长度异常"
        );
        let mut bytes = vec![0; len];
        self.0.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn text(&mut self, max: usize) -> Result<String> {
        // The original writer prefixes UTF-8 with a fixed-width byte count.
        let len = self.i32()?;
        Ok(String::from_utf8(self.payload(len, max)?)?)
    }

    fn decode(&mut self, version: i32) -> Result<Connection> {
        // SQLite's empty filename creates a private, automatically deleted
        // temporary database. No collection of large PNGs is retained in RAM.
        let mut db = Connection::open("")?;
        db.execute_batch(
            "PRAGMA foreign_keys=ON;
             PRAGMA trusted_schema=OFF;
             CREATE TABLE collections(id INTEGER PRIMARY KEY CHECK(id>0),name TEXT NOT NULL UNIQUE,icon TEXT NOT NULL);
             CREATE TABLE clips(id INTEGER PRIMARY KEY CHECK(id>0),digest TEXT NOT NULL UNIQUE,
               kind TEXT NOT NULL,content TEXT NOT NULL,image BLOB,source TEXT NOT NULL,
               captured INTEGER NOT NULL,pinned INTEGER NOT NULL,title TEXT NOT NULL,
               share_path TEXT NOT NULL,history_hidden INTEGER NOT NULL);
             CREATE TABLE memberships(clip_id INTEGER NOT NULL REFERENCES clips(id),
               collection_id INTEGER NOT NULL REFERENCES collections(id),PRIMARY KEY(clip_id,collection_id));"
        )?;
        let tx = db.transaction()?;
        {
            let mut collections = tx.prepare("INSERT INTO collections VALUES(?,?,?)")?;
            for _ in 0..self.count(12)? {
                let id = self.i64()?;
                let name = self.text(MAX_TEXT)?;
                let icon = if version == 2 {
                    self.text(32 * 3)?
                } else {
                    String::new()
                };
                ensure!(
                    !name.trim().is_empty() && icon.encode_utf16().count() <= 32,
                    "无效的分类"
                );
                collections.execute(params![id, name, icon])?;
            }
            let mut clips = tx.prepare("INSERT INTO clips VALUES(?,?,?,?,?,?,?,?,?,?,?)")?;
            for _ in 0..self.count(34)? {
                self.clip(version, &mut clips)?;
            }
            let mut memberships = tx.prepare("INSERT INTO memberships VALUES(?,?)")?;
            for _ in 0..self.count(16)? {
                memberships.execute([self.i64()?, self.i64()?])?;
            }
        }
        ensure!(self.0.limit() == 0, "备份包含多余数据");
        tx.commit()?;
        Ok(db)
    }

    fn clip(&mut self, version: i32, insert: &mut Statement<'_>) -> Result<()> {
        let id = self.i64()?;
        let [index] = self.bytes()?;
        let kind = *KINDS.get(index as usize).context("未知片段类型")?;
        let digest = self.text(50)?;
        let text = self.text(MAX_TEXT)?;
        let source = self.text(MAX_TEXT)?;
        let captured = self.i64()?;
        ensure!(
            (-62_135_596_800_000..=253_402_300_799_999).contains(&captured),
            "无效的片段日期"
        );
        let pinned = self.flag()?;
        let size = self.i32()?;
        let image = if kind == "image" {
            let bytes = self.payload(size, MAX_PNG)?;
            ensure!(valid_png(&bytes), "无效的 PNG 图片");
            Some(bytes)
        } else {
            ensure!(size == -1, "非图片片段包含图片");
            None
        };
        let (title, path, hidden) = if version == 2 {
            (self.text(160 * 3)?, self.text(32767 * 3)?, self.flag()?)
        } else {
            (String::new(), String::new(), false)
        };
        ensure!(title.encode_utf16().count() <= 160, "片段名称过长");
        ensure!(kind != "file" || valid_path(&text), "无效的原文件路径");
        ensure!(
            path.is_empty() || (kind == "link" && valid_path(&path)),
            "无效的共享路径"
        );

        let mut sha = Sha256::new();
        if let Some(img) = &image {
            sha.update(img);
        } else {
            sha.update(kind);
            sha.update([0]);
            sha.update(&text);
        }
        ensure!(
            digest == format!("{kind}:{}", STANDARD.encode(sha.finalize())),
            "片段校验失败"
        );
        insert.execute(params![
            id, digest, kind, text, image, source, captured, pinned, title, path, hidden
        ])?;
        Ok(())
    }
}

fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.encode_utf16().count() <= 32767
        && !path
            .chars()
            .any(|c| c < ' ' || matches!(c, '"' | '<' | '>' | '|'))
}

// Match PasteDepot's PNG envelope limits before the data is sent to any
// decoder. IEND must terminate the blob, with no trailing clipboard padding.
fn valid_png(bytes: &[u8]) -> bool {
    if bytes.len() < 45 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return false;
    }
    let word = |p: &[u8]| u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
    let (w, h) = (word(&bytes[16..]), word(&bytes[20..]));
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) || w * h > 16 * 1024 * 1024 {
        return false;
    }
    let mut remaining = &bytes[33..];
    let mut data = false;
    while remaining.len() >= 12 {
        let size = word(remaining) as usize;
        if size > remaining.len() - 12 {
            return false;
        }
        let kind = &remaining[4..8];
        remaining = &remaining[12 + size..];
        if kind == b"IEND" {
            return data && size == 0 && remaining.is_empty();
        }
        data |= kind == b"IDAT" && size > 0;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Draft, store::Store};
    use std::fs;

    // Fixed digests and the tiny PNG match the Windows BackupChecks examples.
    const TEXT: &str = "会议笔记 🧪";
    const FILE: &str = r"C:\Shared\笔记.txt";
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/l8QAAAAASUVORK5CYII=";

    fn string(bytes: &mut Vec<u8>, s: &str) {
        bytes.extend((s.len() as i32).to_le_bytes());
        bytes.extend(s.as_bytes());
    }

    fn fixture(version: i32) -> Vec<u8> {
        let mut bytes = b"PasteDepot Windows Backup\0".to_vec();
        bytes.extend(version.to_le_bytes());
        bytes.extend(2_i32.to_le_bytes());
        for (id, name, icon) in [(3_i64, "测试分类", "image"), (7, "另一个分类", "")] {
            bytes.extend(id.to_le_bytes());
            string(&mut bytes, name);
            if version == 2 {
                string(&mut bytes, icon);
            }
        }
        bytes.extend(4_i32.to_le_bytes());
        for (id, kind, digest, content) in [
            (
                8_i64,
                0,
                "text:lWBZjR2/AesGUM7Y8cdpapfx2Y1AfhmBQVBlWd0n74U=",
                TEXT,
            ),
            (
                10,
                1,
                "image:x4CGqHlaVqzPbXTDBO8cxH6ia1+tBsgLFqbJySTt7+k=",
                "1 × 1",
            ),
            (
                11,
                2,
                "link:kR4EoJ7q5f62ktCnEZ9UHrn3d4NuBIkESvF0cmdZEj8=",
                "https://example.invalid/note",
            ),
            (
                14,
                3,
                "file:Ob9cdoKzA6gmYWINXj7eqZQSyOqkNNOS4bxc0j+b41g=",
                FILE,
            ),
        ] {
            bytes.extend(id.to_le_bytes());
            bytes.push(kind);
            for s in [digest, content, "ExampleEditor"] {
                string(&mut bytes, s);
            }
            bytes.extend(1_700_000_000_123_i64.to_le_bytes());
            bytes.push(u8::from(id == 8));
            if id == 10 {
                let png = STANDARD.decode(PNG).unwrap();
                bytes.extend((png.len() as i32).to_le_bytes());
                bytes.extend(png);
            } else {
                bytes.extend((-1_i32).to_le_bytes());
            }
            if version == 2 {
                string(&mut bytes, if id == 10 { "测试图片名称" } else { "" });
                string(&mut bytes, if id == 11 { FILE } else { "" });
                bytes.push(u8::from(id == 10));
            }
        }
        bytes.extend(3_i32.to_le_bytes());
        for (clip, collection) in [(8_i64, 3_i64), (8, 7), (10, 3)] {
            bytes.extend(clip.to_le_bytes());
            bytes.extend(collection.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn windows_v1_and_v2_memberships_metadata_and_repeated_import() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("旧版.PasteDepotWinBackup");
        for version in [1, 2] {
            fs::write(&path, fixture(version))?;
            let mut store = Store::open(Path::new(":memory:"))?;
            store.import(&path)?;
            assert_eq!(store.import(&path)?, (0, 0));
            let count = |sql| store.db.query_row(sql, [], |r| r.get::<_, i64>(0));
            assert_eq!(count("SELECT count(*) FROM categories WHERE id<>0")?, 2);
            assert_eq!(count("SELECT count(*) FROM clips WHERE kind='text'")?, 3);
            assert_eq!(
                count("SELECT count(*) FROM clips WHERE kind='image' AND category=0")?,
                i64::from(version == 1)
            );
            assert_eq!(count("SELECT count(*) FROM images")?, 1);
            let id = count("SELECT id FROM clips WHERE kind='image' AND category<>0")?;
            let clip = store.detail(id, "")?.clip;
            assert_eq!(clip.captured_at, 1_700_000_000_123);
            assert_eq!(clip.source_id.as_deref(), Some("ExampleEditor"));
            assert_eq!(
                clip.title.as_deref().unwrap_or_default(),
                if version == 2 {
                    "测试图片名称"
                } else {
                    ""
                }
            );
            assert_eq!(store.image_bytes(id)?, STANDARD.decode(PNG)?);
            let link = count("SELECT id FROM clips WHERE kind='link'")?;
            assert_eq!(
                store.detail(link, "")?.clip.share_path.as_deref(),
                (version == 2).then_some(FILE)
            );
            let file = count("SELECT id FROM clips WHERE kind='file'")?;
            let detail = store.detail(file, "")?;
            assert_eq!(detail.text, FILE);
            assert_eq!(detail.clip.preview, "笔记.txt");
            let category = store
                .categories()?
                .into_iter()
                .find(|c| c.name == "测试分类")
                .unwrap();
            assert_eq!(category.id, clip.category);
            assert_eq!(category.icon, if version == 2 { "photo" } else { "auto" });
            let text = store.detail(
                count("SELECT id FROM clips WHERE category=0 AND kind='text'")?,
                "",
            )?;
            assert!(text.clip.pinned);
            assert_eq!(text.text, TEXT);
        }
        Ok(())
    }

    #[test]
    fn windows_duplicate_import_retains_local_titles_sources_and_icons() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("merge.pastedepotwinbackup");
        fs::write(&path, fixture(2))?;
        let mut store = Store::open(Path::new(":memory:"))?;
        let cat = store.category(None, "测试分类", "#125555", "star")?;
        let id = store.capture(&Draft::plain(TEXT.into())?, Some("LocalEditor"))?;
        store.rename(id, "本机名称")?;
        assert_eq!(store.import(&path)?.1, 1);
        assert_eq!(store.import(&path)?, (0, 0));
        let clip = store.detail(id, "")?.clip;
        assert_eq!(clip.source_id.as_deref(), Some("LocalEditor"));
        assert_eq!(clip.title.as_deref(), Some("本机名称"));
        let category = store
            .categories()?
            .into_iter()
            .find(|c| c.id == cat)
            .unwrap();
        assert_eq!(category.icon, "star");
        assert_eq!(
            store
                .db
                .query_row("SELECT count(*) FROM clips WHERE category=?", [cat], |r| {
                    r.get::<_, usize>(0)
                })?,
            2
        );
        Ok(())
    }

    #[test]
    fn windows_invalid_lengths_digests_and_references_do_not_modify_history() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("invalid.pastedepotwinbackup");
        let mut store = Store::open(Path::new(":memory:"))?;
        let id = store.capture(&Draft::plain("现有记录".into())?, None)?;
        let good = fixture(2);
        let mut damaged = good.clone();
        let offset = good.windows(5).position(|b| b == b"text:").unwrap();
        damaged[offset + 5] ^= 1;
        let mut invalid_ref = good.clone();
        invalid_ref.truncate(good.len() - 8);
        invalid_ref.extend(999_i64.to_le_bytes());
        let mut invalid_size = good.clone();
        let start = SIGNATURE.len() + 4 + 4 + 8;
        invalid_size[start..start + 4].copy_from_slice(&i32::MAX.to_le_bytes());
        let mut extra = good.clone();
        extra.push(42);
        for bytes in [
            fixture(3),
            damaged,
            invalid_ref,
            invalid_size,
            extra,
            good[..good.len() - 1].to_vec(),
        ] {
            fs::write(&path, bytes)?;
            assert!(store.import(&path).is_err());
        }
        fs::write(&path, good)?;
        store.db.execute_batch("CREATE TRIGGER reject_image BEFORE INSERT ON clips WHEN NEW.kind='image' BEGIN SELECT RAISE(ABORT,'failure'); END;")?;
        assert!(store.import(&path).is_err());
        assert_eq!(store.detail(id, "")?.text, "现有记录");
        for sql in [
            "SELECT count(*) FROM categories WHERE id<>0",
            "SELECT count(*) FROM images",
            "SELECT count(*) FROM clips WHERE id<>1",
        ] {
            assert_eq!(store.db.query_row(sql, [], |r| r.get::<_, i64>(0))?, 0);
        }
        Ok(())
    }
}
