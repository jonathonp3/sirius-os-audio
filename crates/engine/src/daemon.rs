//! Newline-delimited JSON-RPC 2.0 over a user Unix socket.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

use sirius_audio_protocol::error_codes::*;
use sirius_audio_protocol::library::{
    AddRootParams, AddRootResult, AlbumsParams, AlbumsResult, ArtParams, ArtResult, ArtistsParams,
    ArtistsResult, CleanupParams, CleanupResult, DeleteTracksParams, DeleteTracksResult,
    DuplicatesResult, LibraryRoot, LibraryRootsResult, LikedParams, LikedResult, RemoveRootParams,
    SetLikedParams, TrackParams, TrackResult, UpdateTagsParams, UpdateTagsResult,
};
use sirius_audio_protocol::methods::{ScanParams, ScanResult, SearchParams, SearchResult};
use sirius_audio_protocol::player::{
    PlayerCrossfadeParams, PlayerCrossfadeResult, PlayerDevicesResult, PlayerNextResult,
    PlayerPauseResult, PlayerPlayParams, PlayerPlayResult, PlayerPreviousResult, PlayerSeekParams,
    PlayerSeekResult, PlayerSetDeviceParams, PlayerSetDeviceResult, PlayerStateParams,
    PlayerStopResult, PlayerToggleResult, PlayerVolumeParams, PlayerVolumeResult,
};
use sirius_audio_protocol::playlist::{
    PlaylistAddParams, PlaylistAddResult, PlaylistCreateFromQueueParams, PlaylistCreateParams,
    PlaylistCreateResult, PlaylistDeleteParams, PlaylistExportParams,
    PlaylistExportQueueParams, PlaylistExportResult, PlaylistGetParams, PlaylistRemoveParams,
    PlaylistRemoveResult, PlaylistRenameParams, PlaylistReorderParams, PlaylistReorderResult,
};
use sirius_audio_protocol::queue::{
    QueueAddParams, QueueAddResult, QueueClearParams, QueueRemoveParams, QueueRemoveResult,
    QueueReorderParams, QueueReorderResult, QueueSetRepeatParams, QueueSetRepeatResult,
    QueueSetShuffleParams, QueueSetShuffleResult,
};
use sirius_audio_protocol::system::{
    HelloParams, HelloResult, SystemShutdownParams, SystemStatusResult,
};
use sirius_audio_protocol::visualizer::{
    VisualizerSubscribeParams, VisualizerSubscribeResult, VisualizerUnsubscribeParams,
};
use sirius_audio_protocol::{Error, OkResult, Request, Response};

use crate::library;
use crate::playback::PlaybackEngine;
use crate::playlist;
use crate::queue;

struct Server {
    conn: Arc<Mutex<Connection>>,
    started: Instant,
    stop: Arc<AtomicBool>,
    clients: Arc<AtomicUsize>,
    art_dir: PathBuf,
    db: PathBuf,
    scans: Arc<AtomicUsize>,
}

struct ClientGuard(Arc<AtomicUsize>);

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn is_running(socket: &Path) -> bool {
    UnixStream::connect(socket).is_ok()
}

pub fn serve(db: &Path, socket: &Path) -> Result<()> {
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = crate::db::open_and_migrate(db)?;
    if socket.exists() {
        if is_running(socket) {
            anyhow::bail!("daemon already running on {}", socket.display());
        }
        let _ = std::fs::remove_file(socket);
    }
    if let Some(parent) = socket.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let listener =
        UnixListener::bind(socket).with_context(|| format!("binding {}", socket.display()))?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let server = Arc::new(Server {
        conn: Arc::new(Mutex::new(conn)),
        started: Instant::now(),
        stop: Arc::new(AtomicBool::new(false)),
        clients: Arc::new(AtomicUsize::new(0)),
        art_dir: db.parent().unwrap_or_else(|| Path::new(".")).join("art"),
        db: db.to_path_buf(),
        scans: Arc::new(AtomicUsize::new(0)),
    });
    while !server.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let server = server.clone();
                server.clients.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let _guard = ClientGuard(server.clients.clone());
                    let _ = handle_client(stream, server);
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error).context("accepting daemon connection"),
        }
    }
    let _ = std::fs::remove_file(socket);
    Ok(())
}

fn handle_client(stream: UnixStream, server: Arc<Server>) -> Result<()> {
    let reader = BufReader::new(stream.try_clone()?);
    let writer = Arc::new(Mutex::new(stream));
    let mut hello = false;
    let mut playback = PlaybackEngine::new();
    if let Ok(conn) = server.conn.lock() {
        if let Ok(position) = conn.query_row(
            "SELECT position_ms FROM queue_state WHERE id = 1",
            [],
            |row| row.get::<_, i64>(0),
        ) {
            playback.restore_position(position);
        }
        if let Ok(device) = conn.query_row(
            "SELECT value FROM settings WHERE key = 'output_device'",
            [],
            |row| row.get::<_, String>(0),
        ) {
            let _ = playback.set_device(&device);
        }
        if let Ok(value) = conn.query_row(
            "SELECT value FROM settings WHERE key = 'crossfade_ms'",
            [],
            |row| row.get::<_, String>(0),
        ) {
            if let Ok(ms) = value.parse::<i64>() {
                playback.set_crossfade(ms);
            }
        }
    }
    let subscription = Arc::new(Mutex::new(None::<usize>));
    let timer_subscription = subscription.clone();
    let timer_tap = playback.tap();
    let timer_stop = Arc::new(AtomicBool::new(false));
    let timer_hello = Arc::new(AtomicBool::new(false));
    let shared = playback.shared();
    let timer_writer = writer.clone();
    let timer_stop_flag = timer_stop.clone();
    let timer_hello_flag = timer_hello.clone();
    std::thread::spawn(move || {
        let mut last_state = String::new();
        while !timer_stop_flag.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(250));
            if !timer_hello_flag.load(Ordering::SeqCst) {
                continue;
            }
            let snapshot = match shared.lock() {
                Ok(snapshot) => snapshot.clone(),
                Err(_) => return,
            };
            let mut state = snapshot.state;
            if state.state == "playing" {
                state.position_ms = (state.position_ms
                    + snapshot.updated.elapsed().as_millis() as i64)
                    .min(state.duration_ms.max(state.position_ms));
            }
            let position = json!({
                "jsonrpc": "2.0",
                "method": "player.position",
                "params": { "position_ms": state.position_ms, "duration_ms": state.duration_ms }
            });
            if !send_value(&timer_writer, &position) {
                return;
            }
            if state.state != last_state {
                let changed = json!({
                    "jsonrpc": "2.0",
                    "method": "player.state",
                    "params": {
                        "state": state.state,
                        "track": state.track,
                        "position_ms": state.position_ms,
                        "duration_ms": state.duration_ms,
                        "volume": state.volume
                    }
                });
                if !send_value(&timer_writer, &changed) {
                    return;
                }
                last_state = state.state;
            }
            let bands_count = timer_subscription.lock().ok().and_then(|value| *value);
            if let Some(count) = bands_count {
                let bands = crate::visualizer::bands(&timer_tap, count);
                let event = json!({
                    "jsonrpc": "2.0",
                    "method": "visualizer.bands",
                    "params": { "subscription_id": 1, "bands": bands }
                });
                if !send_value(&timer_writer, &event) {
                    return;
                }
            }
        }
    });
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Request = match serde_json::from_str(&line) {
            Ok(request) => request,
            Err(error) => {
                let response = Response {
                    jsonrpc: "2.0".into(),
                    id: 0,
                    result: None,
                    error: Some(Error {
                        code: PARSE_ERROR,
                        message: format!("invalid JSON-RPC request: {error}"),
                        data: None,
                    }),
                };
                if !send_value(&writer, &serde_json::to_value(&response)?) {
                    break;
                }
                continue;
            }
        };
        if !hello && request.method != "system.hello" {
            let response = Response {
                jsonrpc: "2.0".into(),
                id: request.id,
                result: None,
                error: Some(Error {
                    code: INVALID_REQUEST,
                    message: "call system.hello before other methods".into(),
                    data: None,
                }),
            };
            if !send_value(&writer, &serde_json::to_value(&response)?) {
                break;
            }
            continue;
        }
        let params = request.params.unwrap_or_else(|| json!({}));
        let (result, error) = match dispatch(
            &server,
            &request.method,
            &params,
            &mut playback,
            &subscription,
            &writer,
        ) {
            Ok(value) => (Some(value), None),
            Err(RpcError { code, message }) => (
                None,
                Some(Error {
                    code,
                    message,
                    data: None,
                }),
            ),
        };
        if request.method == "system.hello" && error.is_none() {
            hello = true;
            timer_hello.store(true, Ordering::SeqCst);
        }
        if request.method == "system.shutdown" && error.is_none() {
            let force = params.get("force").and_then(Value::as_bool).unwrap_or(false);
            if force || server.clients.load(Ordering::SeqCst) <= 1 {
                server.stop.store(true, Ordering::SeqCst);
            }
        }
        let response = Response {
            jsonrpc: "2.0".into(),
            id: request.id,
            result,
            error,
        };
        if !send_value(&writer, &serde_json::to_value(&response)?) {
            break;
        }
        if server.stop.load(Ordering::SeqCst) {
            break;
        }
    }
    timer_stop.store(true, Ordering::SeqCst);
    Ok(())
}

fn send_value(writer: &Arc<Mutex<UnixStream>>, value: &Value) -> bool {
    let Ok(mut writer) = writer.lock() else {
        return false;
    };
    if writeln!(writer, "{value}").is_err() {
        return false;
    }
    writer.flush().is_ok()
}

struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

fn persist_position(conn: &rusqlite::Connection, playback: &PlaybackEngine) {
    let _ = conn.execute(
        "UPDATE queue_state SET position_ms = ?1 WHERE id = 1",
        params![playback.state().position_ms],
    );
}

fn art_palette(path: &std::path::Path) -> Vec<String> {
    let Ok(image) = image::open(path) else {
        return Vec::new();
    };
    let rgba = image.to_rgba8();
    let Ok(palette) = color_thief::get_palette(rgba.as_raw(), color_thief::ColorFormat::Rgba, 5, 5)
    else {
        return Vec::new();
    };
    palette
        .into_iter()
        .map(|color| format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b))
        .collect()
}

fn dispatch_scan(
    server: &Server,
    params: &Value,
    writer: &Arc<Mutex<UnixStream>>,
) -> std::result::Result<Value, RpcError> {
    let params: ScanParams = decode(params)?;
    let path = params
        .path
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "path is required"))?;
    let writer = writer.clone();
    let db = server.db.clone();
    let art_dir = server.art_dir.clone();
    let scans = server.scans.clone();
    scans.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        struct ScanGuard(Arc<AtomicUsize>);
        impl Drop for ScanGuard {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let _guard = ScanGuard(scans);
        let Ok(conn) = crate::db::open_and_migrate(&db) else {
            let _ = send_value(
                &writer,
                &json!({
                    "jsonrpc": "2.0", "method": "scan",
                    "params": {"state": "failed", "scan_id": 0, "files_seen": 0, "tracks_added": 0, "errors": 1}
                }),
            );
            return;
        };
        let _ = crate::library::scan_with_progress(
            &conn,
            Path::new(&path),
            params.full.unwrap_or(false),
            Some(&art_dir),
            |report| {
                let _ = send_value(
                    &writer,
                    &json!({
                        "jsonrpc": "2.0", "method": "scan",
                        "params": {
                            "state": report.state,
                            "scan_id": report.scan_id,
                            "files_seen": report.files_seen,
                            "tracks_added": report.tracks_added,
                            "errors": report.errors
                        }
                    }),
                );
            },
        );
    });
    serde_json::to_value(ScanResult { scan_id: 0 })
        .map_err(|error| RpcError::new(INTERNAL_ERROR, error.to_string()))
}

fn dispatch(
    server: &Server,
    method: &str,
    params: &Value,
    playback: &mut PlaybackEngine,
    subscription: &Arc<Mutex<Option<usize>>>,
    writer: &Arc<Mutex<UnixStream>>,
) -> std::result::Result<Value, RpcError> {
    if method == "library.scan" {
        return dispatch_scan(server, params, writer);
    }
    let conn = server
        .conn
        .lock()
        .map_err(|_| RpcError::new(INTERNAL_ERROR, "database lock poisoned"))?;
    let result = match method {
        "system.hello" => {
            let hello: HelloParams = serde_json::from_value(params.clone()).map_err(|error| {
                RpcError::new(INVALID_PARAMS, format!("invalid hello params: {error}"))
            })?;
            let _ = hello;
            serde_json::to_value(HelloResult {
                engine: "sirius-audio".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                protocol: 1,
                capabilities: ["library", "queue", "playback", "playlists", "visualizer"]
                    .iter()
                    .map(|value| value.to_string())
                    .collect(),
            })
        }
        "system.status" => serde_json::to_value(SystemStatusResult {
            version: env!("CARGO_PKG_VERSION").into(),
            uptime_s: server.started.elapsed().as_secs() as i64,
            clients: server.clients.load(Ordering::SeqCst) as i64,
            scan: None,
        }),
        "system.shutdown" => {
            let _: SystemShutdownParams =
                serde_json::from_value(params.clone()).unwrap_or_default();
            serde_json::to_value(OkResult { ok: true })
        }
        "library.roots" => {
            let roots = library::list_roots(&conn)
                .map_err(internal)?
                .into_iter()
                .map(|root| LibraryRoot {
                    path: root.path,
                    track_count: root.track_count,
                })
                .collect();
            serde_json::to_value(LibraryRootsResult { roots })
        }
        "library.add_root" => {
            let params: AddRootParams = decode(params)?;
            let root = library::add_root(&conn, Path::new(&params.path)).map_err(internal)?;
            serde_json::to_value(AddRootResult {
                root: LibraryRoot {
                    path: root.path,
                    track_count: root.track_count,
                },
            })
        }
        "library.remove_root" => {
            let params: RemoveRootParams = decode(params)?;
            let removed = library::remove_root(
                &conn,
                Path::new(&params.path),
                params.purge.unwrap_or(false),
            )
            .map_err(internal)?;
            if !removed {
                return Err(RpcError::new(APPLICATION_ERROR, "library root not found"));
            }
            serde_json::to_value(OkResult { ok: true })
        }
        "library.scan" => {
            let params: ScanParams = decode(params)?;
            let path = params
                .path
                .ok_or_else(|| RpcError::new(INVALID_PARAMS, "path is required"))?;
            let writer = writer.clone();
            let report = library::scan_with_progress(
                &conn,
                Path::new(&path),
                params.full.unwrap_or(false),
                Some(&server.art_dir),
                |report| {
                    let _ = send_value(
                        &writer,
                        &json!({
                            "jsonrpc": "2.0",
                            "method": "scan",
                            "params": {
                                "state": report.state,
                                "scan_id": report.scan_id,
                                "files_seen": report.files_seen,
                                "tracks_added": report.tracks_added,
                                "errors": report.errors
                            }
                        }),
                    );
                },
            )
            .map_err(internal)?;
            serde_json::to_value(ScanResult {
                scan_id: report.scan_id,
            })
        }
        "library.art" => {
            let params: ArtParams = decode(params)?;
            let hash = if let Some(track_id) = params.track_id {
                library::track(&conn, track_id)
                    .map_err(internal)?
                    .and_then(|track| track.art_hash)
            } else {
                None
            };
            let mut result = ArtResult {
                mime: None,
                bytes_base64: None,
                path: None,
                palette: Vec::new(),
            };
            if let Some(hash) = hash {
                if let Ok(entries) = std::fs::read_dir(&server.art_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.starts_with(&hash) {
                            let path = entry.path();
                            result.mime =
                                path.extension()
                                    .and_then(|value| value.to_str())
                                    .map(|ext| match ext {
                                        "png" => "image/png".to_string(),
                                        "jpg" | "jpeg" => "image/jpeg".to_string(),
                                        "webp" => "image/webp".to_string(),
                                        _ => "application/octet-stream".to_string(),
                                    });
                            result.palette = art_palette(&path);
                            result.path = Some(path.to_string_lossy().to_string());
                            break;
                        }
                    }
                }
            }
            serde_json::to_value(result)
        }
        "library.reset" => {
            // Let an in-flight scan finish before clearing; otherwise it can
            // re-insert tracks after the reset commits.
            for _ in 0..600 {
                if server.scans.load(Ordering::SeqCst) == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let removed = library::reset_library(&conn).map_err(internal)?;
            serde_json::to_value(CleanupResult { removed })
        }
        "library.remove_missing" => {
            let _: CleanupParams = decode(params)?;
            let removed = library::remove_missing(&conn).map_err(internal)?;
            serde_json::to_value(CleanupResult { removed })
        }
        "library.duplicates" => {
            let groups = library::duplicates(&conn)
                .map_err(internal)?
                .into_iter()
                .map(|group| group.iter().map(|row| row.to_track()).collect())
                .collect();
            serde_json::to_value(DuplicatesResult { groups })
        }
        "library.delete_tracks" => {
            let params: DeleteTracksParams = decode(params)?;
            let (removed, failed) =
                library::delete_tracks(&conn, &params.track_ids, params.delete_files)
                    .map_err(internal)?;
            let deleted_files = if params.delete_files {
                params.track_ids.len() as i64 - failed.len() as i64
            } else {
                0
            };
            serde_json::to_value(DeleteTracksResult {
                removed,
                deleted_files,
                failed,
            })
        }
        "library.search" => {
            let params: SearchParams = decode(params)?;
            let found = library::search(
                &conn,
                &params.query,
                params.limit.unwrap_or(50),
                params.offset.unwrap_or(0),
            )
            .map_err(internal)?;
            serde_json::to_value(SearchResult {
                tracks: found.tracks.iter().map(|track| track.to_track()).collect(),
                total: found.total,
            })
        }
        "library.track" => {
            let params: TrackParams = decode(params)?;
            let Some(track) = library::track(&conn, params.track_id).map_err(internal)? else {
                return Err(RpcError::new(APPLICATION_ERROR, "track not found"));
            };
            serde_json::to_value(TrackResult {
                track: track.to_track(),
            })
        }
        "library.liked" => {
            let _: LikedParams = decode(params)?;
            let track_ids = library::liked_ids(&conn).map_err(internal)?;
            serde_json::to_value(LikedResult { track_ids })
        }
        "library.set_liked" => {
            let params: SetLikedParams = decode(params)?;
            let track_ids =
                library::set_liked(&conn, &params.track_ids, params.liked).map_err(internal)?;
            serde_json::to_value(LikedResult { track_ids })
        }
        "library.albums" => {
            let params: AlbumsParams = decode(params)?;
            let found = library::albums(
                &conn,
                params.query.as_deref().unwrap_or(""),
                params.limit.unwrap_or(50),
                params.offset.unwrap_or(0),
            )
            .map_err(internal)?;
            serde_json::to_value(AlbumsResult {
                albums: found.albums.iter().map(|album| album.to_album()).collect(),
                total: found.total,
            })
        }
        "library.update_tags" => {
            let params: UpdateTagsParams = decode(params)?;
            let result = crate::tags::update_tags(&conn, &params, Some(&server.art_dir))
                .map_err(internal)?;
            serde_json::to_value(UpdateTagsResult {
                updated: result.updated,
                failed: result.failed,
            })
        }
        "library.artists" => {
            let params: ArtistsParams = decode(params)?;
            let found = library::artists(
                &conn,
                params.query.as_deref().unwrap_or(""),
                params.limit.unwrap_or(50),
                params.offset.unwrap_or(0),
            )
            .map_err(internal)?;
            serde_json::to_value(ArtistsResult {
                artists: found
                    .artists
                    .iter()
                    .map(|artist| artist.to_artist())
                    .collect(),
                total: found.total,
            })
        }
        "queue.get" => serde_json::to_value(queue::queue_get(&conn).map_err(internal)?),
        "queue.add" => {
            let params: QueueAddParams = decode(params)?;
            let state =
                queue::queue_add(&conn, &params.track_ids, params.position).map_err(internal)?;
            serde_json::to_value(QueueAddResult { items: state.items })
        }
        "queue.remove" => {
            let params: QueueRemoveParams = decode(params)?;
            let state = queue::queue_remove(&conn, &params.entry_ids).map_err(internal)?;
            serde_json::to_value(QueueRemoveResult { items: state.items })
        }
        "queue.reorder" => {
            let params: QueueReorderParams = decode(params)?;
            let state = queue::queue_reorder(&conn, &params.entry_ids).map_err(internal)?;
            serde_json::to_value(QueueReorderResult { items: state.items })
        }
        "queue.clear" => {
            let _: QueueClearParams = decode(params)?;
            queue::queue_clear(&conn).map_err(internal)?;
            serde_json::to_value(OkResult { ok: true })
        }
        "queue.set_shuffle" => {
            let params: QueueSetShuffleParams = decode(params)?;
            let shuffle = queue::queue_set_shuffle(&conn, params.enabled).map_err(internal)?;
            serde_json::to_value(QueueSetShuffleResult { shuffle })
        }
        "queue.set_repeat" => {
            let params: QueueSetRepeatParams = decode(params)?;
            let repeat = queue::queue_set_repeat(&conn, &params.mode).map_err(internal)?;
            serde_json::to_value(QueueSetRepeatResult { repeat })
        }
        "playlist.list" => serde_json::to_value(playlist::playlist_list(&conn).map_err(internal)?),
        "playlist.get" => {
            let params: PlaylistGetParams = decode(params)?;
            serde_json::to_value(playlist::playlist_get(&conn, params.id).map_err(internal)?)
        }
        "playlist.create" => {
            let params: PlaylistCreateParams = decode(params)?;
            let created = playlist::playlist_create(&conn, &params.name).map_err(internal)?;
            serde_json::to_value(PlaylistCreateResult {
                id: created.id,
                name: created.name,
            })
        }
        "playlist.create_from_queue" => {
            let params: PlaylistCreateFromQueueParams = decode(params)?;
            serde_json::to_value(
                playlist::playlist_create_from_queue(&conn, &params.name).map_err(internal)?,
            )
        }
        "playlist.rename" => {
            let params: PlaylistRenameParams = decode(params)?;
            let renamed =
                playlist::playlist_rename(&conn, params.id, &params.name).map_err(internal)?;
            serde_json::to_value(PlaylistCreateResult {
                id: renamed.id,
                name: renamed.name,
            })
        }
        "playlist.delete" => {
            let params: PlaylistDeleteParams = decode(params)?;
            playlist::playlist_delete(&conn, params.id).map_err(internal)?;
            serde_json::to_value(OkResult { ok: true })
        }
        "playlist.add" => {
            let params: PlaylistAddParams = decode(params)?;
            let result =
                playlist::playlist_add(&conn, params.id, &params.track_ids, params.position)
                    .map_err(internal)?;
            serde_json::to_value(PlaylistAddResult {
                entries: result.entries,
            })
        }
        "playlist.remove" => {
            let params: PlaylistRemoveParams = decode(params)?;
            let result =
                playlist::playlist_remove(&conn, params.id, &params.entry_ids).map_err(internal)?;
            serde_json::to_value(PlaylistRemoveResult {
                entries: result.entries,
            })
        }
        "playlist.reorder" => {
            let params: PlaylistReorderParams = decode(params)?;
            let result = playlist::playlist_reorder(&conn, params.id, &params.entry_ids)
                .map_err(internal)?;
            serde_json::to_value(PlaylistReorderResult {
                entries: result.entries,
            })
        }
        "playlist.export" => {
            let params: PlaylistExportParams = decode(params)?;
            let result = playlist::playlist_export(
                &conn,
                params.id,
                Path::new(&params.path),
                params.relative.unwrap_or(true),
                params.force.unwrap_or(false),
                params.missing.as_deref() == Some("skip"),
            )
            .map_err(internal)?;
            serde_json::to_value(PlaylistExportResult {
                path: result.path,
                count: result.count,
                missing: result.missing,
            })
        }
        "playlist.export_queue" => {
            let params: PlaylistExportQueueParams = decode(params)?;
            let result = playlist::playlist_export_queue(
                &conn,
                Path::new(&params.path),
                params.relative.unwrap_or(true),
                params.force.unwrap_or(false),
                params.missing.as_deref() == Some("skip"),
            )
            .map_err(internal)?;
            serde_json::to_value(PlaylistExportResult {
                path: result.path,
                count: result.count,
                missing: result.missing,
            })
        }
        "player.play" => {
            let params: PlayerPlayParams = decode(params)?;
            let player = &mut *playback;
            let track = match params.track_id {
                Some(id) => library::track(&conn, id)
                    .map_err(internal)?
                    .map(|row| row.to_track()),
                None => {
                    let snapshot = queue::queue_snapshot(&conn).map_err(internal)?;
                    snapshot
                        .result
                        .items
                        .iter()
                        .find(|item| Some(item.entry_id) == snapshot.current_entry_id)
                        .map(|item| item.track.clone())
                }
            };
            let Some(track) = track else {
                return Err(RpcError::new(APPLICATION_ERROR, "no track to play"));
            };
            let offset = if params.track_id.is_none() {
                conn.query_row(
                    "SELECT position_ms FROM queue_state WHERE id = 1",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap_or(0)
            } else {
                0
            };
            let snapshot = queue::queue_snapshot(&conn).map_err(internal)?;
            let mut items: Vec<(sirius_audio_protocol::methods::Track, std::path::PathBuf)> =
                match snapshot
                    .result
                    .items
                    .iter()
                    .position(|item| item.track_id == track.id)
                {
                    Some(start) => snapshot
                        .result
                        .items
                        .iter()
                        .skip(start)
                        .take(20)
                        .map(|item| {
                            (
                                item.track.clone(),
                                std::path::PathBuf::from(&item.track.path),
                            )
                        })
                        .collect(),
                    None => vec![(track.clone(), std::path::PathBuf::from(&track.path))],
                };
            if snapshot.result.shuffle && items.len() > 2 {
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_nanos() as u64)
                    .unwrap_or(1);
                let mut seed = nanos | 1;
                for index in (2..items.len()).rev() {
                    seed = seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    let target = 1 + (seed as usize % (index - 1));
                    items.swap(index, target);
                }
            }
            player.play_queue(items, offset).map_err(internal)?;
            if let Some(item) = snapshot
                .result
                .items
                .iter()
                .find(|item| item.track_id == track.id)
            {
                queue::queue_set_current(&conn, item.entry_id).map_err(internal)?;
            }
            persist_position(&conn, player);
            serde_json::to_value(PlayerPlayResult {
                state: player.state().state,
                track: Some(track),
            })
        }
        "player.pause" => {
            let player = &mut *playback;
            player.pause();
            persist_position(&conn, player);
            serde_json::to_value(PlayerPauseResult {
                state: player.state().state,
            })
        }
        "player.toggle" => {
            let player = &mut *playback;
            player.toggle();
            persist_position(&conn, player);
            serde_json::to_value(PlayerToggleResult {
                state: player.state().state,
            })
        }
        "player.stop" => {
            let player = &mut *playback;
            player.stop();
            persist_position(&conn, player);
            serde_json::to_value(PlayerStopResult {
                state: player.state().state,
            })
        }
        "player.seek" => {
            let params: PlayerSeekParams = decode(params)?;
            let player = &mut *playback;
            let position_ms = player.seek(params.position_ms).map_err(internal)?;
            persist_position(&conn, player);
            serde_json::to_value(PlayerSeekResult { position_ms })
        }
        "player.volume" => {
            let params: PlayerVolumeParams = decode(params)?;
            let player = &mut *playback;
            let volume = player.set_volume(params.volume);
            queue::queue_set_volume(&conn, volume).map_err(internal)?;
            serde_json::to_value(PlayerVolumeResult { volume })
        }
        "player.state" => {
            let _: PlayerStateParams = decode(params)?;
            let player = &mut *playback;
            serde_json::to_value(player.state())
        }
        "player.next" | "player.previous" => {
            let forward = method == "player.next";
            let snapshot = queue::queue_snapshot(&conn).map_err(internal)?;
            let current = snapshot
                .result
                .items
                .iter()
                .position(|item| Some(item.entry_id) == snapshot.current_entry_id);
            let next = match (forward, current) {
                (true, Some(index)) => snapshot.result.items.get(index + 1),
                (false, Some(index)) if index > 0 => snapshot.result.items.get(index - 1),
                _ => snapshot.result.items.first(),
            };
            let Some(item) = next else {
                return Err(RpcError::new(APPLICATION_ERROR, "queue is empty"));
            };
            let player = &mut *playback;
            player
                .play(item.track.clone(), Path::new(&item.track.path))
                .map_err(internal)?;
            queue::queue_set_current(&conn, item.entry_id).map_err(internal)?;
            if forward {
                serde_json::to_value(PlayerNextResult {
                    state: player.state().state,
                    track: Some(item.track.clone()),
                })
            } else {
                serde_json::to_value(PlayerPreviousResult {
                    state: player.state().state,
                    track: Some(item.track.clone()),
                })
            }
        }
        "player.devices" => serde_json::to_value(PlayerDevicesResult {
            devices: PlaybackEngine::devices(),
        }),
        "player.set_device" => {
            let params: PlayerSetDeviceParams = decode(params)?;
            let player = &mut *playback;
            let name = player.set_device(&params.id).map_err(internal)?;
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('output_device', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![name],
            )
            .map_err(|error| RpcError::new(INTERNAL_ERROR, error.to_string()))?;
            serde_json::to_value(PlayerSetDeviceResult {
                device: sirius_audio_protocol::player::AudioDevice {
                    id: name.clone(),
                    name,
                    is_default: false,
                },
            })
        }
        "player.crossfade" => {
            let _: PlayerCrossfadeParams = decode(params)?;
            let player = &*playback;
            serde_json::to_value(PlayerCrossfadeResult {
                crossfade_ms: player.crossfade_ms(),
            })
        }
        "player.set_crossfade" => {
            let ms = params
                .get("crossfade_ms")
                .and_then(Value::as_i64)
                .ok_or_else(|| RpcError::new(INVALID_PARAMS, "crossfade_ms is required"))?;
            let player = &mut *playback;
            player.set_crossfade(ms);
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('crossfade_ms', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![player.crossfade_ms().to_string()],
            )
            .map_err(|error| RpcError::new(INTERNAL_ERROR, error.to_string()))?;
            serde_json::to_value(json!({ "crossfade_ms": player.crossfade_ms() }))
        }
        "visualizer.subscribe" => {
            let params: VisualizerSubscribeParams = decode(params)?;
            let bands = params.bands.unwrap_or(64).clamp(8, 128) as usize;
            if let Ok(mut subscription) = subscription.lock() {
                *subscription = Some(bands);
            }
            serde_json::to_value(VisualizerSubscribeResult {
                subscription_id: 1,
                bands: bands as i64,
            })
        }
        "visualizer.unsubscribe" => {
            let _: VisualizerUnsubscribeParams = decode(params)?;
            if let Ok(mut subscription) = subscription.lock() {
                *subscription = None;
            }
            serde_json::to_value(OkResult { ok: true })
        }
        _ => {
            return Err(RpcError::new(
                METHOD_NOT_FOUND,
                format!("unknown method `{method}`"),
            ))
        }
    };
    result.map_err(|error| RpcError::new(INTERNAL_ERROR, format!("serializing response: {error}")))
}

fn decode<T: serde::de::DeserializeOwned>(params: &Value) -> std::result::Result<T, RpcError> {
    serde_json::from_value(params.clone())
        .map_err(|error| RpcError::new(INVALID_PARAMS, format!("invalid params: {error}")))
}

fn internal(error: crate::error::EngineError) -> RpcError {
    RpcError::new(INTERNAL_ERROR, error.to_string())
}
