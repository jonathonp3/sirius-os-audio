#[cfg(test)]
mod tests {
    use std::path::Path;
    use sirius_audio_engine::audio::AudioSink;
    use tempfile::NamedTempFile;

    #[test]
    fn test_open_and_migrate() {
        let temp_file = NamedTempFile::new().unwrap();
        let db_path = temp_file.path();

        let conn = sirius_audio_engine::db::open_and_migrate(db_path).unwrap();
        
        // Check schema version
        let version = sirius_audio_engine::db::schema_version(&conn).unwrap();
        assert_eq!(version, 1);

        // Check that tables exist
        let table_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        
        // Should have at least: schema_migrations, library_roots, tracks, playlists, playlist_entries, queue_items, queue_state, settings, tag_edits
        assert!(table_count >= 9);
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