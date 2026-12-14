//! Queue state and mutations against the documented queue_items/queue_state tables.

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::error::{EngineError, Result};
use crate::library;
use sirius_audio_protocol::queue::{QueueGetResult, QueueItem};

pub const REPEAT_MODES: &[&str] = &["off", "all", "one"];

#[derive(Debug, Clone, Serialize)]
pub struct QueueSnapshot {
    pub result: QueueGetResult,
    pub volume: f64,
    pub current_entry_id: Option<i64>,
}

fn ensure_state(conn: &Connection) -> Result<()> {
    conn.execute("INSERT OR IGNORE INTO queue_state (id) VALUES (1)", [])?;
    Ok(())
}

fn set_current_if_missing(conn: &Connection) -> Result<()> {
    let current: Option<i64> = conn.query_row(
        "SELECT current_entry_id FROM queue_state WHERE id = 1",
        [],
        |row| row.get(0),
    )?;
    if current.is_none() {
        let first: Option<i64> = conn
            .query_row(
                "SELECT entry_id FROM queue_items ORDER BY position LIMIT 1",
                [],
                |row| row.get(0),
            )
            .ok();
        conn.execute(
            "UPDATE queue_state SET current_entry_id = ?1 WHERE id = 1",
            params![first],
        )?;
    }
    Ok(())
}

fn entries(conn: &Connection) -> Result<Vec<(i64, i64)>> {
    let mut statement =
        conn.prepare("SELECT entry_id, track_id FROM queue_items ORDER BY position")?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn write_order(conn: &Connection, order: &[(i64, i64)]) -> Result<()> {
    // Move every row to a unique negative position first. Updating positions
    // directly can transiently collide with the UNIQUE(position) constraint.
    conn.execute("UPDATE queue_items SET position = -position - 1", [])?;
    for (index, (entry_id, _)) in order.iter().enumerate() {
        conn.execute(
            "UPDATE queue_items SET position = ?1 WHERE entry_id = ?2",
            params![index as i64, entry_id],
        )?;
    }
    Ok(())
}

fn build_result(conn: &Connection) -> Result<QueueGetResult> {
    ensure_state(conn)?;
    let (current_entry_id, shuffle, repeat): (Option<i64>, i64, String) = conn.query_row(
        "SELECT current_entry_id, shuffle, repeat FROM queue_state WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let mut statement =
        conn.prepare("SELECT entry_id, position, track_id FROM queue_items ORDER BY position")?;
    let raw = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut items = Vec::with_capacity(raw.len());
    let mut position = 0i64;
    for (entry_id, pos, track_id) in raw {
        let Some(row) = library::track(conn, track_id)? else {
            return Err(EngineError::TrackNotFound(track_id));
        };
        if Some(entry_id) == current_entry_id {
            position = pos;
        }
        items.push(QueueItem {
            entry_id,
            position: pos,
            track_id,
            track: row.to_track(),
        });
    }
    Ok(QueueGetResult {
        items,
        position,
        shuffle: shuffle != 0,
        repeat,
    })
}

pub fn queue_get(conn: &Connection) -> Result<QueueGetResult> {
    build_result(conn)
}

pub fn queue_snapshot(conn: &Connection) -> Result<QueueSnapshot> {
    let result = build_result(conn)?;
    let (volume, current_entry_id): (f64, Option<i64>) = conn.query_row(
        "SELECT volume, current_entry_id FROM queue_state WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(QueueSnapshot {
        result,
        volume,
        current_entry_id,
    })
}

pub fn queue_add(
    conn: &Connection,
    track_ids: &[i64],
    position: Option<i64>,
) -> Result<QueueGetResult> {
    if track_ids.is_empty() {
        return build_result(conn);
    }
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
    ensure_state(conn)?;
    let tx = conn.unchecked_transaction()?;
    let old = entries(&tx)?;
    let insert_at = position
        .unwrap_or(old.len() as i64)
        .clamp(0, old.len() as i64) as usize;
    let mut new_entries = Vec::with_capacity(track_ids.len());
    for (index, track_id) in track_ids.iter().enumerate() {
        tx.execute(
            "INSERT INTO queue_items (position, track_id) VALUES (?1, ?2)",
            params![2_000_000i64 + index as i64, track_id],
        )?;
        new_entries.push((tx.last_insert_rowid(), *track_id));
    }
    let mut order = Vec::with_capacity(old.len() + new_entries.len());
    let mut old = old.into_iter();
    for _ in 0..insert_at {
        if let Some(item) = old.next() {
            order.push(item);
        }
    }
    order.extend(new_entries);
    order.extend(old);
    write_order(&tx, &order)?;
    set_current_if_missing(&tx)?;
    tx.commit()?;
    build_result(conn)
}

pub fn queue_remove(conn: &Connection, entry_ids: &[i64]) -> Result<QueueGetResult> {
    ensure_state(conn)?;
    let tx = conn.unchecked_transaction()?;
    let mut order = entries(&tx)?;
    for entry_id in entry_ids {
        if !order.iter().any(|(id, _)| id == entry_id) {
            return Err(EngineError::QueueEntryNotFound(*entry_id));
        }
    }
    let current: Option<i64> = tx.query_row(
        "SELECT current_entry_id FROM queue_state WHERE id = 1",
        [],
        |row| row.get(0),
    )?;
    if current.is_some_and(|id| entry_ids.contains(&id)) {
        tx.execute(
            "UPDATE queue_state SET current_entry_id = NULL WHERE id = 1",
            [],
        )?;
    }
    for entry_id in entry_ids {
        tx.execute(
            "DELETE FROM queue_items WHERE entry_id = ?1",
            params![entry_id],
        )?;
    }
    order.retain(|(id, _)| !entry_ids.contains(id));
    write_order(&tx, &order)?;
    if current.is_some_and(|id| entry_ids.contains(&id)) {
        let next = order.first().map(|(id, _)| *id);
        tx.execute(
            "UPDATE queue_state SET current_entry_id = ?1 WHERE id = 1",
            params![next],
        )?;
    }
    tx.commit()?;
    build_result(conn)
}

pub fn queue_reorder(conn: &Connection, entry_ids: &[i64]) -> Result<QueueGetResult> {
    ensure_state(conn)?;
    let tx = conn.unchecked_transaction()?;
    let old = entries(&tx)?;
    if old.len() != entry_ids.len() || !old.iter().all(|(id, _)| entry_ids.contains(id)) {
        return Err(EngineError::InvalidPath(
            "reorder must contain exactly the current entry ids".into(),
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
    write_order(&tx, &order)?;
    tx.commit()?;
    build_result(conn)
}

pub fn queue_clear(conn: &Connection) -> Result<QueueGetResult> {
    ensure_state(conn)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE queue_state SET current_entry_id = NULL WHERE id = 1",
        [],
    )?;
    tx.execute("DELETE FROM queue_items", [])?;
    tx.commit()?;
    build_result(conn)
}

pub fn queue_set_volume(conn: &Connection, volume: f64) -> Result<f64> {
    ensure_state(conn)?;
    let volume = volume.clamp(0.0, 1.0);
    conn.execute(
        "UPDATE queue_state SET volume = ?1 WHERE id = 1",
        params![volume],
    )?;
    Ok(volume)
}

pub fn queue_set_repeat(conn: &Connection, repeat: &str) -> Result<String> {
    ensure_state(conn)?;
    if !REPEAT_MODES.contains(&repeat) {
        return Err(EngineError::InvalidRepeatMode(repeat.to_string()));
    }
    conn.execute(
        "UPDATE queue_state SET repeat = ?1 WHERE id = 1",
        params![repeat],
    )?;
    Ok(repeat.to_string())
}

pub fn queue_set_shuffle(conn: &Connection, shuffle: bool) -> Result<bool> {
    ensure_state(conn)?;
    conn.execute(
        "UPDATE queue_state SET shuffle = ?1 WHERE id = 1",
        params![shuffle as i64],
    )?;
    Ok(shuffle)
}

pub fn queue_set_current(conn: &Connection, entry_id: i64) -> Result<()> {
    ensure_state(conn)?;
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM queue_items WHERE entry_id = ?1)",
        params![entry_id],
        |row| row.get(0),
    )?;
    if !exists {
        return Err(EngineError::QueueEntryNotFound(entry_id));
    }
    conn.execute(
        "UPDATE queue_state SET current_entry_id = ?1 WHERE id = 1",
        params![entry_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_and_migrate;
    use tempfile::TempDir;

    fn setup() -> (TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = open_and_migrate(&dir.path().join("test.db")).unwrap();
        for id in 1..=4 {
            conn.execute(
                "INSERT INTO tracks (id,path,title,artist,album,duration_ms,format,sample_rate,channels,bitrate,missing,added_at,updated_at)
                 VALUES (?1,?2,?3,'A','B',1000,'wav',8000,1,128,0,1,1)",
                params![id, format!("/m/{id}.wav"), format!("T{id}")],
            ).unwrap();
        }
        (dir, conn)
    }

    #[test]
    fn queue_add_remove_reorder_clear() {
        let (_dir, conn) = setup();
        let state = queue_add(&conn, &[1, 2, 3], None).unwrap();
        assert_eq!(
            state.items.iter().map(|i| i.track_id).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        let ids: Vec<i64> = state.items.iter().map(|i| i.entry_id).collect();
        let state = queue_add(&conn, &[4], Some(0)).unwrap();
        assert_eq!(
            state.items.iter().map(|i| i.track_id).collect::<Vec<_>>(),
            vec![4, 1, 2, 3]
        );
        let state = queue_remove(&conn, &[ids[1]]).unwrap();
        assert_eq!(
            state.items.iter().map(|i| i.track_id).collect::<Vec<_>>(),
            vec![4, 1, 3]
        );
        let reorder: Vec<i64> = state.items.iter().rev().map(|i| i.entry_id).collect();
        let state = queue_reorder(&conn, &reorder).unwrap();
        assert_eq!(
            state.items.iter().map(|i| i.track_id).collect::<Vec<_>>(),
            vec![3, 1, 4]
        );
        assert_eq!(
            state.items.iter().map(|i| i.position).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        let state = queue_clear(&conn).unwrap();
        assert!(state.items.is_empty());
        assert_eq!(state.position, 0);
    }

    #[test]
    fn queue_state_and_volume() {
        let (_dir, conn) = setup();
        let state = queue_add(&conn, &[1, 2], None).unwrap();
        assert_eq!(state.items[0].position, 0);
        assert_eq!(queue_set_volume(&conn, 3.0).unwrap(), 1.0);
        assert_eq!(queue_set_volume(&conn, -1.0).unwrap(), 0.0);
        assert_eq!(queue_set_repeat(&conn, "all").unwrap(), "all");
        assert!(queue_set_repeat(&conn, "bad").is_err());
        assert!(queue_set_shuffle(&conn, true).unwrap());
        queue_set_current(&conn, state.items[1].entry_id).unwrap();
        let snapshot = queue_snapshot(&conn).unwrap();
        assert_eq!(snapshot.current_entry_id, Some(state.items[1].entry_id));
        assert_eq!(snapshot.result.items.len(), 2);
    }

    #[test]
    fn queue_rejects_missing_tracks_and_bad_reorder() {
        let (_dir, conn) = setup();
        assert!(queue_add(&conn, &[99], None).is_err());
        let state = queue_add(&conn, &[1, 2], None).unwrap();
        let ids: Vec<i64> = state.items.iter().map(|i| i.entry_id).collect();
        assert!(queue_reorder(&conn, &ids[..1]).is_err());
        assert!(queue_reorder(&conn, &[ids[0], ids[0]]).is_err());
    }
}
