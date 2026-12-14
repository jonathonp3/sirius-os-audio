//! Library roots, recursive scanning and track metadata.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::read_from_path;
use lofty::tag::{Accessor, ItemKey};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use walkdir::WalkDir;

use crate::error::{EngineError, Result};

pub const SUPPORTED_EXTENSIONS: &[&str] = &["flac", "mp3", "ogg", "opus", "wav", "m4a", "aac"];

#[derive(Debug, Clone, Serialize)]
pub struct LibraryRoot {
    pub id: i64,
    pub path: String,
    pub added_at: i64,
    pub track_count: i64,
}

#[derive(Debug, Clone, Default)]
pub struct TrackMeta {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub year: Option<i64>,
    pub genre: Option<String>,
    pub duration_ms: i64,
    pub format: String,
    pub sample_rate: i64,
    pub channels: i64,
    pub bitrate: i64,
    pub size: i64,
    pub mtime: i64,
    pub art_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanReport {
    pub scan_id: i64,
    pub state: String,
    pub files_seen: i64,
    pub tracks_added: i64,
    pub errors: i64,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn canonical_root(path: &Path) -> Result<PathBuf> {
    let canonical = path
        .canonicalize()
        .map_err(|_| EngineError::InvalidPath(path.display().to_string()))?;
    if !canonical.is_dir() {
        return Err(EngineError::InvalidPath(format!(
            "{} is not a directory",
            canonical.display()
        )));
    }
    Ok(canonical)
}

fn root_pattern(root: &str) -> String {
    format!("{}/%", root.trim_end_matches('/'))
}

pub fn add_root(conn: &Connection, path: &Path) -> Result<LibraryRoot> {
    let canonical = canonical_root(path)?;
    let path = canonical.to_string_lossy().to_string();
    conn.execute(
        "INSERT OR IGNORE INTO library_roots (path, added_at) VALUES (?1, ?2)",
        params![path, now()],
    )?;
    let root = conn.query_row(
        "SELECT id, path, added_at FROM library_roots WHERE path = ?1",
        params![path],
        |row| {
            Ok(LibraryRoot {
                id: row.get(0)?,
                path: row.get(1)?,
                added_at: row.get(2)?,
                track_count: 0,
            })
        },
    )?;
    root_count(conn, root)
}

fn root_count(conn: &Connection, mut root: LibraryRoot) -> Result<LibraryRoot> {
    root.track_count = conn.query_row(
        "SELECT COUNT(*) FROM tracks WHERE path = ?1 OR path LIKE ?2",
        params![root.path, root_pattern(&root.path)],
        |row| row.get(0),
    )?;
    Ok(root)
}

pub fn list_roots(conn: &Connection) -> Result<Vec<LibraryRoot>> {
    let mut statement = conn.prepare(
        "SELECT r.id, r.path, r.added_at,
                (SELECT COUNT(*) FROM tracks t
                 WHERE t.path = r.path OR t.path LIKE r.path || '/%')
         FROM library_roots r ORDER BY r.path COLLATE NOCASE",
    )?;
    let roots = statement
        .query_map([], |row| {
            Ok(LibraryRoot {
                id: row.get(0)?,
                path: row.get(1)?,
                added_at: row.get(2)?,
                track_count: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(roots)
}

pub fn remove_root(conn: &Connection, path: &Path, purge: bool) -> Result<bool> {
    let canonical = path
        .canonicalize()
        .map_err(|_| EngineError::InvalidPath(path.display().to_string()))?;
    let path = canonical.to_string_lossy().to_string();
    let tx = conn.unchecked_transaction()?;
    let removed = tx.execute("DELETE FROM library_roots WHERE path = ?1", params![path])? > 0;
    if removed && purge {
        tx.execute(
            "DELETE FROM tracks WHERE path = ?1 OR path LIKE ?2",
            params![path, root_pattern(&path)],
        )?;
    }
    tx.commit()?;
    Ok(removed)
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .filter(|value| SUPPORTED_EXTENSIONS.contains(&value.as_str()))
}

fn normalize(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn number(value: &str) -> Option<i64> {
    value.trim().parse::<i64>().ok()
}

fn read_meta(path: &Path) -> std::result::Result<TrackMeta, EngineError> {
    let tagged = read_from_path(path).map_err(|error| EngineError::Metadata(error.to_string()))?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let properties = tagged.properties();
    let metadata = std::fs::metadata(path)?;
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let get = |key: ItemKey| {
        tag.and_then(|tag| tag.get_string(&key))
            .map(ToString::to_string)
    };
    let duration_ms = properties.duration().as_millis().min(i64::MAX as u128) as i64;
    Ok(TrackMeta {
        title: normalize(get(ItemKey::TrackTitle).as_deref()),
        artist: normalize(get(ItemKey::TrackArtist).as_deref()),
        album: normalize(get(ItemKey::AlbumTitle).as_deref()),
        album_artist: normalize(get(ItemKey::AlbumArtist).as_deref()),
        track_no: tag.and_then(|tag| tag.track()).map(i64::from),
        disc_no: tag
            .and_then(|tag| tag.get_string(&ItemKey::DiscNumber))
            .and_then(number),
        year: tag.and_then(|tag| tag.year()).map(i64::from),
        genre: normalize(get(ItemKey::Genre).as_deref()),
        duration_ms,
        format: path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("unknown")
            .to_ascii_lowercase(),
        sample_rate: properties.sample_rate().map(i64::from).unwrap_or(0),
        channels: properties.channels().map(i64::from).unwrap_or(0),
        bitrate: properties.audio_bitrate().map(i64::from).unwrap_or(0),
        size: metadata.len().min(i64::MAX as u64) as i64,
        mtime,
        art_hash: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn upsert_track(conn: &Connection, path: &Path, meta: &TrackMeta) -> Result<bool> {
    let path = path.to_string_lossy().to_string();
    let exists = conn
        .query_row(
            "SELECT 1 FROM tracks WHERE path = ?1",
            params![path],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    let timestamp = now();
    conn.execute(
        "INSERT INTO tracks
         (path, title, artist, album, album_artist, track_no, disc_no, year, genre,
          duration_ms, format, sample_rate, channels, bitrate, size, mtime, art_hash,
          missing, added_at, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,0,?18,?18)
         ON CONFLICT(path) DO UPDATE SET
           title=excluded.title, artist=excluded.artist, album=excluded.album,
           album_artist=excluded.album_artist, track_no=excluded.track_no,
           disc_no=excluded.disc_no, year=excluded.year, genre=excluded.genre,
           duration_ms=excluded.duration_ms, format=excluded.format,
           sample_rate=excluded.sample_rate, channels=excluded.channels,
           bitrate=excluded.bitrate, size=excluded.size, mtime=excluded.mtime,
           art_hash=excluded.art_hash, missing=0, updated_at=excluded.updated_at",
        params![
            path,
            meta.title,
            meta.artist,
            meta.album,
            meta.album_artist,
            meta.track_no,
            meta.disc_no,
            meta.year,
            meta.genre,
            meta.duration_ms,
            meta.format,
            meta.sample_rate,
            meta.channels,
            meta.bitrate,
            meta.size,
            meta.mtime,
            meta.art_hash,
            timestamp
        ],
    )?;
    Ok(!exists)
}

pub fn scan(conn: &Connection, path: &Path, _full: bool) -> Result<ScanReport> {
    let root = canonical_root(path)?;
    let root_text = root.to_string_lossy().to_string();
    add_root(conn, &root)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE tracks SET missing = 1 WHERE path = ?1 OR path LIKE ?2",
        params![root_text, root_pattern(&root_text)],
    )?;
    let mut report = ScanReport {
        scan_id: now(),
        state: "running".to_string(),
        files_seen: 0,
        tracks_added: 0,
        errors: 0,
    };
    for entry in WalkDir::new(&root).follow_links(false) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                report.errors += 1;
                continue;
            }
        };
        if !entry.file_type().is_file() || entry.file_type().is_symlink() {
            continue;
        }
        if extension(entry.path()).is_none() {
            continue;
        }
        report.files_seen += 1;
        match read_meta(entry.path()) {
            Ok(meta) => match upsert_track(&tx, entry.path(), &meta) {
                Ok(added) => {
                    if added {
                        report.tracks_added += 1;
                    }
                }
                Err(_) => report.errors += 1,
            },
            Err(_) => report.errors += 1,
        }
    }
    tx.commit()?;
    report.state = "complete".to_string();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_and_migrate;
    use std::io::Write;
    use tempfile::TempDir;

    fn wav(path: &Path) {
        let samples = 8_000u32;
        let data_len = samples * 2;
        let mut file = std::fs::File::create(path).unwrap();
        file.write_all(b"RIFF").unwrap();
        file.write_all(&(36 + data_len).to_le_bytes()).unwrap();
        file.write_all(b"WAVEfmt ").unwrap();
        file.write_all(&16u32.to_le_bytes()).unwrap();
        file.write_all(&1u16.to_le_bytes()).unwrap();
        file.write_all(&1u16.to_le_bytes()).unwrap();
        file.write_all(&8_000u32.to_le_bytes()).unwrap();
        file.write_all(&16_000u32.to_le_bytes()).unwrap();
        file.write_all(&2u16.to_le_bytes()).unwrap();
        file.write_all(&16u16.to_le_bytes()).unwrap();
        file.write_all(b"data").unwrap();
        file.write_all(&data_len.to_le_bytes()).unwrap();
        file.write_all(&vec![0u8; data_len as usize]).unwrap();
    }

    fn temp_db() -> (TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = open_and_migrate(&dir.path().join("library.db")).unwrap();
        (dir, conn)
    }

    #[test]
    fn roots_scan_upsert_and_missing() {
        let (dir, conn) = temp_db();
        let library = dir.path().join("music");
        std::fs::create_dir_all(library.join("album")).unwrap();
        wav(&library.join("album").join("one.wav"));
        std::fs::write(library.join("notes.txt"), "ignore").unwrap();

        let root = add_root(&conn, &library).unwrap();
        assert_eq!(root.path, library.canonicalize().unwrap().to_string_lossy());
        assert_eq!(list_roots(&conn).unwrap().len(), 1);
        let report = scan(&conn, &library, false).unwrap();
        assert_eq!(report.files_seen, 1);
        assert_eq!(report.tracks_added, 1);
        assert_eq!(report.errors, 0);

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        scan(&conn, &library, false).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);

        std::fs::remove_file(library.join("album").join("one.wav")).unwrap();
        scan(&conn, &library, false).unwrap();
        let missing: i64 = conn
            .query_row("SELECT missing FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(missing, 1);

        assert!(remove_root(&conn, &library, true).unwrap());
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }
}
