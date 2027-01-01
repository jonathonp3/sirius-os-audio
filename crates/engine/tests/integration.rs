#[cfg(test)]
mod tests {
    use sirius_audio_engine::audio::AudioSink;
    use tempfile::NamedTempFile;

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
