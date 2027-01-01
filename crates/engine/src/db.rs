use rusqlite::{Connection, Result};
use std::path::Path;

/// Current schema version
pub const SCHEMA_VERSION: i64 = 2;

/// Open and migrate a database
pub fn open_and_migrate(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;

    // Set pragmas per docs/SCHEMA.md
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;\nPRAGMA foreign_keys = ON;\nPRAGMA busy_timeout = 5000;",
    )?;

    migrate(&conn)?;

    Ok(conn)
}

/// Run migrations
fn migrate(conn: &Connection) -> Result<()> {
    // Create schema_migrations table if it doesn't exist
    conn.execute(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version    INTEGER PRIMARY KEY,
            applied_at INTEGER NOT NULL
        )",
        [],
    )?;

    // Get current version
    let current_version: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;

    // Check if database is newer than supported
    if current_version > SCHEMA_VERSION {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
            Some("schema_too_new".to_string()),
        ));
    }

    // Apply migrations in one transaction, per docs/SCHEMA.md.
    if current_version < 1 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("../migrations/001_initial.sql"))?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            rusqlite::params![1, unix_timestamp()],
        )?;
        tx.commit()?;
    }

    if current_version < 2 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(include_str!("../migrations/002_track_likes.sql"))?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            rusqlite::params![2, unix_timestamp()],
        )?;
        tx.commit()?;
    }

    Ok(())
}

/// Get current schema version
pub fn schema_version(conn: &Connection) -> Result<i64> {
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )
}

fn unix_timestamp() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}
