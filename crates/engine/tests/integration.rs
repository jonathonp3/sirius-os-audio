#[cfg(test)]
mod tests {
    use sirius_audio_engine::audio::AudioSink;
    use serde_json::{json, Value};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use tempfile::NamedTempFile;

    struct RawClient {
        reader: BufReader<UnixStream>,
        writer: UnixStream,
        next_id: i64,
    }

    impl RawClient {
        fn connect(socket: &Path) -> std::io::Result<Self> {
            let stream = UnixStream::connect(socket)?;
            let reader = BufReader::new(stream.try_clone()?);
            Ok(Self {
                reader,
                writer: stream,
                next_id: 1,
            })
        }

        fn call(&mut self, method: &str, params: Value) -> Value {
            let id = self.next_id;
            self.next_id += 1;
            let request = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
            });
            writeln!(self.writer, "{request}").unwrap();
            self.writer.flush().unwrap();
            loop {
                let mut line = String::new();
                self.reader.read_line(&mut line).unwrap();
                let value: Value = serde_json::from_str(&line).unwrap();
                if value.get("id").and_then(Value::as_i64) == Some(id) {
                    return value;
                }
            }
        }
    }

    fn connect_when_ready(socket: &Path) -> RawClient {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match RawClient::connect(socket) {
                Ok(mut client) => {
                    let response = client.call(
                        "system.hello",
                        json!({"client": "daemon-shutdown-test", "version": "0.1.0"}),
                    );
                    assert!(response.get("result").is_some(), "{response}");
                    return client;
                }
                Err(_) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(error) => panic!("daemon did not start: {error}"),
            }
        }
    }

    fn wait_for_clients(client: &mut RawClient, expected: i64) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let response = client.call("system.status", json!({}));
            let clients = response["result"]["clients"].as_i64().unwrap();
            if clients == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "expected {expected} clients, saw {clients}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn daemon_ignores_shutdown_while_another_client_is_connected() {
        let directory = tempfile::tempdir().unwrap();
        let db_path = directory.path().join("library.db");
        let socket_path = directory.path().join("sirius-audio.sock");
        let (done_tx, done_rx) = mpsc::channel();
        let daemon = std::thread::spawn(move || {
            let _ = done_tx.send(
                sirius_audio_engine::daemon::serve(&db_path, &socket_path).is_ok(),
            );
        });

        let mut first = connect_when_ready(&directory.path().join("sirius-audio.sock"));
        let mut second = connect_when_ready(&directory.path().join("sirius-audio.sock"));
        wait_for_clients(&mut first, 2);

        let response = first.call("system.shutdown", json!({}));
        assert_eq!(response["result"]["ok"], true);
        wait_for_clients(&mut second, 2);
        assert!(
            done_rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "daemon stopped while the second client was still connected"
        );

        drop(first);
        wait_for_clients(&mut second, 1);
        let response = second.call("system.shutdown", json!({}));
        assert_eq!(response["result"]["ok"], true);
        drop(second);

        assert!(
            done_rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false),
            "daemon did not stop after the last client requested shutdown"
        );
        daemon.join().unwrap();
    }

    #[test]
    fn test_open_and_migrate() {
        let temp_file = NamedTempFile::new().unwrap();
        let db_path = temp_file.path();

        let conn = sirius_audio_engine::db::open_and_migrate(db_path).unwrap();

        // Check schema version
        let version = sirius_audio_engine::db::schema_version(&conn).unwrap();
        assert_eq!(version, 2);

        // Check that tables exist
        let table_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table'",
                [],
                |row| row.get(0),
            )
            .unwrap();

        // Should have: schema_migrations, library_roots, tracks, playlists,
        // playlist_entries, queue_items, queue_state, settings, tag_edits,
        // track_likes
        assert_eq!(table_count, 10);
    }

    #[test]
    fn test_schema_version_check() {
        let temp_file = NamedTempFile::new().unwrap();
        let db_path = temp_file.path();

        let conn = sirius_audio_engine::db::open_and_migrate(db_path).unwrap();

        // Insert a fake higher version to test schema_too_new check
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (999, 1234567890)",
            [],
        )
        .unwrap();

        // Try to open again - should fail with schema_too_new
        let result = sirius_audio_engine::db::open_and_migrate(db_path);
        assert!(result.is_err());
    }

    #[test]
    fn test_upgrade_from_v1_adds_track_likes() {
        let temp_file = NamedTempFile::new().unwrap();
        let db_path = temp_file.path();

        {
            let conn = rusqlite::Connection::open(db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (
                    version    INTEGER PRIMARY KEY,
                    applied_at INTEGER NOT NULL
                );",
            )
            .unwrap();
            conn.execute_batch(include_str!("../migrations/001_initial.sql"))
                .unwrap();
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (1, 1234567890)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO tracks (id,path,title,missing,added_at,updated_at)
                 VALUES (1,'/m/one.flac','One',0,1,1)",
                [],
            )
            .unwrap();
        }

        let conn = sirius_audio_engine::db::open_and_migrate(db_path).unwrap();
        assert_eq!(
            sirius_audio_engine::db::schema_version(&conn).unwrap(),
            2
        );
        let track_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(track_count, 1);
        assert_eq!(
            sirius_audio_engine::library::set_liked(&conn, &[1], true).unwrap(),
            vec![1]
        );
    }

    #[test]
    fn test_null_sink() {
        let mut sink = sirius_audio_engine::audio::NullSink::new();

        // Test write
        let samples = vec![0.0, 0.5, -0.5];
        assert!(sink.write(&samples).is_ok());

        // Test volume
        assert_eq!(sink.volume(), 0.8);
        assert!(sink.set_volume(0.5).is_ok());
        assert_eq!(sink.volume(), 0.5);

        // Test invalid volume
        assert!(sink.set_volume(1.5).is_err());
        assert!(sink.set_volume(-0.1).is_err());
    }
}
