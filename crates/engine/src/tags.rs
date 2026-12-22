//! Atomic tag and front-cover editing.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

use lofty::picture::MimeType;
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use sirius_media::{CoverEdit, TagEdit};

use crate::error::{EngineError, Result};
use crate::library;
use sirius_audio_protocol::library::{
    Cover, TagFailure, TagFields, UpdateTagsParams, UpdateTagsResult,
};

const MAX_TRACKS: usize = 50;
const MAX_ART: usize = 20 * 1024 * 1024;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn fail(track_id: i64, code: &str, message: impl Into<String>) -> TagFailure {
    TagFailure {
        track_id,
        code: code.into(),
        message: message.into(),
    }
}

fn tag_edit(fields: &TagFields) -> std::result::Result<TagEdit, TagFailure> {
    let number = |value: Option<Option<i64>>, name: &str| {
        match value {
            None => Ok(None),
            Some(None) => Ok(Some(None)),
            Some(Some(value)) if (0..=9999).contains(&value) => Ok(Some(Some(value as u32))),
            Some(Some(_)) => Err(fail(
                0,
                "invalid_tag",
                format!("{name} must be 0–9999"),
            )),
        }
    };
    let edit = TagEdit {
        title: fields.title.clone(),
        artist: fields.artist.clone(),
        album: fields.album.clone(),
        album_artist: fields.album_artist.clone(),
        track_no: number(fields.track_no, "track_no")?,
        disc_no: number(fields.disc_no, "disc_no")?,
        year: number(fields.year, "year")?,
        genre: fields.genre.clone(),
    };
    edit.validate()
        .map_err(|error| fail(0, error.code, error.message))?;
    Ok(edit)
}

fn image_mime(bytes: &[u8]) -> Option<(MimeType, &'static str)> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some((MimeType::Jpeg, "jpg"))
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some((MimeType::Png, "png"))
    } else {
        None
    }
}

fn previous_json(row: &library::TrackRow) -> serde_json::Value {
    serde_json::json!({
        "path": row.path, "title": row.title, "artist": row.artist,
        "album": row.album, "album_artist": row.album_artist,
        "track_no": row.track_no, "disc_no": row.disc_no,
        "year": row.year, "genre": row.genre, "art_hash": row.art_hash,
    })
}

fn audit(
    conn: &Connection,
    track_id: i64,
    fields: &serde_json::Value,
    previous: Option<serde_json::Value>,
    state: &str,
    error: Option<&str>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO tag_edits (track_id, edited_at, fields_json, previous_json, state, error)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            track_id,
            now(),
            fields.to_string(),
            previous.map(|value| value.to_string()),
            state,
            error
        ],
    )?;
    Ok(())
}

fn update_one(
    conn: &Connection,
    track_id: i64,
    fields: &TagFields,
    edit: &TagEdit,
    cover: Option<&Cover>,
    art_dir: Option<&Path>,
) -> std::result::Result<(), TagFailure> {
    let Some(row) = library::track(conn, track_id)
        .map_err(|error| fail(track_id, "not_found", error.to_string()))?
    else {
        return Err(fail(track_id, "not_found", "track not found"));
    };
    let path = PathBuf::from(&row.path);
    let metadata = fs::symlink_metadata(&path)
        .map_err(|error| fail(track_id, "not_found", error.to_string()))?;
    if metadata.file_type().is_symlink() {
        return Err(fail(track_id, "symlink", "refusing to edit a symlink"));
    }
    if !metadata.is_file() {
        return Err(fail(track_id, "not_found", "not a regular file"));
    }
    if metadata.permissions().readonly() {
        return Err(fail(track_id, "permission_denied", "file is read-only"));
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if extension == "wav" {
        return Err(fail(
            track_id,
            "unsupported_format",
            "WAV tag writing is unsupported",
        ));
    }
    if !matches!(
        extension.as_str(),
        "flac" | "mp3" | "ogg" | "opus" | "m4a" | "m4v" | "mp4" | "aac" | "webm"
    ) {
        return Err(fail(
            track_id,
            "unsupported_format",
            "unsupported tag format",
        ));
    }
    if extension == "webm" {
        return update_webm(conn, track_id, &row, &path, fields, cover, art_dir);
    }
    let (cover_edit, art_hash) = match cover.map(|cover| cover.action.as_str()) {
        None | Some("keep") => (CoverEdit::Keep, None),
        Some("remove") => (CoverEdit::Remove, None),
        Some("set") => {
            let cover_path = cover
                .and_then(|cover| cover.path.as_deref())
                .ok_or_else(|| fail(track_id, "invalid_tag", "cover.path is required"))?;
            let bytes = fs::read(cover_path)
                .map_err(|error| fail(track_id, "not_found", error.to_string()))?;
            if bytes.len() > MAX_ART {
                return Err(fail(track_id, "image_too_large", "cover is larger than 20 MB"));
            }
            let (_, extension) = image_mime(&bytes)
                .ok_or_else(|| fail(track_id, "invalid_tag", "cover must be JPEG or PNG"))?;
            let hash: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            if let Some(dir) = art_dir {
                fs::create_dir_all(dir).ok();
                let target = dir.join(format!("{hash}.{extension}"));
                if !target.exists() {
                    fs::write(target, &bytes).ok();
                }
            }
            (CoverEdit::Set { data: bytes }, Some(hash))
        }
        Some(other) => {
            return Err(fail(
                track_id,
                "invalid_tag",
                format!("invalid cover action `{other}`"),
            ));
        }
    };
    sirius_media::write_tags(&path, edit, &cover_edit)
        .map_err(|error| fail(track_id, error.code, error.message))?;
    let effective_art = match cover.map(|cover| cover.action.as_str()) {
        Some("remove") => None,
        Some("set") => art_hash,
        _ => row.art_hash.clone(),
    };
    update_database(conn, track_id, fields, effective_art)?;
    Ok(())
}

fn sidecar_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("track");
    path.with_file_name(format!("{name}.sirius.json"))
}

fn update_database(
    conn: &Connection,
    track_id: i64,
    fields: &TagFields,
    art_hash: Option<String>,
) -> std::result::Result<(), TagFailure> {
    conn.execute(
        "UPDATE tracks SET title=?1, artist=?2, album=?3, album_artist=?4,
          track_no=?5, disc_no=?6, year=?7, genre=?8, art_hash=?9, updated_at=?10
         WHERE id=?11",
        params![
            fields.title.clone().flatten(),
            fields.artist.clone().flatten(),
            fields.album.clone().flatten(),
            fields.album_artist.clone().flatten(),
            fields.track_no.flatten(),
            fields.disc_no.flatten(),
            fields.year.flatten(),
            fields.genre.clone().flatten(),
            art_hash,
            now(),
            track_id
        ],
    )
    .map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
    Ok(())
}

fn update_webm(
    conn: &Connection,
    track_id: i64,
    row: &library::TrackRow,
    path: &Path,
    fields: &TagFields,
    cover: Option<&Cover>,
    art_dir: Option<&Path>,
) -> std::result::Result<(), TagFailure> {
    let effective_art = match cover.map(|cover| cover.action.as_str()) {
        Some("remove") => None,
        Some("set") => {
            let cover_path = cover
                .and_then(|cover| cover.path.as_deref())
                .ok_or_else(|| fail(track_id, "invalid_tag", "cover.path is required"))?;
            let bytes = fs::read(cover_path)
                .map_err(|error| fail(track_id, "not_found", error.to_string()))?;
            let (_, extension) = image_mime(&bytes)
                .ok_or_else(|| fail(track_id, "invalid_tag", "cover must be JPEG or PNG"))?;
            let hash: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            if let Some(dir) = art_dir {
                fs::create_dir_all(dir).ok();
                fs::write(dir.join(format!("{hash}.{extension}")), &bytes).ok();
            }
            Some(hash)
        }
        _ => row.art_hash.clone(),
    };
    let sidecar = sidecar_path(path);
    let mut value: serde_json::Value = fs::read(&sidecar)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let object = value
        .as_object_mut()
        .ok_or_else(|| fail(track_id, "write_failed", "invalid sidecar"))?;
    for (key, field) in [
        ("title", &fields.title),
        ("artist", &fields.artist),
        ("album", &fields.album),
        ("album_artist", &fields.album_artist),
        ("genre", &fields.genre),
    ] {
        match field {
            None => {}
            Some(None) => {
                object.remove(key);
            }
            Some(Some(value)) => {
                object.insert(key.into(), serde_json::Value::String(value.clone()));
            }
        }
    }
    for (key, field) in [
        ("track_no", fields.track_no),
        ("disc_no", fields.disc_no),
        ("year", fields.year),
    ] {
        match field {
            None => {}
            Some(None) => {
                object.remove(key);
            }
            Some(Some(value)) => {
                object.insert(key.into(), serde_json::json!(value));
            }
        }
    }
    if let Some(hash) = &effective_art {
        object.insert("art_hash".into(), serde_json::Value::String(hash.clone()));
    } else {
        object.remove("art_hash");
    }
    let temp = sidecar.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(&value)
        .map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
    fs::write(&temp, bytes).map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
    OpenOptions::new()
        .write(true)
        .open(&temp)
        .and_then(|file| file.sync_all())
        .map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
    fs::rename(&temp, &sidecar)
        .map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
    update_database(conn, track_id, fields, effective_art)
}

pub fn update_tags(
    conn: &Connection,
    params: &UpdateTagsParams,
    art_dir: Option<&Path>,
) -> Result<UpdateTagsResult> {
    if params.track_ids.len() > MAX_TRACKS {
        return Err(EngineError::TooManyTracks(params.track_ids.len()));
    }
    let edit = tag_edit(&params.fields).map_err(|failure| EngineError::TagEdit(failure.message))?;
    let mut result = UpdateTagsResult {
        updated: Vec::new(),
        failed: Vec::new(),
    };
    let fields_json = serde_json::to_value(&params.fields).unwrap_or(serde_json::Value::Null);
    for track_id in &params.track_ids {
        let previous = library::track(conn, *track_id)
            .ok()
            .flatten()
            .map(|row| previous_json(&row));
        match update_one(
            conn,
            *track_id,
            &params.fields,
            &edit,
            params.cover.as_ref(),
            art_dir,
        ) {
            Ok(()) => {
                result.updated.push(*track_id);
                let _ = audit(conn, *track_id, &fields_json, previous, "ok", None);
            }
            Err(failure) => {
                let _ = audit(
                    conn,
                    *track_id,
                    &fields_json,
                    previous,
                    "failed",
                    Some(&failure.message),
                );
                result.failed.push(failure);
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_and_migrate;
    use sirius_audio_protocol::library::{TagFields, UpdateTagsParams};

    fn empty_fields() -> TagFields {
        TagFields::default()
    }

    fn fields(title: Option<&str>) -> TagFields {
        TagFields {
            title: Some(title.map(ToString::to_string)),
            ..TagFields::default()
        }
    }

    #[test]
    fn updates_a_flac_and_clears_a_field() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("music");
        std::fs::create_dir_all(&music).unwrap();
        let track = music.join("tone.flac");
        std::fs::copy("tests/fixtures/tone.flac", &track).unwrap();
        let conn = open_and_migrate(&dir.path().join("library.db")).unwrap();
        crate::library::add_root(&conn, &music).unwrap();
        crate::library::scan(&conn, &music, false, None).unwrap();
        let id: i64 = conn
            .query_row("SELECT id FROM tracks", [], |row| row.get(0))
            .unwrap();

        let result = update_tags(
            &conn,
            &UpdateTagsParams {
                track_ids: vec![id],
                fields: TagFields {
                    title: Some(Some("New title".into())),
                    album: Some(Some("New album".into())),
                    ..empty_fields()
                },
                cover: None,
            },
            Some(&dir.path().join("art")),
        )
        .unwrap();
        assert!(result.failed.is_empty(), "{:?}", result.failed);
        assert_eq!(result.updated, vec![id]);
        let row = crate::library::track(&conn, id).unwrap().unwrap();
        assert_eq!(row.title.as_deref(), Some("New title"));
        assert_eq!(row.album.as_deref(), Some("New album"));
        let audit: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tag_edits WHERE state='ok'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(audit, 1);

        let result = update_tags(
            &conn,
            &UpdateTagsParams {
                track_ids: vec![id],
                fields: fields(None),
                cover: None,
            },
            None,
        )
        .unwrap();
        assert_eq!(result.updated, vec![id]);
        assert_eq!(
            crate::library::track(&conn, id).unwrap().unwrap().title,
            None
        );
    }

    #[test]
    fn updates_webm_via_sidecar_and_rescans() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("music");
        std::fs::create_dir_all(&music).unwrap();
        let track = music.join("tone.webm");
        std::fs::copy("tests/fixtures/tone.webm", &track).unwrap();
        let conn = open_and_migrate(&dir.path().join("library.db")).unwrap();
        crate::library::add_root(&conn, &music).unwrap();
        crate::library::scan(&conn, &music, false, None).unwrap();
        let id: i64 = conn
            .query_row("SELECT id FROM tracks", [], |row| row.get(0))
            .unwrap();
        let result = update_tags(
            &conn,
            &UpdateTagsParams {
                track_ids: vec![id],
                fields: TagFields {
                    title: Some(Some("WebM title".into())),
                    artist: Some(Some("WebM artist".into())),
                    ..empty_fields()
                },
                cover: None,
            },
            None,
        )
        .unwrap();
        assert!(result.failed.is_empty(), "{:?}", result.failed);
        assert!(track.with_file_name("tone.webm.sirius.json").exists());
        crate::library::scan(&conn, &music, false, None).unwrap();
        let row = crate::library::track(&conn, id).unwrap().unwrap();
        assert_eq!(row.title.as_deref(), Some("WebM title"));
        assert_eq!(row.artist.as_deref(), Some("WebM artist"));
    }

    #[test]
    fn wav_is_unsupported_and_validation_fails() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("tone.wav");
        std::fs::write(&wav, b"RIFF").unwrap();
        let conn = open_and_migrate(&dir.path().join("library.db")).unwrap();
        conn.execute(
            "INSERT INTO tracks (id,path,missing,added_at,updated_at) VALUES (1,?1,0,1,1)",
            params![wav.to_string_lossy()],
        )
        .unwrap();
        let result = update_tags(
            &conn,
            &UpdateTagsParams {
                track_ids: vec![1],
                fields: empty_fields(),
                cover: None,
            },
            None,
        )
        .unwrap();
        assert_eq!(result.failed[0].code, "unsupported_format");

        let too_long = TagFields {
            title: Some(Some("x".repeat(1025))),
            ..empty_fields()
        };
        assert!(update_tags(
            &conn,
            &UpdateTagsParams {
                track_ids: vec![1],
                fields: too_long,
                cover: None,
            },
            None
        )
        .is_err());
    }
}
