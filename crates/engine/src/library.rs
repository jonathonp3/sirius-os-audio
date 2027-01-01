//! Library roots, recursive scanning and track metadata.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::read_from_path;
use lofty::tag::{Accessor, ItemKey};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use walkdir::WalkDir;

use crate::error::{EngineError, Result};
use sirius_audio_protocol::library::{
    Album, AlbumsResult as ProtocolAlbumsResult, Artist, ArtistsResult as ProtocolArtistsResult,
};
use sirius_audio_protocol::methods::{ScanStatusResult, Track};

pub const SUPPORTED_EXTENSIONS: &[&str] = sirius_media::AUDIO_EXTENSIONS;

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

impl ScanReport {
    pub fn to_scan_status_result(&self) -> ScanStatusResult {
        ScanStatusResult {
            state: self.state.clone(),
            files_seen: self.files_seen,
            tracks_added: self.tracks_added,
            errors: self.errors,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackRow {
    pub id: i64,
    pub path: String,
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
    pub missing: bool,
    pub art_hash: Option<String>,
}

impl TrackRow {
    pub fn to_track(&self) -> Track {
        Track {
            id: self.id,
            path: self.path.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_artist: self.album_artist.clone(),
            track_no: self.track_no,
            disc_no: self.disc_no,
            year: self.year,
            genre: self.genre.clone(),
            duration_ms: self.duration_ms,
            format: self.format.clone(),
            sample_rate: self.sample_rate,
            channels: self.channels,
            bitrate: self.bitrate,
            missing: self.missing,
            art_id: self.art_hash.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AlbumRow {
    pub album_artist: String,
    pub album: String,
    pub track_count: i64,
    pub art_hash: Option<String>,
}

impl AlbumRow {
    pub fn to_album(&self) -> Album {
        Album {
            album_artist: self.album_artist.clone(),
            album: self.album.clone(),
            track_count: self.track_count,
            art_hash: self.art_hash.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ArtistRow {
    pub artist: String,
    pub track_count: i64,
}

impl ArtistRow {
    pub fn to_artist(&self) -> Artist {
        Artist {
            artist: self.artist.clone(),
            track_count: self.track_count,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub tracks: Vec<TrackRow>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlbumResult {
    pub albums: Vec<AlbumRow>,
    pub total: i64,
}

impl AlbumResult {
    pub fn to_albums_result(&self) -> ProtocolAlbumsResult {
        ProtocolAlbumsResult {
            albums: self.albums.iter().map(|row| row.to_album()).collect(),
            total: self.total,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ArtistResult {
    pub artists: Vec<ArtistRow>,
    pub total: i64,
}

impl ArtistResult {
    pub fn to_artists_result(&self) -> ProtocolArtistsResult {
        ProtocolArtistsResult {
            artists: self.artists.iter().map(|row| row.to_artist()).collect(),
            total: self.total,
        }
    }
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
    // Stored roots are canonical paths, but the folder may already have been
    // deleted from disk. Fall back to the stored path instead of failing.
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let path = canonical.to_string_lossy().to_string();
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM library_roots WHERE path = ?1)",
        params![path],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(false);
    }
    if purge {
        let ids: Vec<i64> = {
            let mut statement =
                conn.prepare("SELECT id FROM tracks WHERE path = ?1 OR path LIKE ?2")?;
            let rows = statement
                .query_map(params![path, root_pattern(&path)], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        let _ = delete_tracks(conn, &ids, false)?;
    }
    let removed = conn.execute("DELETE FROM library_roots WHERE path = ?1", params![path])? > 0;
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

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn cache_art(tag: Option<&lofty::tag::Tag>, art_dir: Option<&Path>) -> Option<String> {
    let tag = tag?;
    let picture = tag
        .pictures()
        .iter()
        .find(|picture| matches!(picture.pic_type(), PictureType::CoverFront))
        .or_else(|| tag.pictures().first())?;
    let hash = sha256_hex(picture.data());
    let art_dir = art_dir?;
    let extension = match picture.mime_type().map(|mime| mime.as_str()) {
        Some("image/png") => "png",
        Some("image/jpeg") | Some("image/jpg") => "jpg",
        _ => "bin",
    };
    std::fs::create_dir_all(art_dir).ok()?;
    let path = art_dir.join(format!("{hash}.{extension}"));
    if !path.exists() {
        std::fs::write(&path, picture.data()).ok()?;
    }
    Some(hash)
}

fn apply_webm_sidecar(path: &Path, meta: &mut TrackMeta) {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("track");
    let sidecar = path.with_file_name(format!("{name}.sirius.json"));
    let Ok(bytes) = std::fs::read(sidecar) else {
        return;
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return;
    };
    let text = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(ToString::to_string)
    };
    if let Some(title) = text("title") {
        meta.title = Some(title);
    }
    if let Some(artist) = text("artist") {
        meta.artist = Some(artist);
    }
    if let Some(album) = text("album") {
        meta.album = Some(album);
    }
    if let Some(album_artist) = text("album_artist") {
        meta.album_artist = Some(album_artist);
    }
    if let Some(genre) = text("genre") {
        meta.genre = Some(genre);
    }
    if let Some(track_no) = value.get("track_no").and_then(serde_json::Value::as_i64) {
        meta.track_no = Some(track_no);
    }
    if let Some(disc_no) = value.get("disc_no").and_then(serde_json::Value::as_i64) {
        meta.disc_no = Some(disc_no);
    }
    if let Some(year) = value.get("year").and_then(serde_json::Value::as_i64) {
        meta.year = Some(year);
    }
    if let Some(hash) = text("art_hash") {
        meta.art_hash = Some(hash);
    }
}

fn read_webm_meta(path: &Path) -> std::result::Result<TrackMeta, EngineError> {
    let metadata = std::fs::metadata(path)?;
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let basic =
        |title: Option<String>, duration_ms: i64, sample_rate: i64, channels: i64, bitrate: i64| {
            TrackMeta {
                title,
                artist: None,
                album: None,
                album_artist: None,
                track_no: None,
                disc_no: None,
                year: None,
                genre: None,
                duration_ms,
                format: "webm".into(),
                sample_rate,
                channels,
                bitrate,
                size: metadata.len().min(i64::MAX as u64) as i64,
                mtime,
                art_hash: None,
            }
        };
    let fallback_title = path
        .file_stem()
        .and_then(|value| value.to_str())
        .map(ToString::to_string);
    let Ok(file) = std::fs::File::open(path) else {
        return Ok(basic(fallback_title, 0, 0, 0, 0));
    };
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("webm");
    let probe = symphonia::default::get_probe().format(
        &hint,
        stream,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    );
    let Ok(probed) = probe else {
        return Ok(basic(fallback_title, 0, 0, 0, 0));
    };
    let format = probed.format;
    let Some(track) = format.default_track() else {
        return Ok(basic(fallback_title, 0, 0, 0, 0));
    };
    let sample_rate = track.codec_params.sample_rate.map(i64::from).unwrap_or(0);
    let channels = track
        .codec_params
        .channels
        .map(|channels| channels.count() as i64)
        .unwrap_or(0);
    let duration_ms = match (track.codec_params.n_frames, track.codec_params.time_base) {
        (Some(frames), Some(time_base)) => {
            frames as i64 * i64::from(time_base.numer) * 1000 / i64::from(time_base.denom).max(1)
        }
        (Some(frames), None) => {
            frames as i64 * 1000
                / i64::from(track.codec_params.sample_rate.unwrap_or(48_000)).max(1)
        }
        _ => 0,
    };
    let bitrate = if duration_ms > 0 {
        (metadata.len() as i64 * 8) / duration_ms.max(1)
    } else {
        0
    };
    let mut meta = basic(fallback_title, duration_ms, sample_rate, channels, bitrate);
    apply_webm_sidecar(path, &mut meta);
    Ok(meta)
}

fn read_meta(path: &Path, art_dir: Option<&Path>) -> std::result::Result<TrackMeta, EngineError> {
    let tagged = match read_from_path(path) {
        Ok(tagged) => tagged,
        Err(error) => {
            if path
                .extension()
                .and_then(|value| value.to_str())
                .map(|value| value.eq_ignore_ascii_case("webm"))
                .unwrap_or(false)
            {
                return read_webm_meta(path);
            }
            return Err(EngineError::Metadata(error.to_string()));
        }
    };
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
        art_hash: cache_art(tag, art_dir),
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

pub fn reset_library(conn: &Connection) -> Result<i64> {
    let tx = conn.unchecked_transaction()?;
    let removed: i64 = tx.query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))?;
    tx.execute("UPDATE queue_state SET current_entry_id = NULL", [])?;
    tx.execute("DELETE FROM queue_items", [])?;
    tx.execute("DELETE FROM playlist_entries", [])?;
    tx.execute("DELETE FROM tag_edits", [])?;
    tx.execute("DELETE FROM tracks", [])?;
    tx.execute("DELETE FROM library_roots", [])?;
    tx.commit()?;
    Ok(removed)
}

pub fn remove_missing(conn: &Connection) -> Result<i64> {
    let ids: Vec<i64> = {
        let mut statement = conn.prepare("SELECT id FROM tracks WHERE missing = 1")?;
        let rows = statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    if ids.is_empty() {
        return Ok(0);
    }
    delete_tracks(conn, &ids, false).map(|result| result.0)
}

pub fn delete_tracks(
    conn: &Connection,
    track_ids: &[i64],
    delete_files: bool,
) -> Result<(i64, Vec<String>)> {
    if track_ids.is_empty() {
        return Ok((0, Vec::new()));
    }
    let tx = conn.unchecked_transaction()?;
    let mut statement = tx.prepare("SELECT path FROM tracks WHERE id = ?1")?;
    let paths: Vec<String> = track_ids
        .iter()
        .filter_map(|id| {
            statement
                .query_row([id], |row| row.get::<_, String>(0))
                .ok()
        })
        .collect();
    drop(statement);
    let placeholders = track_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    tx.execute(
        &format!("UPDATE queue_state SET current_entry_id = NULL WHERE current_entry_id IN (SELECT entry_id FROM queue_items WHERE track_id IN ({placeholders}))"),
        rusqlite::params_from_iter(track_ids),
    )?;
    tx.execute(
        &format!("DELETE FROM queue_items WHERE track_id IN ({placeholders})"),
        rusqlite::params_from_iter(track_ids),
    )?;
    tx.execute(
        &format!("DELETE FROM playlist_entries WHERE track_id IN ({placeholders})"),
        rusqlite::params_from_iter(track_ids),
    )?;
    tx.execute(
        &format!("DELETE FROM tag_edits WHERE track_id IN ({placeholders})"),
        rusqlite::params_from_iter(track_ids),
    )?;
    let removed = tx.execute(
        &format!("DELETE FROM tracks WHERE id IN ({placeholders})"),
        rusqlite::params_from_iter(track_ids),
    )?;
    tx.commit()?;
    let mut failed = Vec::new();
    if delete_files {
        for path in paths {
            if std::fs::remove_file(&path).is_err() {
                failed.push(path);
            }
        }
    }
    Ok((removed as i64, failed))
}

/// All liked track IDs, ordered by track ID.
pub fn liked_ids(conn: &Connection) -> Result<Vec<i64>> {
    let mut statement = conn.prepare("SELECT track_id FROM track_likes ORDER BY track_id")?;
    let ids = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

/// Set the like state for the given tracks and return the full liked set.
///
/// Adding only inserts rows for tracks that exist; unknown IDs are skipped.
/// Existing likes keep their original `liked_at`. Removing is a no-op for
/// tracks that are not liked.
pub fn set_liked(conn: &Connection, track_ids: &[i64], liked: bool) -> Result<Vec<i64>> {
    let tx = conn.unchecked_transaction()?;
    if liked {
        let liked_at = now();
        let mut statement = tx.prepare(
            "INSERT OR IGNORE INTO track_likes (track_id, liked_at)
             SELECT id, ?1 FROM tracks WHERE id = ?2",
        )?;
        for track_id in track_ids {
            statement.execute(params![liked_at, track_id])?;
        }
    } else {
        let mut statement = tx.prepare("DELETE FROM track_likes WHERE track_id = ?1")?;
        for track_id in track_ids {
            statement.execute(params![track_id])?;
        }
    }
    let ids = liked_ids(&tx)?;
    tx.commit()?;
    Ok(ids)
}

pub fn duplicates(conn: &Connection) -> Result<Vec<Vec<TrackRow>>> {
    let mut statement = conn.prepare(
        "SELECT id,path,title,artist,album,album_artist,track_no,disc_no,year,genre,
                duration_ms,format,sample_rate,channels,bitrate,missing,art_hash
         FROM tracks WHERE missing = 0 ORDER BY artist COLLATE NOCASE, album COLLATE NOCASE, title COLLATE NOCASE",
    )?;
    let rows = statement
        .query_map([], track_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut groups: HashMap<String, Vec<TrackRow>> = HashMap::new();
    for row in rows {
        let key = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            row.title.clone().unwrap_or_default().to_lowercase(),
            row.artist.clone().unwrap_or_default().to_lowercase(),
            row.album.clone().unwrap_or_default().to_lowercase(),
            row.album_artist.clone().unwrap_or_default().to_lowercase(),
            row.disc_no.unwrap_or(0),
            row.track_no.unwrap_or(0),
            row.year.unwrap_or(0),
            row.duration_ms / 1000
        );
        groups.entry(key).or_default().push(row);
    }
    Ok(groups
        .into_values()
        .filter(|group| group.len() > 1)
        .collect())
}

pub fn scan(
    conn: &Connection,
    path: &Path,
    full: bool,
    art_dir: Option<&Path>,
) -> Result<ScanReport> {
    scan_with_progress(conn, path, full, art_dir, |_| {})
}

/// Scan with a callback invoked at the start, periodically and on completion.
pub fn scan_with_progress<F>(
    conn: &Connection,
    path: &Path,
    _full: bool,
    art_dir: Option<&Path>,
    mut progress: F,
) -> Result<ScanReport>
where
    F: FnMut(&ScanReport),
{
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
    progress(&report);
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
        if report.files_seen % 10 == 0 {
            progress(&report);
        }
        match read_meta(entry.path(), art_dir) {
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
    progress(&report);
    Ok(report)
}

#[allow(clippy::items_after_test_module)]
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
        let report = scan(&conn, &library, false, Some(&dir.path().join("art"))).unwrap();
        assert_eq!(report.files_seen, 1);
        assert_eq!(report.tracks_added, 1);
        assert_eq!(report.errors, 0);

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        scan(&conn, &library, false, Some(&dir.path().join("art"))).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);

        std::fs::remove_file(library.join("album").join("one.wav")).unwrap();
        scan(&conn, &library, false, Some(&dir.path().join("art"))).unwrap();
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
    #[test]
    fn searches_and_aggregates_albums_and_artists() {
        let (_dir, conn) = temp_db();
        for (path, title, artist, album, album_artist) in [
            ("/m/a.flac", "Alpha", "Artist A", "Album One", "Artist A"),
            ("/m/b.flac", "Beta", "Artist A", "Album One", "Artist A"),
            ("/m/c.flac", "Gamma", "Artist B", "Album Two", "Artist B"),
        ] {
            conn.execute(
                "INSERT INTO tracks (path,title,artist,album,album_artist,missing,added_at,updated_at)
                 VALUES (?1,?2,?3,?4,?5,0,1,1)",
                params![path,title,artist,album,album_artist],
            ).unwrap();
        }
        let found = search(&conn, "Beta", 10, 0).unwrap();
        assert_eq!(found.total, 1);
        assert_eq!(found.tracks[0].title.as_deref(), Some("Beta"));
        assert_eq!(search(&conn, "Artist", 1, 0).unwrap().tracks.len(), 1);
        assert_eq!(search(&conn, "Artist", 10, 0).unwrap().total, 3);
        let albums = albums(&conn, "Album", 10, 0).unwrap();
        assert_eq!(albums.total, 2);
        assert_eq!(albums.albums[0].track_count, 2);
        let artists = artists(&conn, "", 10, 0).unwrap();
        assert_eq!(artists.total, 2);
        assert_eq!(artists.artists[0].track_count, 2);
    }

    #[test]
    fn likes_persist_across_reload_and_are_idempotent() {
        let (dir, conn) = temp_db();
        for id in [1, 2, 3] {
            conn.execute(
                "INSERT INTO tracks (id,path,title,missing,added_at,updated_at)
                 VALUES (?1,?2,?3,0,1,1)",
                params![id, format!("/m/{id}.flac"), format!("Track {id}")],
            )
            .unwrap();
        }
        assert!(liked_ids(&conn).unwrap().is_empty());

        assert_eq!(set_liked(&conn, &[3, 1], true).unwrap(), vec![1, 3]);
        assert_eq!(set_liked(&conn, &[1], true).unwrap(), vec![1, 3]);
        assert_eq!(set_liked(&conn, &[1], false).unwrap(), vec![3]);
        assert_eq!(set_liked(&conn, &[3, 3], true).unwrap(), vec![3]);

        drop(conn);
        let conn = open_and_migrate(&dir.path().join("library.db")).unwrap();
        assert_eq!(liked_ids(&conn).unwrap(), vec![3]);
    }

    #[test]
    fn set_liked_skips_unknown_tracks_and_cascades_on_delete() {
        let (_dir, conn) = temp_db();
        conn.execute(
            "INSERT INTO tracks (id,path,title,missing,added_at,updated_at)
             VALUES (1,'/m/one.flac','One',0,1,1)",
            [],
        )
        .unwrap();

        assert_eq!(set_liked(&conn, &[1, 999], true).unwrap(), vec![1]);
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM track_likes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1);
        assert_eq!(set_liked(&conn, &[999], true).unwrap(), vec![1]);
        assert_eq!(set_liked(&conn, &[999], false).unwrap(), vec![1]);

        let (removed, _) = delete_tracks(&conn, &[1], false).unwrap();
        assert_eq!(removed, 1);
        assert!(liked_ids(&conn).unwrap().is_empty());
    }

    #[test]
    fn track_row_converts_to_protocol_track() {
        let row = TrackRow {
            id: 42,
            path: "/music/song.flac".to_string(),
            title: Some("Test Song".to_string()),
            artist: Some("Test Artist".to_string()),
            album: Some("Test Album".to_string()),
            album_artist: Some("Test Album Artist".to_string()),
            track_no: Some(1),
            disc_no: Some(1),
            year: Some(2024),
            genre: Some("Rock".to_string()),
            duration_ms: 180000,
            format: "flac".to_string(),
            sample_rate: 44100,
            channels: 2,
            bitrate: 1411,
            missing: false,
            art_hash: Some("abc123hash".to_string()),
        };

        let track = row.to_track();

        assert_eq!(track.id, 42);
        assert_eq!(track.path, "/music/song.flac");
        assert_eq!(track.title, Some("Test Song".to_string()));
        assert_eq!(track.artist, Some("Test Artist".to_string()));
        assert_eq!(track.album, Some("Test Album".to_string()));
        assert_eq!(track.album_artist, Some("Test Album Artist".to_string()));
        assert_eq!(track.track_no, Some(1));
        assert_eq!(track.disc_no, Some(1));
        assert_eq!(track.duration_ms, 180000);
        assert_eq!(track.format, "flac");
        assert_eq!(track.sample_rate, 44100);
        assert_eq!(track.channels, 2);
        assert_eq!(track.bitrate, 1411);
        assert!(!track.missing);
        assert_eq!(track.art_id, Some("abc123hash".to_string()));
    }

    #[test]
    fn scan_report_converts_to_scan_status_result() {
        let report = ScanReport {
            scan_id: 1,
            state: "completed".to_string(),
            files_seen: 10,
            tracks_added: 8,
            errors: 2,
        };

        let result = report.to_scan_status_result();

        assert_eq!(result.state, "completed");
        assert_eq!(result.files_seen, 10);
        assert_eq!(result.tracks_added, 8);
        assert_eq!(result.errors, 2);
    }

    #[test]
    fn album_row_converts_to_protocol_album() {
        let row = AlbumRow {
            album_artist: "Test Artist".to_string(),
            album: "Test Album".to_string(),
            track_count: 12,
            art_hash: Some("album_art_hash".to_string()),
        };

        let album = row.to_album();

        assert_eq!(album.album_artist, "Test Artist");
        assert_eq!(album.album, "Test Album");
        assert_eq!(album.track_count, 12);
        assert_eq!(album.art_hash, Some("album_art_hash".to_string()));
    }

    #[test]
    fn artist_row_converts_to_protocol_artist() {
        let row = ArtistRow {
            artist: "Test Artist".to_string(),
            track_count: 45,
        };

        let artist = row.to_artist();

        assert_eq!(artist.artist, "Test Artist");
        assert_eq!(artist.track_count, 45);
    }

    #[test]
    fn album_result_converts_to_protocol_albums_result() {
        let result = AlbumResult {
            albums: vec![
                AlbumRow {
                    album_artist: "Artist A".to_string(),
                    album: "Album One".to_string(),
                    track_count: 10,
                    art_hash: Some("hash1".to_string()),
                },
                AlbumRow {
                    album_artist: "Artist B".to_string(),
                    album: "Album Two".to_string(),
                    track_count: 8,
                    art_hash: None,
                },
            ],
            total: 2,
        };

        let protocol_result = result.to_albums_result();

        assert_eq!(protocol_result.total, 2);
        assert_eq!(protocol_result.albums.len(), 2);
        assert_eq!(protocol_result.albums[0].album, "Album One");
        assert_eq!(protocol_result.albums[0].track_count, 10);
        assert_eq!(protocol_result.albums[1].album, "Album Two");
        assert_eq!(protocol_result.albums[1].track_count, 8);
    }

    #[test]
    fn artist_result_converts_to_protocol_artists_result() {
        let result = ArtistResult {
            artists: vec![
                ArtistRow {
                    artist: "Artist A".to_string(),
                    track_count: 25,
                },
                ArtistRow {
                    artist: "Artist B".to_string(),
                    track_count: 15,
                },
            ],
            total: 2,
        };

        let protocol_result = result.to_artists_result();

        assert_eq!(protocol_result.total, 2);
        assert_eq!(protocol_result.artists.len(), 2);
        assert_eq!(protocol_result.artists[0].artist, "Artist A");
        assert_eq!(protocol_result.artists[0].track_count, 25);
        assert_eq!(protocol_result.artists[1].artist, "Artist B");
        assert_eq!(protocol_result.artists[1].track_count, 15);
    }
}

fn track_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TrackRow> {
    Ok(TrackRow {
        id: row.get(0)?,
        path: row.get(1)?,
        title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        album_artist: row.get(5)?,
        track_no: row.get(6)?,
        disc_no: row.get(7)?,
        year: row.get(8)?,
        genre: row.get(9)?,
        duration_ms: row.get::<_, Option<i64>>(10)?.unwrap_or(0),
        format: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
        sample_rate: row.get::<_, Option<i64>>(12)?.unwrap_or(0),
        channels: row.get::<_, Option<i64>>(13)?.unwrap_or(0),
        bitrate: row.get::<_, Option<i64>>(14)?.unwrap_or(0),
        missing: row.get::<_, i64>(15)? != 0,
        art_hash: row.get(16)?,
    })
}

fn like(query: &str) -> String {
    format!(
        "%{}%",
        query
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

pub fn search(conn: &Connection, query: &str, limit: i64, offset: i64) -> Result<SearchResult> {
    let limit = limit.clamp(1, 500);
    let offset = offset.max(0);
    let (total, tracks) = if query.trim().is_empty() {
        let total = conn.query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))?;
        let mut statement = conn.prepare(
            "SELECT id,path,title,artist,album,album_artist,track_no,disc_no,year,genre,
                    duration_ms,format,sample_rate,channels,bitrate,missing,art_hash
             FROM tracks ORDER BY artist COLLATE NOCASE, album COLLATE NOCASE,
                    disc_no, track_no, title COLLATE NOCASE LIMIT ?1 OFFSET ?2",
        )?;
        let rows = statement
            .query_map(params![limit, offset], track_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        (total, rows)
    } else {
        let pattern = like(query.trim());
        let total = conn.query_row(
            "SELECT COUNT(*) FROM tracks
             WHERE title LIKE ?1 ESCAPE '\\' OR artist LIKE ?1 ESCAPE '\\'
                OR album LIKE ?1 ESCAPE '\\' OR path LIKE ?1 ESCAPE '\\'",
            params![pattern],
            |row| row.get(0),
        )?;
        let mut statement = conn.prepare(
            "SELECT id,path,title,artist,album,album_artist,track_no,disc_no,year,genre,
                    duration_ms,format,sample_rate,channels,bitrate,missing,art_hash
             FROM tracks
             WHERE title LIKE ?1 ESCAPE '\\' OR artist LIKE ?1 ESCAPE '\\'
                OR album LIKE ?1 ESCAPE '\\' OR path LIKE ?1 ESCAPE '\\'
             ORDER BY artist COLLATE NOCASE, album COLLATE NOCASE,
                    disc_no, track_no, title COLLATE NOCASE LIMIT ?2 OFFSET ?3",
        )?;
        let rows = statement
            .query_map(params![pattern, limit, offset], track_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        (total, rows)
    };
    Ok(SearchResult { tracks, total })
}

pub fn albums(conn: &Connection, query: &str, limit: i64, offset: i64) -> Result<AlbumResult> {
    let limit = limit.clamp(1, 500);
    let offset = offset.max(0);
    let pattern = like(query.trim());
    let total = if query.trim().is_empty() {
        conn.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM tracks WHERE album IS NOT NULL
             GROUP BY COALESCE(album_artist, artist), album)",
            [],
            |row| row.get(0),
        )?
    } else {
        conn.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM tracks
             WHERE album IS NOT NULL AND album LIKE ?1 ESCAPE '\\'
             GROUP BY COALESCE(album_artist, artist), album)",
            params![pattern],
            |row| row.get(0),
        )?
    };
    let sql = format!(
        "SELECT COALESCE(album_artist, artist, '') AS album_artist, album,
                COUNT(*) AS track_count, MIN(art_hash)
         FROM tracks {}
           AND album IS NOT NULL AND COALESCE(album_artist, artist) IS NOT NULL
         GROUP BY COALESCE(album_artist, artist), album
         ORDER BY album_artist COLLATE NOCASE, album COLLATE NOCASE
         LIMIT ?1 OFFSET ?2",
        if query.trim().is_empty() {
            "WHERE 1=1"
        } else {
            "WHERE album LIKE ?3 ESCAPE '\\'"
        }
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = if query.trim().is_empty() {
        statement
            .query_map(params![limit, offset], |row| {
                Ok(AlbumRow {
                    album_artist: row.get(0)?,
                    album: row.get(1)?,
                    track_count: row.get(2)?,
                    art_hash: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        statement
            .query_map(params![limit, offset, pattern], |row| {
                Ok(AlbumRow {
                    album_artist: row.get(0)?,
                    album: row.get(1)?,
                    track_count: row.get(2)?,
                    art_hash: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    Ok(AlbumResult {
        albums: rows,
        total,
    })
}

pub fn artists(conn: &Connection, query: &str, limit: i64, offset: i64) -> Result<ArtistResult> {
    let limit = limit.clamp(1, 500);
    let offset = offset.max(0);
    let pattern = like(query.trim());
    let (total, artists) = if query.trim().is_empty() {
        let total = conn.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM tracks
             WHERE COALESCE(album_artist, artist) IS NOT NULL
             GROUP BY COALESCE(album_artist, artist))",
            [],
            |row| row.get(0),
        )?;
        let mut statement = conn.prepare(
            "SELECT COALESCE(album_artist, artist) AS artist, COUNT(*)
             FROM tracks WHERE COALESCE(album_artist, artist) IS NOT NULL
             GROUP BY COALESCE(album_artist, artist)
             ORDER BY artist COLLATE NOCASE LIMIT ?1 OFFSET ?2",
        )?;
        let rows = statement
            .query_map(params![limit, offset], |row| {
                Ok(ArtistRow {
                    artist: row.get(0)?,
                    track_count: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        (total, rows)
    } else {
        let total = conn.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM tracks
             WHERE COALESCE(album_artist, artist) LIKE ?1 ESCAPE '\\'
             GROUP BY COALESCE(album_artist, artist))",
            params![pattern],
            |row| row.get(0),
        )?;
        let mut statement = conn.prepare(
            "SELECT COALESCE(album_artist, artist) AS artist, COUNT(*)
             FROM tracks WHERE COALESCE(album_artist, artist) LIKE ?1 ESCAPE '\\'
             GROUP BY COALESCE(album_artist, artist)
             ORDER BY artist COLLATE NOCASE LIMIT ?2 OFFSET ?3",
        )?;
        let rows = statement
            .query_map(params![pattern, limit, offset], |row| {
                Ok(ArtistRow {
                    artist: row.get(0)?,
                    track_count: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        (total, rows)
    };
    Ok(ArtistResult { artists, total })
}

pub fn track(conn: &Connection, id: i64) -> Result<Option<TrackRow>> {
    Ok(conn
        .query_row(
            "SELECT id,path,title,artist,album,album_artist,track_no,disc_no,year,genre,
                    duration_ms,format,sample_rate,channels,bitrate,missing,art_hash
             FROM tracks WHERE id = ?1",
            params![id],
            track_row,
        )
        .optional()?)
}
