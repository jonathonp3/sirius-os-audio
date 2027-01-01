use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct McpProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpProcess {
    fn start(socket: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_sirius-audio"))
            .args(["mcp", "--socket"])
            .arg(socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawning sirius-audio mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin: Some(stdin),
            stdout,
            next_id: 1,
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).unwrap();
            assert!(
                read > 0,
                "MCP server closed stdout before responding to {method}"
            );
            let value: Value = serde_json::from_str(line.trim()).unwrap();
            if value.get("id") == Some(&json!(id)) {
                return value;
            }
        }
    }

    fn tool(&mut self, name: &str, arguments: Value) -> Value {
        self.request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )["result"]
            .clone()
    }

    fn close(self) {
        let McpProcess {
            mut child,
            stdin,
            stdout,
            ..
        } = self;
        drop(stdin);
        drop(stdout);
        let status = child.wait().expect("waiting for sirius-audio mcp");
        assert!(status.success(), "MCP server exited with {status}");
    }
}

fn tool_json(result: &Value) -> Value {
    assert!(
        result.get("isError").is_none(),
        "unexpected tool error: {result}"
    );
    let text = result["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap_or_else(|error| panic!("invalid tool JSON {error}: {text}"))
}

fn tool_error(result: &Value) -> String {
    assert_eq!(result["isError"], true, "expected a tool error: {result}");
    result["content"][0]["text"].as_str().unwrap().to_string()
}

fn track_ids(value: &Value) -> Vec<i64> {
    value["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["track_id"].as_i64().unwrap())
        .collect()
}

fn wait_for_socket(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return;
        }
        assert!(Instant::now() < deadline, "daemon did not create {path:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn shutdown_daemon(socket: &Path) {
    let client = sirius_audio_client::Client::connect(socket).unwrap();
    let _: sirius_audio_protocol::OkResult = client
        .call("system.shutdown", &json!({ "force": true }))
        .unwrap();
}

#[test]
fn mcp_controls_an_isolated_daemon() {
    let directory = tempfile::tempdir().unwrap();
    let db_path = directory.path().join("library.db");
    let socket_path = directory.path().join("sirius-audio.sock");
    let playlist_id;
    {
        let conn = sirius_audio_engine::db::open_and_migrate(&db_path).unwrap();
        for id in 1..=4 {
            conn.execute(
                "INSERT INTO tracks (id,path,title,artist,album,duration_ms,format,
                                     sample_rate,channels,bitrate,missing,added_at,updated_at)
                 VALUES (?1,?2,?3,'Artist','Album',1000,'wav',8000,1,128,0,1,1)",
                rusqlite::params![
                    id,
                    directory
                        .path()
                        .join(format!("missing-track-{id}.wav"))
                        .display()
                        .to_string(),
                    format!("Track {id}")
                ],
            )
            .unwrap();
        }
        playlist_id = sirius_audio_engine::playlist::playlist_create(&conn, "Test Playlist")
            .unwrap()
            .id;
        sirius_audio_engine::playlist::playlist_add(&conn, playlist_id, &[1, 2, 2], None).unwrap();
    }

    let (done_tx, done_rx) = mpsc::channel();
    let daemon_db = db_path.clone();
    let daemon_socket = socket_path.clone();
    let daemon = std::thread::spawn(move || {
        let _ =
            done_tx.send(sirius_audio_engine::daemon::serve(&daemon_db, &daemon_socket).is_ok());
    });
    wait_for_socket(&socket_path);

    let mut mcp = McpProcess::start(&socket_path);

    let initialize = mcp.request(
        "initialize",
        json!({
            "protocolVersion": "2099-04-01",
            "capabilities": {},
            "clientInfo": { "name": "engine-test", "version": "1" }
        }),
    );
    assert_eq!(initialize["result"]["protocolVersion"], "2099-04-01");
    assert_eq!(initialize["result"]["serverInfo"]["name"], "sirius-audio");
    assert!(initialize["result"]["capabilities"]["tools"].is_object());

    let discover = mcp.request("server/discover", json!({}));
    assert_eq!(discover["error"]["code"], -32601);

    let tools = mcp.request("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    for expected in [
        "get_state",
        "play",
        "search_library",
        "set_liked",
        "get_queue",
        "list_playlists",
        "play_playlist",
        "add_to_playlist",
        "remove_from_playlist",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }
    assert!(!serde_json::to_string(&tools)
        .unwrap()
        .contains("outputSchema"));

    let state = tool_json(&mcp.tool("get_state", json!({})));
    assert_eq!(state["playback"]["state"], "stopped");
    assert_eq!(state["playback"]["volume"], 0.8);
    assert_eq!(state["queue"]["length"], 0);
    assert_eq!(state["queue"]["position"], 0);
    assert_eq!(state["queue"]["shuffle"], false);
    assert_eq!(state["queue"]["repeat"], "off");
    let now_playing = tool_json(&mcp.tool("now_playing", json!({})));
    assert_eq!(now_playing["playback"], state["playback"]);
    assert_eq!(now_playing["queue"], state["queue"]);

    // These transport calls need no audio device while nothing is playing.
    assert_eq!(tool_json(&mcp.tool("pause", json!({})))["state"], "stopped");
    assert_eq!(tool_json(&mcp.tool("stop", json!({})))["state"], "stopped");
    assert_eq!(
        tool_json(&mcp.tool("seek", json!({ "position_ms": 500 })))["position_ms"],
        0
    );
    let play_error = tool_error(&mcp.tool("play", json!({})));
    assert!(play_error.contains("no track to play"), "{play_error}");
    let next_error = tool_error(&mcp.tool("next", json!({})));
    assert!(next_error.contains("queue is empty"), "{next_error}");
    let previous_error = tool_error(&mcp.tool("previous", json!({})));
    assert!(
        previous_error.contains("queue is empty"),
        "{previous_error}"
    );

    let search = tool_json(&mcp.tool(
        "search_library",
        json!({ "query": "Track", "limit": 2, "offset": 0 }),
    ));
    assert_eq!(search["total"], 4);
    assert_eq!(search["tracks"].as_array().unwrap().len(), 2);
    assert_eq!(search["tracks"][0]["id"], 1);
    assert_eq!(search["tracks"][0]["title"], "Track 1");
    assert!(search["tracks"][0]["path"]
        .as_str()
        .unwrap()
        .ends_with(".wav"));

    assert_eq!(
        tool_json(&mcp.tool("list_liked", json!({})))["track_ids"],
        json!([])
    );
    assert_eq!(
        tool_json(&mcp.tool("set_liked", json!({ "track_ids": [2, 4], "liked": true })))
            ["track_ids"],
        json!([2, 4])
    );
    assert_eq!(
        tool_json(&mcp.tool("set_liked", json!({ "track_ids": [2, 99], "liked": false })))
            ["track_ids"],
        json!([4])
    );
    assert_eq!(
        tool_json(&mcp.tool(
            "set_liked",
            json!({ "track_ids": [1, 2, 3], "liked": true })
        ))["track_ids"],
        json!([1, 2, 3, 4])
    );
    assert_eq!(
        tool_json(&mcp.tool("list_liked", json!({})))["track_ids"],
        json!([1, 2, 3, 4])
    );

    let added = tool_json(&mcp.tool("add_to_queue", json!({ "track_ids": [1, 2, 3] })));
    assert_eq!(track_ids(&added), vec![1, 2, 3]);
    let entry_ids: Vec<i64> = added["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["entry_id"].as_i64().unwrap())
        .collect();
    let inserted = tool_json(&mcp.tool("add_to_queue", json!({ "track_ids": [4], "position": 0 })));
    assert_eq!(track_ids(&inserted), vec![4, 1, 2, 3]);
    let removed = tool_json(&mcp.tool("remove_from_queue", json!({ "entry_ids": [entry_ids[1]] })));
    assert_eq!(track_ids(&removed), vec![4, 1, 3]);
    let remaining_ids: Vec<i64> = removed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["entry_id"].as_i64().unwrap())
        .collect();
    assert_eq!(remaining_ids[1], entry_ids[0]);
    assert_eq!(remaining_ids[2], entry_ids[2]);

    let queue = tool_json(&mcp.tool("get_queue", json!({})));
    assert_eq!(track_ids(&queue), vec![4, 1, 3]);
    // The current entry is still Track 1, which moved to position 1 after the
    // insertion at the front.
    assert_eq!(queue["position"], 1);
    assert_eq!(queue["shuffle"], false);
    assert_eq!(queue["repeat"], "off");

    assert_eq!(tool_json(&mcp.tool("clear_queue", json!({})))["ok"], true);
    assert_eq!(
        tool_json(&mcp.tool("get_queue", json!({})))["items"],
        json!([])
    );
    let queue_error = tool_error(&mcp.tool("remove_from_queue", json!({ "entry_ids": [999_999] })));
    assert!(
        queue_error.contains("Queue entry not found"),
        "{queue_error}"
    );

    assert_eq!(
        tool_json(&mcp.tool("set_repeat", json!({ "mode": "all" })))["repeat"],
        "all"
    );
    assert_eq!(
        tool_json(&mcp.tool("set_shuffle", json!({ "enabled": true })))["shuffle"],
        true
    );
    assert_eq!(
        tool_json(&mcp.tool("set_volume", json!({ "volume": 0.3 })))["volume"],
        0.3
    );
    let queue = tool_json(&mcp.tool("get_queue", json!({})));
    assert_eq!(queue["repeat"], "all");
    assert_eq!(queue["shuffle"], true);
    assert_eq!(
        tool_json(&mcp.tool("get_state", json!({})))["playback"]["volume"],
        0.3
    );

    let playlists = tool_json(&mcp.tool("list_playlists", json!({})));
    let listed = playlists["playlists"]
        .as_array()
        .unwrap()
        .iter()
        .find(|playlist| playlist["id"] == json!(playlist_id))
        .expect("test playlist should be listed");
    assert_eq!(listed["name"], "Test Playlist");
    assert_eq!(listed["count"], 3);

    let playlist = tool_json(&mcp.tool("get_playlist", json!({ "playlist_id": playlist_id })));
    let playlist_tracks: Vec<i64> = playlist["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["track_id"].as_i64().unwrap())
        .collect();
    assert_eq!(playlist_tracks, vec![1, 2, 2]);
    let duplicate_ids: Vec<i64> = playlist["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["track_id"] == json!(2))
        .map(|entry| entry["entry_id"].as_i64().unwrap())
        .collect();
    assert_eq!(duplicate_ids.len(), 2);
    assert_ne!(duplicate_ids[0], duplicate_ids[1]);
    let duplicate_entry_id = duplicate_ids[1];

    let updated = tool_json(&mcp.tool(
        "add_to_playlist",
        json!({ "playlist_id": playlist_id, "track_ids": [4], "position": 0 }),
    ));
    let updated_tracks: Vec<i64> = updated["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["track_id"].as_i64().unwrap())
        .collect();
    assert_eq!(updated_tracks, vec![4, 1, 2, 2]);
    assert_eq!(updated["entries"][0]["position"], 0);
    let new_entry_id = updated["entries"][0]["entry_id"].as_i64().unwrap();
    let removed = tool_json(&mcp.tool(
        "remove_from_playlist",
        json!({ "playlist_id": playlist_id, "entry_ids": [new_entry_id] }),
    ));
    let removed_tracks: Vec<i64> = removed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["track_id"].as_i64().unwrap())
        .collect();
    assert_eq!(removed_tracks, vec![1, 2, 2]);

    let removed_duplicate = tool_json(&mcp.tool(
        "remove_from_playlist",
        json!({
            "playlist_id": playlist_id,
            "entry_ids": [duplicate_entry_id]
        }),
    ));
    let duplicate_remaining: Vec<i64> = removed_duplicate["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["track_id"].as_i64().unwrap())
        .collect();
    assert_eq!(duplicate_remaining, vec![1, 2]);

    // The test tracks have no files. play_playlist must still replace the
    // queue, then report the playback failure with that context.
    let _ = tool_json(&mcp.tool("add_to_queue", json!({ "track_ids": [4] })));
    let playback_error =
        tool_error(&mcp.tool("play_playlist", json!({ "playlist_id": playlist_id })));
    assert!(
        playback_error
            .contains("was loaded into the queue (2 tracks) but playback could not start"),
        "{playback_error}"
    );
    let queue = tool_json(&mcp.tool("get_queue", json!({})));
    assert_eq!(track_ids(&queue), vec![1, 2]);

    mcp.close();
    shutdown_daemon(&socket_path);
    assert!(
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or(false),
        "daemon did not stop"
    );
    daemon.join().unwrap();
}
