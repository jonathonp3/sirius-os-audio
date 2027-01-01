//! MCP stdio bridge for controlling a running Sirius Audio daemon.
//!
//! The bridge never opens the database or starts a daemon. It connects lazily
//! to the daemon socket, keeps one connection while the MCP process runs, and
//! uses the public daemon RPCs through the typed client.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

use sirius_audio_client::{Client, ClientError};
use sirius_audio_protocol::library::{LikedParams, LikedResult, SetLikedParams};
use sirius_audio_protocol::methods::{SearchParams, SearchResult};
use sirius_audio_protocol::player::{
    PlayerNextResult, PlayerPauseResult, PlayerPlayParams, PlayerPlayResult, PlayerPreviousResult,
    PlayerSeekParams, PlayerSeekResult, PlayerStateParams, PlayerStateResult, PlayerStopResult,
    PlayerVolumeParams, PlayerVolumeResult,
};
use sirius_audio_protocol::playlist::{
    PlaylistAddParams, PlaylistAddResult, PlaylistGetParams, PlaylistGetResult, PlaylistListParams,
    PlaylistListResult, PlaylistRemoveParams, PlaylistRemoveResult,
};
use sirius_audio_protocol::queue::{
    QueueAddParams, QueueAddResult, QueueClearParams, QueueClearResult, QueueGetParams,
    QueueGetResult, QueueRemoveParams, QueueRemoveResult, QueueSetRepeatParams,
    QueueSetRepeatResult, QueueSetShuffleParams, QueueSetShuffleResult,
};
use sirius_audio_protocol::EmptyParams;

const JSON_RPC_VERSION: &str = "2.0";
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";
const SERVER_NAME: &str = "sirius-audio";
const DEFAULT_SEARCH_LIMIT: i64 = 50;
const MAX_SEARCH_LIMIT: i64 = 500;
const MAX_BATCH_IDS: usize = 500;

pub struct McpServer {
    socket: PathBuf,
    client: Option<Client>,
}

impl McpServer {
    fn new(socket: Option<PathBuf>) -> Self {
        Self {
            socket: socket.unwrap_or_else(sirius_audio_client::default_socket),
            client: None,
        }
    }

    fn handle_line(&mut self, line: &str) -> Option<String> {
        let request: Value = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(error) => {
                return Some(rpc_error(
                    Value::Null,
                    -32700,
                    format!("parse error: {error}"),
                ))
            }
        };
        let Some(object) = request.as_object() else {
            return Some(rpc_error(
                Value::Null,
                -32600,
                "request must be a JSON object".into(),
            ));
        };
        let id = object.get("id").cloned()?;
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return Some(rpc_error(id, -32600, "missing method".into()));
        };
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => Ok(initialize_result(&params)),
            "ping" => Ok(json!({})),
            "server/discover" => Err((-32601, "Method not found".into())),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => Ok(self.call_tool(&params)),
            other => Err((-32601, format!("unknown method `{other}`"))),
        };
        Some(match result {
            Ok(result) => rpc_result(id, result),
            Err((code, message)) => rpc_error(id, code, message),
        })
    }

    fn call_tool(&mut self, params: &Value) -> Value {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return tool_error("tools/call requires a tool name".into());
        };
        let arguments = match params.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(value) if value.is_object() => value.clone(),
            Some(_) => return tool_error("tool arguments must be a JSON object".into()),
        };
        let request = match parse_tool_call(name, &arguments) {
            Ok(request) => request,
            Err(message) => return tool_error(message),
        };
        match self.execute(request) {
            Ok(result) => tool_result(result),
            Err(message) => tool_error(message),
        }
    }

    fn client(&mut self) -> Result<&Client, String> {
        let connected = self.client.as_ref().is_some_and(Client::is_connected);
        if !connected {
            self.client = Some(
                Client::connect(&self.socket)
                    .map_err(|error| connect_error(&self.socket, error))?,
            );
        }
        Ok(self.client.as_ref().expect("client connected"))
    }

    fn execute(&mut self, request: ToolRequest) -> Result<Value, String> {
        let client = self.client()?;
        execute_request(client, request)
    }
}

pub fn run(socket: Option<PathBuf>) -> anyhow::Result<()> {
    let mut server = McpServer::new(socket);
    let stdin = std::io::stdin();
    let mut input = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                return Err(anyhow::anyhow!("reading MCP stdin: {error}"));
            }
        }
        if line.trim().is_empty() {
            continue;
        }
        let Some(response) = server.handle_line(&line) else {
            continue;
        };
        if writeln!(output, "{response}").is_err() || output.flush().is_err() {
            break;
        }
    }
    Ok(())
}

fn initialize_result(params: &Value) -> Value {
    let protocol_version = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_PROTOCOL_VERSION)
        .to_string();
    json!({
        "protocolVersion": protocol_version,
        "capabilities": {
            "tools": { "listChanged": false }
        },
        "serverInfo": {
            "name": SERVER_NAME,
            "version": env!("CARGO_PKG_VERSION")
        },
        "instructions": "Controls a running Sirius Audio daemon. Start the daemon (or launch Rigel/Bellatrix) before calling tools; this server never starts one. Use get_state/get_queue to inspect playback, search_library to find library track ids, then play or queue tools. Track ids, queue entry ids, playlist ids and playlist entry ids are distinct."
    })
}

fn ensure_only(args: &Value, allowed: &[&str]) -> Result<(), String> {
    let object = args
        .as_object()
        .ok_or_else(|| "tool arguments must be a JSON object".to_string())?;
    if let Some(unknown) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        let allowed = if allowed.is_empty() {
            "none".to_string()
        } else {
            allowed.join(", ")
        };
        return Err(format!(
            "unknown argument `{unknown}` for this tool; allowed arguments: {allowed}"
        ));
    }
    Ok(())
}

fn no_args(args: &Value) -> Result<(), String> {
    ensure_only(args, &[])
}

fn required_i64(args: &Value, name: &str) -> Result<i64, String> {
    let value = args
        .get(name)
        .ok_or_else(|| format!("`{name}` is required"))?;
    value
        .as_i64()
        .ok_or_else(|| format!("`{name}` must be an integer"))
}

fn optional_i64(args: &Value, name: &str) -> Result<Option<i64>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| format!("`{name}` must be an integer")),
    }
}

fn positive_i64(args: &Value, name: &str) -> Result<i64, String> {
    let value = required_i64(args, name)?;
    if value <= 0 {
        return Err(format!("`{name}` must be a positive integer"));
    }
    Ok(value)
}

fn required_f64(args: &Value, name: &str) -> Result<f64, String> {
    let value = args
        .get(name)
        .ok_or_else(|| format!("`{name}` is required"))?;
    let number = value
        .as_f64()
        .ok_or_else(|| format!("`{name}` must be a number"))?;
    if !number.is_finite() {
        return Err(format!("`{name}` must be a finite number"));
    }
    Ok(number)
}

fn required_bool(args: &Value, name: &str) -> Result<bool, String> {
    let value = args
        .get(name)
        .ok_or_else(|| format!("`{name}` is required"))?;
    value
        .as_bool()
        .ok_or_else(|| format!("`{name}` must be true or false"))
}

fn required_string(args: &Value, name: &str) -> Result<String, String> {
    let value = args
        .get(name)
        .ok_or_else(|| format!("`{name}` is required"))?;
    value
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("`{name}` must be a string"))
}

fn id_list(args: &Value, name: &str) -> Result<Vec<i64>, String> {
    let value = args
        .get(name)
        .ok_or_else(|| format!("`{name}` is required"))?;
    let items = value
        .as_array()
        .ok_or_else(|| format!("`{name}` must be an array of positive integers"))?;
    if items.is_empty() {
        return Err(format!("`{name}` must contain at least one id"));
    }
    if items.len() > MAX_BATCH_IDS {
        return Err(format!("`{name}` must contain at most {MAX_BATCH_IDS} ids"));
    }
    let mut ids = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let id = item
            .as_i64()
            .ok_or_else(|| format!("`{name}[{index}]` must be an integer"))?;
        if id <= 0 {
            return Err(format!("`{name}[{index}]` must be a positive integer"));
        }
        ids.push(id);
    }
    Ok(ids)
}

fn nonnegative_position(args: &Value, name: &str) -> Result<Option<i64>, String> {
    let position = optional_i64(args, name)?;
    if position.is_some_and(|value| value < 0) {
        return Err(format!("`{name}` must be zero or greater"));
    }
    Ok(position)
}

/// A validated tool invocation. Keeping this separate from execution lets the
/// argument checks run before any daemon connection is attempted.
#[derive(Debug, Clone, PartialEq)]
enum ToolRequest {
    GetState,
    NowPlaying,
    Play {
        track_id: Option<i64>,
    },
    Pause,
    Stop,
    Next,
    Previous,
    Seek {
        position_ms: i64,
    },
    SetVolume {
        volume: f64,
    },
    SetRepeat {
        mode: String,
    },
    SetShuffle {
        enabled: bool,
    },
    SearchLibrary {
        query: String,
        limit: i64,
        offset: i64,
    },
    ListLiked,
    SetLiked {
        track_ids: Vec<i64>,
        liked: bool,
    },
    GetQueue,
    AddToQueue {
        track_ids: Vec<i64>,
        position: Option<i64>,
    },
    RemoveFromQueue {
        entry_ids: Vec<i64>,
    },
    ClearQueue,
    ListPlaylists,
    GetPlaylist {
        playlist_id: i64,
    },
    PlayPlaylist {
        playlist_id: i64,
    },
    AddToPlaylist {
        playlist_id: i64,
        track_ids: Vec<i64>,
        position: Option<i64>,
    },
    RemoveFromPlaylist {
        playlist_id: i64,
        entry_ids: Vec<i64>,
    },
}

fn parse_tool_call(name: &str, args: &Value) -> Result<ToolRequest, String> {
    if !args.is_object() {
        return Err("tool arguments must be a JSON object".into());
    }
    match name {
        "get_state" => {
            no_args(args)?;
            Ok(ToolRequest::GetState)
        }
        "now_playing" => {
            no_args(args)?;
            Ok(ToolRequest::NowPlaying)
        }
        "play" => {
            ensure_only(args, &["track_id"])?;
            let track_id = optional_i64(args, "track_id")?;
            if track_id.is_some_and(|value| value <= 0) {
                return Err("`track_id` must be a positive integer".into());
            }
            Ok(ToolRequest::Play { track_id })
        }
        "pause" => {
            no_args(args)?;
            Ok(ToolRequest::Pause)
        }
        "stop" => {
            no_args(args)?;
            Ok(ToolRequest::Stop)
        }
        "next" => {
            no_args(args)?;
            Ok(ToolRequest::Next)
        }
        "previous" => {
            no_args(args)?;
            Ok(ToolRequest::Previous)
        }
        "seek" => {
            ensure_only(args, &["position_ms"])?;
            let position_ms = required_i64(args, "position_ms")?;
            if position_ms < 0 {
                return Err("`position_ms` must be zero or greater".into());
            }
            Ok(ToolRequest::Seek { position_ms })
        }
        "set_volume" => {
            ensure_only(args, &["volume"])?;
            let volume = required_f64(args, "volume")?;
            if !(0.0..=1.0).contains(&volume) {
                return Err(
                    "`volume` must be between 0.0 and 1.0, where 1.0 is full volume".into(),
                );
            }
            Ok(ToolRequest::SetVolume { volume })
        }
        "set_repeat" => {
            ensure_only(args, &["mode"])?;
            let mode = required_string(args, "mode")?;
            if !matches!(mode.as_str(), "off" | "all" | "one") {
                return Err("`mode` must be one of \"off\", \"all\", or \"one\"".into());
            }
            Ok(ToolRequest::SetRepeat { mode })
        }
        "set_shuffle" => {
            ensure_only(args, &["enabled"])?;
            let enabled = required_bool(args, "enabled")?;
            Ok(ToolRequest::SetShuffle { enabled })
        }
        "search_library" => {
            ensure_only(args, &["query", "limit", "offset"])?;
            let query = required_string(args, "query")?;
            let limit = optional_i64(args, "limit")?.unwrap_or(DEFAULT_SEARCH_LIMIT);
            if !(1..=MAX_SEARCH_LIMIT).contains(&limit) {
                return Err(format!("`limit` must be between 1 and {MAX_SEARCH_LIMIT}"));
            }
            let offset = optional_i64(args, "offset")?.unwrap_or(0);
            if offset < 0 {
                return Err("`offset` must be zero or greater".into());
            }
            Ok(ToolRequest::SearchLibrary {
                query,
                limit,
                offset,
            })
        }
        "list_liked" => {
            no_args(args)?;
            Ok(ToolRequest::ListLiked)
        }
        "set_liked" => {
            ensure_only(args, &["track_ids", "liked"])?;
            let track_ids = id_list(args, "track_ids")?;
            let liked = required_bool(args, "liked")?;
            Ok(ToolRequest::SetLiked { track_ids, liked })
        }
        "get_queue" => {
            no_args(args)?;
            Ok(ToolRequest::GetQueue)
        }
        "add_to_queue" => {
            ensure_only(args, &["track_ids", "position"])?;
            let track_ids = id_list(args, "track_ids")?;
            let position = nonnegative_position(args, "position")?;
            Ok(ToolRequest::AddToQueue {
                track_ids,
                position,
            })
        }
        "remove_from_queue" => {
            ensure_only(args, &["entry_ids"])?;
            let entry_ids = id_list(args, "entry_ids")?;
            Ok(ToolRequest::RemoveFromQueue { entry_ids })
        }
        "clear_queue" => {
            no_args(args)?;
            Ok(ToolRequest::ClearQueue)
        }
        "list_playlists" => {
            no_args(args)?;
            Ok(ToolRequest::ListPlaylists)
        }
        "get_playlist" => {
            ensure_only(args, &["playlist_id"])?;
            let playlist_id = positive_i64(args, "playlist_id")?;
            Ok(ToolRequest::GetPlaylist { playlist_id })
        }
        "play_playlist" => {
            ensure_only(args, &["playlist_id"])?;
            let playlist_id = positive_i64(args, "playlist_id")?;
            Ok(ToolRequest::PlayPlaylist { playlist_id })
        }
        "add_to_playlist" => {
            ensure_only(args, &["playlist_id", "track_ids", "position"])?;
            let playlist_id = positive_i64(args, "playlist_id")?;
            let track_ids = id_list(args, "track_ids")?;
            let position = nonnegative_position(args, "position")?;
            Ok(ToolRequest::AddToPlaylist {
                playlist_id,
                track_ids,
                position,
            })
        }
        "remove_from_playlist" => {
            ensure_only(args, &["playlist_id", "entry_ids"])?;
            let playlist_id = positive_i64(args, "playlist_id")?;
            let entry_ids = id_list(args, "entry_ids")?;
            Ok(ToolRequest::RemoveFromPlaylist {
                playlist_id,
                entry_ids,
            })
        }
        other => Err(format!("unknown tool `{other}`")),
    }
}

fn execute_request(client: &Client, request: ToolRequest) -> Result<Value, String> {
    match request {
        ToolRequest::GetState | ToolRequest::NowPlaying => {
            let playback: PlayerStateResult = call(client, "player.state", &PlayerStateParams {})?;
            let queue: QueueGetResult = call(client, "queue.get", &QueueGetParams {})?;
            Ok(json!({
                "playback": playback,
                "queue": {
                    "position": queue.position,
                    "length": queue.items.len(),
                    "shuffle": queue.shuffle,
                    "repeat": queue.repeat
                }
            }))
        }
        ToolRequest::Play { track_id } => {
            let result: PlayerPlayResult =
                call(client, "player.play", &PlayerPlayParams { track_id })?;
            encode(&result)
        }
        ToolRequest::Pause => {
            let result: PlayerPauseResult = call(client, "player.pause", &EmptyParams {})?;
            encode(&result)
        }
        ToolRequest::Stop => {
            let result: PlayerStopResult = call(client, "player.stop", &EmptyParams {})?;
            encode(&result)
        }
        ToolRequest::Next => {
            let result: PlayerNextResult = call(client, "player.next", &EmptyParams {})?;
            encode(&result)
        }
        ToolRequest::Previous => {
            let result: PlayerPreviousResult = call(client, "player.previous", &EmptyParams {})?;
            encode(&result)
        }
        ToolRequest::Seek { position_ms } => {
            let result: PlayerSeekResult =
                call(client, "player.seek", &PlayerSeekParams { position_ms })?;
            encode(&result)
        }
        ToolRequest::SetVolume { volume } => {
            let result: PlayerVolumeResult =
                call(client, "player.volume", &PlayerVolumeParams { volume })?;
            encode(&result)
        }
        ToolRequest::SetRepeat { mode } => {
            let result: QueueSetRepeatResult =
                call(client, "queue.set_repeat", &QueueSetRepeatParams { mode })?;
            encode(&result)
        }
        ToolRequest::SetShuffle { enabled } => {
            let result: QueueSetShuffleResult = call(
                client,
                "queue.set_shuffle",
                &QueueSetShuffleParams { enabled },
            )?;
            encode(&result)
        }
        ToolRequest::SearchLibrary {
            query,
            limit,
            offset,
        } => {
            let result: SearchResult = call(
                client,
                "library.search",
                &SearchParams {
                    query,
                    limit: Some(limit),
                    offset: Some(offset),
                },
            )?;
            encode(&result)
        }
        ToolRequest::ListLiked => {
            let result: LikedResult = call(client, "library.liked", &LikedParams {})?;
            encode(&result)
        }
        ToolRequest::SetLiked { track_ids, liked } => {
            let result: LikedResult = call(
                client,
                "library.set_liked",
                &SetLikedParams { track_ids, liked },
            )?;
            encode(&result)
        }
        ToolRequest::GetQueue => {
            let result: QueueGetResult = call(client, "queue.get", &QueueGetParams {})?;
            encode(&result)
        }
        ToolRequest::AddToQueue {
            track_ids,
            position,
        } => {
            let result: QueueAddResult = call(
                client,
                "queue.add",
                &QueueAddParams {
                    track_ids,
                    position,
                },
            )?;
            encode(&result)
        }
        ToolRequest::RemoveFromQueue { entry_ids } => {
            let result: QueueRemoveResult =
                call(client, "queue.remove", &QueueRemoveParams { entry_ids })?;
            encode(&result)
        }
        ToolRequest::ClearQueue => {
            let result: QueueClearResult = call(client, "queue.clear", &QueueClearParams {})?;
            encode(&result)
        }
        ToolRequest::ListPlaylists => {
            let result: PlaylistListResult = call(client, "playlist.list", &PlaylistListParams {})?;
            encode(&result)
        }
        ToolRequest::GetPlaylist { playlist_id } => {
            let result: PlaylistGetResult = call(
                client,
                "playlist.get",
                &PlaylistGetParams { id: playlist_id },
            )?;
            encode(&result)
        }
        ToolRequest::PlayPlaylist { playlist_id } => {
            let playlist: PlaylistGetResult = call(
                client,
                "playlist.get",
                &PlaylistGetParams { id: playlist_id },
            )?;
            let track_ids: Vec<i64> = playlist
                .entries
                .iter()
                .map(|entry| entry.track_id)
                .collect();
            if track_ids.is_empty() {
                return Err(format!(
                    "playlist {} ({}) has no tracks to play",
                    playlist.id, playlist.name
                ));
            }
            let first_track_id = track_ids[0];
            let _: QueueClearResult = call(client, "queue.clear", &QueueClearParams {})?;
            let _: QueueAddResult = call(
                client,
                "queue.add",
                &QueueAddParams {
                    track_ids: track_ids.clone(),
                    position: None,
                },
            )?;
            match call::<PlayerPlayResult>(
                client,
                "player.play",
                &PlayerPlayParams {
                    track_id: Some(first_track_id),
                },
            ) {
                Ok(result) => Ok(json!({
                    "playlist_id": playlist.id,
                    "name": playlist.name,
                    "queued": track_ids.len(),
                    "playback": result
                })),
                Err(message) => Err(format!(
                    "playlist {} ({}) was loaded into the queue ({} tracks) but playback could not start: {message}",
                    playlist.id,
                    playlist.name,
                    track_ids.len()
                )),
            }
        }
        ToolRequest::AddToPlaylist {
            playlist_id,
            track_ids,
            position,
        } => {
            let _: PlaylistAddResult = call(
                client,
                "playlist.add",
                &PlaylistAddParams {
                    id: playlist_id,
                    track_ids,
                    position,
                },
            )?;
            let updated: PlaylistGetResult = call(
                client,
                "playlist.get",
                &PlaylistGetParams { id: playlist_id },
            )?;
            encode(&updated)
        }
        ToolRequest::RemoveFromPlaylist {
            playlist_id,
            entry_ids,
        } => {
            let _: PlaylistRemoveResult = call(
                client,
                "playlist.remove",
                &PlaylistRemoveParams {
                    id: playlist_id,
                    entry_ids,
                },
            )?;
            let updated: PlaylistGetResult = call(
                client,
                "playlist.get",
                &PlaylistGetParams { id: playlist_id },
            )?;
            encode(&updated)
        }
    }
}

fn call<T: DeserializeOwned>(
    client: &Client,
    method: &str,
    params: &impl Serialize,
) -> Result<T, String> {
    client.call(method, params).map_err(call_error)
}

fn encode<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| format!("could not encode daemon result: {error}"))
}

fn tool_result(value: Value) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string());
    json!({
        "content": [{ "type": "text", "text": text }]
    })
}

fn tool_error(message: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true
    })
}

fn rpc_result(id: Value, result: Value) -> String {
    json!({
        "jsonrpc": JSON_RPC_VERSION,
        "id": id,
        "result": result
    })
    .to_string()
}

fn rpc_error(id: Value, code: i64, message: String) -> String {
    json!({
        "jsonrpc": JSON_RPC_VERSION,
        "id": id,
        "error": { "code": code, "message": message }
    })
    .to_string()
}

fn connect_error(socket: &Path, error: ClientError) -> String {
    format!(
        "could not connect to the Sirius Audio daemon at {}: {error}. Start it with `sirius-audio daemon` (or launch Rigel/Bellatrix) and retry; this MCP server does not start a daemon.",
        socket.display()
    )
}

fn call_error(error: ClientError) -> String {
    match error {
        ClientError::Rpc { code, message } => {
            format!("daemon error: {message} (code {code})")
        }
        ClientError::Io(message) => format!("daemon connection error: {message}"),
        ClientError::Protocol(message) => {
            format!("invalid response from the daemon: {message}")
        }
        ClientError::Timeout => "the daemon did not respond within 30 seconds".into(),
        ClientError::Closed => "the daemon closed the connection".into(),
    }
}

fn id_property(description: &str) -> Value {
    json!({
        "type": "integer",
        "minimum": 1,
        "description": description
    })
}

fn id_list_property(description: &str) -> Value {
    json!({
        "type": "array",
        "items": { "type": "integer", "minimum": 1 },
        "minItems": 1,
        "maxItems": MAX_BATCH_IDS,
        "description": description
    })
}

fn object_schema(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false
    });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

fn no_argument_schema() -> Value {
    object_schema(json!({}), &[])
}

fn tool_definitions() -> Value {
    let track_id = "Library track id (positive integer) from search_library, list_liked, get_queue, get_playlist or get_state. Track ids are not queue entry ids or playlist entry ids.";
    let queue_entry_id = "Queue entry id from get_queue, not a track id. Duplicate tracks in the queue have distinct entry ids.";
    let playlist_id = "Playlist id from list_playlists.";
    let playlist_entry_id = "Playlist entry id from get_playlist, not a track id.";
    let position =
        "Zero-based insertion index. Omit to append; the daemon clamps values past the end.";
    json!([
        {
            "name": "get_state",
            "description": "Return a read-only snapshot of the running daemon: playback state (state, current track, position_ms, duration_ms, volume, device) and queue state (zero-based current queue position, queue length, shuffle, repeat).",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "now_playing",
            "description": "Alias for get_state: the current track, transport position, volume, and queue mode.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "play",
            "description": "Start or resume playback. Without track_id, resumes the current queue entry (or reports an error when nothing is queued). With track_id, starts that library track; if it is in the queue, that entry becomes current and playback continues from it. Does not add tracks to the queue.",
            "inputSchema": object_schema(json!({
                "track_id": id_property(track_id)
            }), &[])
        },
        {
            "name": "pause",
            "description": "Pause playback if it is playing. Returns the resulting state.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "stop",
            "description": "Stop playback and reset the transport position. Returns the resulting state.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "next",
            "description": "Skip to the next queue entry and play it. Errors when the queue is empty.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "previous",
            "description": "Skip to the previous queue entry and play it. Errors when the queue is empty.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "seek",
            "description": "Seek the current track. position_ms is milliseconds from the start of the track; 0 is the beginning and the daemon clamps to the track duration.",
            "inputSchema": object_schema(json!({
                "position_ms": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Milliseconds from the start of the current track."
                }
            }), &["position_ms"])
        },
        {
            "name": "set_volume",
            "description": "Set playback volume from 0.0 to 1.0, where 1.0 is full volume. This is not a percentage.",
            "inputSchema": object_schema(json!({
                "volume": {
                    "type": "number",
                    "minimum": 0.0,
                    "maximum": 1.0,
                    "description": "Playback volume from 0.0 to 1.0."
                }
            }), &["volume"])
        },
        {
            "name": "set_repeat",
            "description": "Set the repeat mode to off, all or one.",
            "inputSchema": object_schema(json!({
                "mode": {
                    "type": "string",
                    "enum": ["off", "all", "one"],
                    "description": "Repeat mode."
                }
            }), &["mode"])
        },
        {
            "name": "set_shuffle",
            "description": "Enable or disable shuffle playback. Stored queue order is not changed.",
            "inputSchema": object_schema(json!({
                "enabled": {
                    "type": "boolean",
                    "description": "True to enable shuffle, false to disable it."
                }
            }), &["enabled"])
        },
        {
            "name": "search_library",
            "description": "Search the library with the daemon's search method. Query matches title, artist, album and path case-insensitively; an empty query lists all tracks. Returns tracks with library ids and metadata plus the total match count.",
            "inputSchema": object_schema(json!({
                "query": {
                    "type": "string",
                    "description": "Search text. Use an empty string to list all tracks."
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_SEARCH_LIMIT,
                    "description": "Maximum tracks to return, default 50."
                },
                "offset": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Zero-based result offset, default 0."
                }
            }), &["query"])
        },
        {
            "name": "list_liked",
            "description": "Return all liked library track ids in ascending id order.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "set_liked",
            "description": "Like or unlike one or more library tracks. Returns the full liked track id set after the change. Ids that do not exist are skipped by the daemon.",
            "inputSchema": object_schema(json!({
                "track_ids": id_list_property(track_id),
                "liked": {
                    "type": "boolean",
                    "description": "True to like the tracks, false to unlike them."
                }
            }), &["track_ids", "liked"])
        },
        {
            "name": "get_queue",
            "description": "Return queue items with stable entry ids, positions and track metadata, plus the current queue position, shuffle and repeat. position is a zero-based queue index and is not an entry id.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "add_to_queue",
            "description": "Append or insert library tracks into the queue. Does not start playback. Returns the resulting queue items.",
            "inputSchema": object_schema(json!({
                "track_ids": id_list_property(track_id),
                "position": {
                    "type": "integer",
                    "minimum": 0,
                    "description": position
                }
            }), &["track_ids"])
        },
        {
            "name": "remove_from_queue",
            "description": "Remove queue entries by stable entry id. Returns the remaining queue items.",
            "inputSchema": object_schema(json!({
                "entry_ids": id_list_property(queue_entry_id)
            }), &["entry_ids"])
        },
        {
            "name": "clear_queue",
            "description": "Remove every entry from the queue. The currently playing track is not stopped; repeat, shuffle and volume are unchanged.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "list_playlists",
            "description": "List playlists with id, name, track count and last-updated time.",
            "inputSchema": no_argument_schema()
        },
        {
            "name": "get_playlist",
            "description": "Return one playlist with its entries: stable playlist entry ids, zero-based positions, track ids and track metadata.",
            "inputSchema": object_schema(json!({
                "playlist_id": id_property(playlist_id)
            }), &["playlist_id"])
        },
        {
            "name": "play_playlist",
            "description": "Replace the current queue with the playlist's tracks and start the first track. This discards the current queue. The daemon has no atomic playlist-play RPC, so the tool calls playlist.get, queue.clear, queue.add and player.play; if playback cannot start (for example no audio output device) the queue has still been replaced. The playlist itself is not modified.",
            "inputSchema": object_schema(json!({
                "playlist_id": id_property(playlist_id)
            }), &["playlist_id"])
        },
        {
            "name": "add_to_playlist",
            "description": "Add library tracks to a playlist, optionally at a zero-based position. Duplicates are allowed. Returns the updated playlist.",
            "inputSchema": object_schema(json!({
                "playlist_id": id_property(playlist_id),
                "track_ids": id_list_property(track_id),
                "position": {
                    "type": "integer",
                    "minimum": 0,
                    "description": position
                }
            }), &["playlist_id", "track_ids"])
        },
        {
            "name": "remove_from_playlist",
            "description": "Remove entries from a playlist by stable playlist entry id. Returns the updated playlist.",
            "inputSchema": object_schema(json!({
                "playlist_id": id_property(playlist_id),
                "entry_ids": id_list_property(playlist_entry_id)
            }), &["playlist_id", "entry_ids"])
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server_without_daemon() -> (tempfile::TempDir, McpServer) {
        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("missing.sock");
        let server = McpServer::new(Some(socket));
        (directory, server)
    }

    fn exchange(server: &mut McpServer, request: Value) -> Value {
        let response = server
            .handle_line(&request.to_string())
            .expect("request should produce a response");
        serde_json::from_str(&response).unwrap()
    }

    fn tool_call(server: &mut McpServer, name: &str, arguments: Value) -> Value {
        exchange(
            server,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            }),
        )
    }

    #[test]
    fn initialize_echoes_protocol_version_and_advertises_tools() {
        let (_directory, mut server) = server_without_daemon();
        let response = exchange(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": "init-1",
                "method": "initialize",
                "params": {
                    "protocolVersion": "2099-01-01",
                    "capabilities": {},
                    "clientInfo": { "name": "test", "version": "1" }
                }
            }),
        );
        assert_eq!(response["id"], "init-1");
        assert_eq!(response["result"]["protocolVersion"], "2099-01-01");
        assert!(response["result"]["capabilities"]["tools"].is_object());
        assert_eq!(response["result"]["serverInfo"]["name"], "sirius-audio");
        assert!(response["result"]["serverInfo"]["version"].is_string());
        assert!(response["result"].get("outputSchema").is_none());
    }

    #[test]
    fn initialize_defaults_protocol_version_when_omitted() {
        let (_directory, mut server) = server_without_daemon();
        let response = exchange(
            &mut server,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        );
        assert_eq!(
            response["result"]["protocolVersion"],
            DEFAULT_PROTOCOL_VERSION
        );
    }

    #[test]
    fn server_discover_is_method_not_found() {
        let (_directory, mut server) = server_without_daemon();
        let response = exchange(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "server/discover",
                "params": {}
            }),
        );
        assert_eq!(response["id"], 7);
        assert_eq!(response["error"]["code"], -32601);
        assert!(response.get("result").is_none());
    }

    #[test]
    fn tools_list_has_expected_names_and_no_output_schema() {
        let (_directory, mut server) = server_without_daemon();
        let response = exchange(
            &mut server,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
        );
        let tools = response["result"]["tools"].as_array().unwrap();
        let mut names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        names.sort_unstable();
        let expected = [
            "add_to_playlist",
            "add_to_queue",
            "clear_queue",
            "get_playlist",
            "get_queue",
            "get_state",
            "list_liked",
            "list_playlists",
            "next",
            "now_playing",
            "pause",
            "play",
            "play_playlist",
            "previous",
            "remove_from_playlist",
            "remove_from_queue",
            "search_library",
            "seek",
            "set_liked",
            "set_repeat",
            "set_shuffle",
            "set_volume",
            "stop",
        ];
        assert_eq!(names, expected);
        let serialized = serde_json::to_string(&response).unwrap();
        assert!(!serialized.contains("outputSchema"));
        for tool in tools {
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
    }

    #[test]
    fn notifications_and_malformed_lines_are_handled() {
        let (_directory, mut server) = server_without_daemon();
        assert!(server
            .handle_line(
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string()
            )
            .is_none());
        let parse_error: Value =
            serde_json::from_str(&server.handle_line("not json").unwrap()).unwrap();
        assert_eq!(parse_error["id"], Value::Null);
        assert_eq!(parse_error["error"]["code"], -32700);
        let invalid: Value = serde_json::from_str(&server.handle_line("[]").unwrap()).unwrap();
        assert_eq!(invalid["error"]["code"], -32600);
        let missing_method: Value = serde_json::from_str(
            &server
                .handle_line(&json!({"jsonrpc": "2.0", "id": 3}).to_string())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(missing_method["error"]["code"], -32600);
        let unknown = exchange(
            &mut server,
            json!({"jsonrpc": "2.0", "id": 4, "method": "unknown/method"}),
        );
        assert_eq!(unknown["error"]["code"], -32601);
        let ping = exchange(
            &mut server,
            json!({"jsonrpc": "2.0", "id": 5, "method": "ping"}),
        );
        assert_eq!(ping["result"], json!({}));
    }

    #[test]
    fn argument_errors_are_tool_errors_and_do_not_need_a_daemon() {
        let (_directory, mut server) = server_without_daemon();
        let cases = [
            (
                "set_volume",
                json!({"volume": 1.5}),
                "`volume` must be between 0.0 and 1.0",
            ),
            (
                "set_volume",
                json!({"volume": "loud"}),
                "`volume` must be a number",
            ),
            (
                "set_repeat",
                json!({"mode": "forever"}),
                "`mode` must be one of",
            ),
            ("seek", json!({"position_ms": -1}), "zero or greater"),
            (
                "seek",
                json!({"position_seconds": 3}),
                "unknown argument `position_seconds`",
            ),
            (
                "add_to_queue",
                json!({"track_ids": [0]}),
                "`track_ids[0]` must be a positive integer",
            ),
            ("add_to_queue", json!({"track_ids": []}), "at least one id"),
            (
                "remove_from_queue",
                json!({"entry_ids": ["1"]}),
                "`entry_ids[0]` must be an integer",
            ),
            (
                "search_library",
                json!({"query": "x", "limit": 0}),
                "`limit` must be between 1 and 500",
            ),
            (
                "search_library",
                json!({"query": "x", "limit": 501}),
                "`limit` must be between 1 and 500",
            ),
            (
                "search_library",
                json!({"query": "x", "offset": -1}),
                "`offset` must be zero or greater",
            ),
            (
                "search_library",
                json!({"limit": 10}),
                "`query` is required",
            ),
            ("get_playlist", json!({"id": 1}), "unknown argument `id`"),
            (
                "play_playlist",
                json!({"playlist_id": 0}),
                "`playlist_id` must be a positive integer",
            ),
            (
                "set_liked",
                json!({"track_ids": [1], "liked": "yes"}),
                "`liked` must be true or false",
            ),
            ("get_queue", json!({"limit": 1}), "unknown argument `limit`"),
            ("unknown_tool", json!({}), "unknown tool `unknown_tool`"),
        ];
        for (name, arguments, expected) in cases {
            let response = tool_call(&mut server, name, arguments);
            let result = &response["result"];
            assert_eq!(result["isError"], true, "{name}: {response}");
            let text = result["content"][0]["text"].as_str().unwrap();
            assert!(
                text.contains(expected),
                "{name}: expected {expected:?} in {text:?}"
            );
        }
    }

    #[test]
    fn tools_without_a_daemon_return_clean_errors() {
        let (_directory, mut server) = server_without_daemon();
        let response = tool_call(&mut server, "get_queue", json!({}));
        assert_eq!(response["result"]["isError"], true);
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Sirius Audio daemon"), "{text}");
        assert!(text.contains("sirius-audio daemon"), "{text}");
        assert!(text.contains("does not start a daemon"), "{text}");
        assert!(!Path::new(&server.socket).exists());
    }

    #[test]
    fn parse_maps_every_tool_to_a_typed_request() {
        let cases: Vec<(&str, Value, ToolRequest)> = vec![
            ("get_state", json!({}), ToolRequest::GetState),
            ("now_playing", json!({}), ToolRequest::NowPlaying),
            (
                "play",
                json!({"track_id": 12}),
                ToolRequest::Play { track_id: Some(12) },
            ),
            ("play", json!({}), ToolRequest::Play { track_id: None }),
            ("pause", json!({}), ToolRequest::Pause),
            ("stop", json!({}), ToolRequest::Stop),
            ("next", json!({}), ToolRequest::Next),
            ("previous", json!({}), ToolRequest::Previous),
            (
                "seek",
                json!({"position_ms": 1500}),
                ToolRequest::Seek { position_ms: 1500 },
            ),
            (
                "set_volume",
                json!({"volume": 0.25}),
                ToolRequest::SetVolume { volume: 0.25 },
            ),
            (
                "set_repeat",
                json!({"mode": "all"}),
                ToolRequest::SetRepeat { mode: "all".into() },
            ),
            (
                "set_shuffle",
                json!({"enabled": true}),
                ToolRequest::SetShuffle { enabled: true },
            ),
            (
                "search_library",
                json!({"query": "miles"}),
                ToolRequest::SearchLibrary {
                    query: "miles".into(),
                    limit: DEFAULT_SEARCH_LIMIT,
                    offset: 0,
                },
            ),
            (
                "search_library",
                json!({"query": "", "limit": 500, "offset": 20}),
                ToolRequest::SearchLibrary {
                    query: String::new(),
                    limit: 500,
                    offset: 20,
                },
            ),
            ("list_liked", json!({}), ToolRequest::ListLiked),
            (
                "set_liked",
                json!({"track_ids": [1, 2, 2], "liked": false}),
                ToolRequest::SetLiked {
                    track_ids: vec![1, 2, 2],
                    liked: false,
                },
            ),
            ("get_queue", json!({}), ToolRequest::GetQueue),
            (
                "add_to_queue",
                json!({"track_ids": [3, 4], "position": 0}),
                ToolRequest::AddToQueue {
                    track_ids: vec![3, 4],
                    position: Some(0),
                },
            ),
            (
                "remove_from_queue",
                json!({"entry_ids": [8, 9]}),
                ToolRequest::RemoveFromQueue {
                    entry_ids: vec![8, 9],
                },
            ),
            ("clear_queue", json!({}), ToolRequest::ClearQueue),
            ("list_playlists", json!({}), ToolRequest::ListPlaylists),
            (
                "get_playlist",
                json!({"playlist_id": 3}),
                ToolRequest::GetPlaylist { playlist_id: 3 },
            ),
            (
                "play_playlist",
                json!({"playlist_id": 3}),
                ToolRequest::PlayPlaylist { playlist_id: 3 },
            ),
            (
                "add_to_playlist",
                json!({"playlist_id": 3, "track_ids": [5], "position": 2}),
                ToolRequest::AddToPlaylist {
                    playlist_id: 3,
                    track_ids: vec![5],
                    position: Some(2),
                },
            ),
            (
                "remove_from_playlist",
                json!({"playlist_id": 3, "entry_ids": [6]}),
                ToolRequest::RemoveFromPlaylist {
                    playlist_id: 3,
                    entry_ids: vec![6],
                },
            ),
        ];
        for (name, arguments, expected) in cases {
            assert_eq!(
                parse_tool_call(name, &arguments).unwrap(),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn tools_call_requires_a_name_and_object_arguments() {
        let (_directory, mut server) = server_without_daemon();
        let missing_name = exchange(
            &mut server,
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {}}),
        );
        assert_eq!(missing_name["result"]["isError"], true);
        let bad_arguments = exchange(
            &mut server,
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "get_queue", "arguments": [] }
            }),
        );
        assert_eq!(bad_arguments["result"]["isError"], true);
        assert!(bad_arguments["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("JSON object"));
    }
}
