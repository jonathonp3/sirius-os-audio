//! Atomic tag and front-cover editing.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

use lofty::config::WriteOptions;
use lofty::file::{TaggedFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagExt};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};

use crate::error::{EngineError, Result};
use crate::library;
use sirius_audio_protocol::library::{
    Cover, TagFailure, TagFields, UpdateTagsParams, UpdateTagsResult,
};

const MAX_TRACKS: usize = 50;
const MAX_ART: usize = 20 * 1024 * 1024;

fn read_tagged(path: &Path) -> lofty::error::Result<TaggedFile> {
    Probe::open(path)?.guess_file_type()?.read()
}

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

fn check_text(value: &str, name: &str, max: usize) -> std::result::Result<(), TagFailure> {
    if value.chars().any(|character| character.is_control()) {
        return Err(fail(
            0,
            "invalid_tag",
            format!("{name} contains control characters"),
        ));
    }
    if value.chars().count() > max {
        return Err(fail(
            0,
            "invalid_tag",
            format!("{name} is longer than {max} characters"),
        ));
    }
    Ok(())
}

fn validate_fields(fields: &TagFields) -> std::result::Result<(), TagFailure> {
    for (name, value, max) in [
        ("title", &fields.title, 1024),
        ("artist", &fields.artist, 1024),
        ("album", &fields.album, 1024),
        ("album_artist", &fields.album_artist, 1024),
        ("genre", &fields.genre, 256),
    ] {
        if let Some(Some(value)) = value {
            if value.is_empty() {
                return Err(fail(
                    0,
                    "invalid_tag",
                    format!("{name} cannot be empty; use null to clear"),
                ));
            }
            check_text(value, name, max)?;
        }
    }
    for (name, value) in [
        ("track_no", fields.track_no),
        ("disc_no", fields.disc_no),
        ("year", fields.year),
    ] {
        if let Some(Some(value)) = value {
            if !(0..=9999).contains(&value) {
                return Err(fail(0, "invalid_tag", format!("{name} must be 0–9999")));
            }
        }
    }
    Ok(())
}

fn set_text(tag: &mut Tag, key: ItemKey, value: &Option<Option<String>>) {
    match value {
        None => {}
        Some(None) => tag.remove_key(&key),
        Some(Some(value)) => {
            tag.insert_text(key, value.clone());
        }
    }
}

fn set_number(tag: &mut Tag, key: ItemKey, value: Option<Option<i64>>) {
    match value {
        None => {}
        Some(None) => tag.remove_key(&key),
        Some(Some(value)) => {
            tag.insert_text(key, value.to_string());
        }
    }
}

fn apply_fields(tag: &mut Tag, fields: &TagFields) {
    set_text(tag, ItemKey::TrackTitle, &fields.title);
    set_text(tag, ItemKey::TrackArtist, &fields.artist);
    set_text(tag, ItemKey::AlbumTitle, &fields.album);
    set_text(tag, ItemKey::AlbumArtist, &fields.album_artist);
    set_text(tag, ItemKey::Genre, &fields.genre);
    set_number(tag, ItemKey::TrackNumber, fields.track_no);
    set_number(tag, ItemKey::DiscNumber, fields.disc_no);
    set_number(tag, ItemKey::Year, fields.year);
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

fn apply_cover(
    tag: &mut Tag,
    cover: Option<&Cover>,
    art_dir: Option<&Path>,
) -> std::result::Result<Option<String>, TagFailure> {
    let Some(cover) = cover else { return Ok(None) };
    match cover.action.as_str() {
        "keep" => Ok(None),
        "remove" => {
            tag.remove_picture_type(PictureType::CoverFront);
            Ok(Some(String::new()))
        }
        "set" => {
            let path = cover
                .path
                .as_deref()
                .ok_or_else(|| fail(0, "invalid_tag", "cover.path is required"))?;
            let bytes =
                fs::read(path).map_err(|error| fail(0, "not_found", format!("cover: {error}")))?;
            if bytes.len() > MAX_ART {
                return Err(fail(0, "image_too_large", "cover is larger than 20 MB"));
            }
            let (mime, extension) = image_mime(&bytes)
                .ok_or_else(|| fail(0, "invalid_tag", "cover must be JPEG or PNG"))?;
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(Picture::new_unchecked(
                PictureType::CoverFront,
                Some(mime),
                None,
                bytes.clone(),
            ));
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
            Ok(Some(hash))
        }
        other => Err(fail(
            0,
            "invalid_tag",
            format!("invalid cover action `{other}`"),
        )),
    }
}

fn verify(path: &Path, fields: &TagFields) -> std::result::Result<(), TagFailure> {
    let tagged = read_tagged(path).map_err(|error| fail(0, "verify_failed", error.to_string()))?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let check = |key: ItemKey, expected: &Option<Option<String>>| {
        let actual = tag
            .and_then(|tag| tag.get_string(&key))
            .map(ToString::to_string);
        if let Some(Some(expected)) = expected {
            if actual.as_deref() != Some(expected.as_str()) {
                return Err(fail(
                    0,
                    "verify_failed",
                    format!("tag {key:?} did not round-trip"),
                ));
            }
        }
        Ok(())
    };
    check(ItemKey::TrackTitle, &fields.title)?;
    check(ItemKey::TrackArtist, &fields.artist)?;
    check(ItemKey::AlbumTitle, &fields.album)?;
    check(ItemKey::AlbumArtist, &fields.album_artist)?;
    check(ItemKey::Genre, &fields.genre)?;
    Ok(())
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
        "flac" | "mp3" | "ogg" | "opus" | "m4a" | "m4v" | "mp4" | "aac" | "alac" | "webm"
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
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("track");
    let temp = path.with_file_name(format!(
        ".{stem}.sirius-tmp-{}.{extension}",
        std::process::id()
    ));
    fs::copy(&path, &temp).map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
    fs::set_permissions(&temp, metadata.permissions())
        .map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
    let result = (|| {
        let tagged =
            read_tagged(&temp).map_err(|error| fail(track_id, "invalid_tag", error.to_string()))?;
        let tag_type = tagged.primary_tag_type();
        let mut tag = tagged
            .primary_tag()
            .cloned()
            .unwrap_or_else(|| Tag::new(tag_type));
        apply_fields(&mut tag, fields);
        let art_hash = apply_cover(&mut tag, cover, art_dir)?;
        tag.save_to_path(&temp, WriteOptions::default())
            .map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
        verify(&temp, fields)?;
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&temp)
            .and_then(|file| file.sync_all())
            .map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
        drop(tagged);
        fs::rename(&temp, &path)
            .map_err(|error| fail(track_id, "write_failed", error.to_string()))?;
        Ok::<Option<String>, TagFailure>(art_hash)
    })();
    let art_hash = match result {
        Ok(value) => value,
        Err(error) => {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
    };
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
    validate_fields(&params.fields).map_err(|failure| EngineError::TagEdit(failure.message))?;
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
    fn updates_an_alac_track() {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("music");
        std::fs::create_dir_all(&music).unwrap();
        let track = music.join("tone.alac");
        std::fs::copy("tests/fixtures/tone.alac", &track).unwrap();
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
                    title: Some(Some("ALAC title".into())),
                    artist: Some(Some("ALAC artist".into())),
                    ..empty_fields()
                },
                cover: None,
            },
            None,
        )
        .unwrap();
        assert!(result.failed.is_empty(), "{:?}", result.failed);
        assert_eq!(result.updated, vec![id]);
        let row = crate::library::track(&conn, id).unwrap().unwrap();
        assert_eq!(row.title.as_deref(), Some("ALAC title"));
        assert_eq!(row.artist.as_deref(), Some("ALAC artist"));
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
