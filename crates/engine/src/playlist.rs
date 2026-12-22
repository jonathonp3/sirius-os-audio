//! Playlist CRUD and atomic M3U8 export.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use sirius_media::{M3uEntry, M3uError, M3uWriteOptions, write_m3u8};

use crate::error::{EngineError, Result};
use crate::library;
use crate::queue;
use sirius_audio_protocol::playlist::{
    PlaylistCreateResult, PlaylistEntry, PlaylistExportResult, PlaylistGetResult,
    PlaylistListResult, PlaylistSummary,
};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn list_entries(conn: &Connection, playlist_id: i64) -> Result<Vec<(i64, i64)>> {
    let mut statement = conn.prepare(
        "SELECT entry_id, track_id FROM playlist_entries
         WHERE playlist_id = ?1 ORDER BY position",
    )?;
    let rows = statement
        .query_map(params![playlist_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn write_order(conn: &Connection, playlist_id: i64, order: &[(i64, i64)]) -> Result<()> {
    conn.execute(
        "UPDATE playlist_entries SET position = -position - 1 WHERE playlist_id = ?1",
        params![playlist_id],
    )?;
    for (index, (entry_id, _)) in order.iter().enumerate() {
        conn.execute(
            "UPDATE playlist_entries SET position = ?1 WHERE entry_id = ?2 AND playlist_id = ?3",
            params![index as i64, entry_id, playlist_id],
        )?;
    }
    Ok(())
}

fn summary(conn: &Connection, id: i64) -> Result<PlaylistSummary> {
    conn.query_row(
        "SELECT p.id, p.name, COUNT(e.entry_id), p.updated_at
         FROM playlists p LEFT JOIN playlist_entries e ON e.playlist_id = p.id
         WHERE p.id = ?1 GROUP BY p.id",
        params![id],
        |row| {
            Ok(PlaylistSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                count: row.get(2)?,
                updated_at: row.get(3)?,
            })
        },
    )
    .optional()?
    .ok_or(EngineError::PlaylistNotFound(id))
}

fn build_get(conn: &Connection, id: i64) -> Result<PlaylistGetResult> {
    let (name,): (String,) = conn
        .query_row(
            "SELECT name FROM playlists WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?,)),
        )
        .optional()?
        .ok_or(EngineError::PlaylistNotFound(id))?;
    let mut entries = Vec::new();
    for (position, (entry_id, track_id)) in list_entries(conn, id)?.into_iter().enumerate() {
        let Some(track) = library::track(conn, track_id)? else {
            return Err(EngineError::TrackNotFound(track_id));
        };
        entries.push(PlaylistEntry {
            entry_id,
            position: position as i64,
            track_id,
            track: track.to_track(),
        });
    }
    Ok(PlaylistGetResult { id, name, entries })
}

pub fn playlist_list(conn: &Connection) -> Result<PlaylistListResult> {
    let mut statement = conn.prepare(
        "SELECT p.id, p.name, COUNT(e.entry_id), p.updated_at
         FROM playlists p LEFT JOIN playlist_entries e ON e.playlist_id = p.id
         GROUP BY p.id ORDER BY p.name COLLATE NOCASE",
    )?;
    let playlists = statement
        .query_map([], |row| {
            Ok(PlaylistSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                count: row.get(2)?,
                updated_at: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(PlaylistListResult { playlists })
}

pub fn playlist_get(conn: &Connection, id: i64) -> Result<PlaylistGetResult> {
    build_get(conn, id)
}

pub fn playlist_create(conn: &Connection, name: &str) -> Result<PlaylistCreateResult> {
    let name = name.trim();
    if name.is_empty() {
        return Err(EngineError::InvalidPath("playlist name is empty".into()));
    }
    let timestamp = now();
    if conn
        .execute(
            "INSERT INTO playlists (name, created_at, updated_at) VALUES (?1, ?2, ?2)",
            params![name, timestamp],
        )
        .is_err()
    {
        return Err(EngineError::PlaylistExists(name.to_string()));
    }
    let id = conn.last_insert_rowid();
    Ok(PlaylistCreateResult {
        id,
        name: name.to_string(),
    })
}

pub fn playlist_create_from_queue(conn: &Connection, name: &str) -> Result<PlaylistGetResult> {
    let queue = queue::queue_get(conn)?;
    let track_ids: Vec<i64> = queue.items.iter().map(|item| item.track_id).collect();
    if track_ids.is_empty() {
        return Err(EngineError::InvalidPath("queue is empty".into()));
    }
    let created = playlist_create(conn, name)?;
    match playlist_add(conn, created.id, &track_ids, None) {
        Ok(playlist) => Ok(playlist),
        Err(error) => {
            let _ = playlist_delete(conn, created.id);
            Err(error)
        }
    }
}

pub fn playlist_rename(conn: &Connection, id: i64, name: &str) -> Result<PlaylistCreateResult> {
    let name = name.trim();
    if name.is_empty() {
        return Err(EngineError::InvalidPath("playlist name is empty".into()));
    }
    let changed = conn
        .execute(
            "UPDATE playlists SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![name, now(), id],
        )
        .map_err(|_| EngineError::PlaylistExists(name.to_string()))?;
    if changed == 0 {
        return Err(EngineError::PlaylistNotFound(id));
    }
    Ok(PlaylistCreateResult {
        id,
        name: name.to_string(),
    })
}

pub fn playlist_delete(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn.execute("DELETE FROM playlists WHERE id = ?1", params![id])? > 0)
}

pub fn playlist_add(
    conn: &Connection,
    playlist_id: i64,
    track_ids: &[i64],
    position: Option<i64>,
) -> Result<PlaylistGetResult> {
    for track_id in track_ids {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
            params![track_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(EngineError::TrackNotFound(*track_id));
        }
    }
    let tx = conn.unchecked_transaction()?;
    let old = list_entries(&tx, playlist_id)?;
    if !old.is_empty() && summary(&tx, playlist_id).is_err() {
        return Err(EngineError::PlaylistNotFound(playlist_id));
    }
    let insert_at = position
        .unwrap_or(old.len() as i64)
        .clamp(0, old.len() as i64) as usize;
    tx.execute(
        "UPDATE playlist_entries SET position = position + 1000000 WHERE playlist_id = ?1",
        params![playlist_id],
    )?;
    let mut new_entries = Vec::new();
    for (index, track_id) in track_ids.iter().enumerate() {
        tx.execute(
            "INSERT INTO playlist_entries (playlist_id, position, track_id, added_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![playlist_id, 2000000i64 + index as i64, track_id, now()],
        )?;
        new_entries.push((tx.last_insert_rowid(), *track_id));
    }
    let mut order = Vec::new();
    let mut old = old.into_iter();
    for _ in 0..insert_at {
        if let Some(item) = old.next() {
            order.push(item);
        }
    }
    order.extend(new_entries);
    order.extend(old);
    write_order(&tx, playlist_id, &order)?;
    tx.execute(
        "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
        params![now(), playlist_id],
    )?;
    tx.commit()?;
    build_get(conn, playlist_id)
}

pub fn playlist_remove(
    conn: &Connection,
    playlist_id: i64,
    entry_ids: &[i64],
) -> Result<PlaylistGetResult> {
    let tx = conn.unchecked_transaction()?;
    let mut order = list_entries(&tx, playlist_id)?;
    for entry_id in entry_ids {
        if !order.iter().any(|(id, _)| id == entry_id) {
            return Err(EngineError::InvalidPath(format!(
                "entry {entry_id} is not in playlist {playlist_id}"
            )));
        }
        tx.execute(
            "DELETE FROM playlist_entries WHERE entry_id = ?1 AND playlist_id = ?2",
            params![entry_id, playlist_id],
        )?;
    }
    order.retain(|(id, _)| !entry_ids.contains(id));
    write_order(&tx, playlist_id, &order)?;
    tx.execute(
        "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
        params![now(), playlist_id],
    )?;
    tx.commit()?;
    build_get(conn, playlist_id)
}

pub fn playlist_reorder(
    conn: &Connection,
    playlist_id: i64,
    entry_ids: &[i64],
) -> Result<PlaylistGetResult> {
    let tx = conn.unchecked_transaction()?;
    let old = list_entries(&tx, playlist_id)?;
    if old.len() != entry_ids.len() || !old.iter().all(|(id, _)| entry_ids.contains(id)) {
        return Err(EngineError::InvalidPath(
            "reorder must contain exactly the current playlist entry ids".into(),
        ));
    }
    let order: Vec<(i64, i64)> = entry_ids
        .iter()
        .map(|id| {
            old.iter()
                .find(|(entry, _)| entry == id)
                .copied()
                .expect("validated")
        })
        .collect();
    write_order(&tx, playlist_id, &order)?;
    tx.execute(
        "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
        params![now(), playlist_id],
    )?;
    tx.commit()?;
    build_get(conn, playlist_id)
}

/// Export a playlist as M3U8. Paths are relative by default and the write is
/// atomic in the target directory.
pub fn playlist_export(
    conn: &Connection,
    playlist_id: i64,
    target: &Path,
    relative: bool,
    force: bool,
    skip_missing: bool,
) -> Result<PlaylistExportResult> {
    let playlist = build_get(conn, playlist_id)?;
    let entries: Vec<M3uEntry> = playlist
        .entries
        .iter()
        .map(|entry| M3uEntry {
            path: PathBuf::from(&entry.track.path),
            title: entry.track.title.clone().unwrap_or_default(),
            artist: entry.track.artist.clone(),
            duration_ms: entry.track.duration_ms,
        })
        .collect();
    export_entries(&entries, target, relative, force, skip_missing)
}

pub fn playlist_export_queue(
    conn: &Connection,
    target: &Path,
    relative: bool,
    force: bool,
    skip_missing: bool,
) -> Result<PlaylistExportResult> {
    let queue = queue::queue_get(conn)?;
    let entries: Vec<M3uEntry> = queue
        .items
        .iter()
        .map(|item| M3uEntry {
            path: PathBuf::from(&item.track.path),
            title: item.track.title.clone().unwrap_or_default(),
            artist: item.track.artist.clone(),
            duration_ms: item.track.duration_ms,
        })
        .collect();
    export_entries(&entries, target, relative, force, skip_missing)
}

fn export_entries(
    entries: &[M3uEntry],
    target: &Path,
    relative: bool,
    force: bool,
    skip_missing: bool,
) -> Result<PlaylistExportResult> {
    let result = write_m3u8(
        entries,
        &M3uWriteOptions {
            target: target.to_path_buf(),
            relative,
            force,
            skip_missing,
        },
    )
    .map_err(|error| match error {
        M3uError::TargetExists(_) => EngineError::ExportExists(target.display().to_string()),
        M3uError::MissingFiles(missing) => EngineError::MissingFiles(missing),
        M3uError::Io(error) => EngineError::Io(error),
    })?;
    Ok(PlaylistExportResult {
        path: result.path.to_string_lossy().to_string(),
        count: result.count as i64,
        missing: result.missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_and_migrate;
    use tempfile::TempDir;

    fn setup() -> (TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = open_and_migrate(&dir.path().join("test.db")).unwrap();
        for id in 1..=3 {
            let path = dir.path().join(format!("{id}.wav"));
            std::fs::write(&path, b"RIFF").unwrap();
            conn.execute(
                "INSERT INTO tracks (id,path,title,artist,album,duration_ms,format,sample_rate,channels,bitrate,missing,added_at,updated_at)
                 VALUES (?1,?2,?3,'A','B',1000,'wav',8000,1,128,0,1,1)",
                params![id, path.to_string_lossy(), format!("T{id}")],
            ).unwrap();
        }
        (dir, conn)
    }

    #[test]
    fn playlist_crud_reorder_and_export() {
        let (dir, conn) = setup();
        let created = playlist_create(&conn, "Mix").unwrap();
        assert!(playlist_create(&conn, "mix").is_err());
        let added = playlist_add(&conn, created.id, &[1, 2, 3], None).unwrap();
        assert_eq!(added.entries.len(), 3);
        let ids: Vec<i64> = added.entries.iter().map(|e| e.entry_id).collect();
        let reordered = playlist_reorder(&conn, created.id, &[ids[2], ids[0], ids[1]]).unwrap();
        assert_eq!(
            reordered
                .entries
                .iter()
                .map(|e| e.track_id)
                .collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
        let removed = playlist_remove(&conn, created.id, &[ids[1]]).unwrap();
        assert_eq!(removed.entries.len(), 2);
        let renamed = playlist_rename(&conn, created.id, "Drive").unwrap();
        assert_eq!(renamed.name, "Drive");
        let target = dir.path().join("out.m3u8");
        let export = playlist_export(&conn, created.id, &target, true, false, false).unwrap();
        assert_eq!(export.count, 2);
        let body = std::fs::read_to_string(&target).unwrap();
        assert!(body.starts_with("#EXTM3U"));
        assert!(body.contains("1.wav") || body.contains("2.wav"));
        assert!(playlist_export(&conn, created.id, &target, true, false, false).is_err());
        assert!(playlist_delete(&conn, created.id).unwrap());
        assert!(playlist_get(&conn, created.id).is_err());
    }

    #[test]
    fn export_missing_fail_and_skip() {
        let (dir, conn) = setup();
        let created = playlist_create(&conn, "Missing").unwrap();
        playlist_add(&conn, created.id, &[1], None).unwrap();
        std::fs::remove_file(dir.path().join("1.wav")).unwrap();
        let target = dir.path().join("missing.m3u8");
        assert!(matches!(
            playlist_export(&conn, created.id, &target, true, false, false),
            Err(EngineError::MissingFiles(_))
        ));
        let result = playlist_export(&conn, created.id, &target, true, true, true).unwrap();
        assert_eq!(result.count, 0);
        assert_eq!(result.missing.len(), 1);
    }

    #[test]
    fn saves_and_exports_the_current_queue() {
        let (dir, conn) = setup();
        queue::queue_add(&conn, &[1, 3], None).unwrap();
        let playlist = playlist_create_from_queue(&conn, "Current queue").unwrap();
        assert_eq!(playlist.entries.len(), 2);
        assert_eq!(playlist.entries[0].track_id, 1);
        assert_eq!(playlist.entries[1].track_id, 3);

        let target = dir.path().join("queue.m3u8");
        let export = playlist_export_queue(&conn, &target, false, true, false).unwrap();
        assert_eq!(export.count, 2);
        let body = std::fs::read_to_string(&target).unwrap();
        assert!(body.contains("#EXTM3U"));
        assert!(body.contains("#EXTINF:1,A - T1"));
    }
}
