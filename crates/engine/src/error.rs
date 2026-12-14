use thiserror::Error;

/// Engine errors shared by library and CLI
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Schema too new: database version {0} > supported {1}")]
    SchemaTooNew(i64, i64),

    #[error("Track not found: {0}")]
    TrackNotFound(i64),

    #[error("Playlist not found: {0}")]
    PlaylistNotFound(i64),

    #[error("Queue entry not found: {0}")]
    QueueEntryNotFound(i64),

    #[error("Invalid repeat mode: {0}")]
    InvalidRepeatMode(String),

    #[error("Playlist already exists: {0}")]
    PlaylistExists(String),

    #[error("Export already exists: {0}")]
    ExportExists(String),

    #[error("Missing files: {0:?}")]
    MissingFiles(Vec<String>),

    #[error("Too many tracks for one tag edit: {0}")]
    TooManyTracks(usize),

    #[error("Tag edit failed: {0}")]
    TagEdit(String),

    #[error("Invalid path: {0}")]
    InvalidPath(String),

    #[error("Metadata error: {0}")]
    Metadata(String),

    #[error("Audio error: {0}")]
    Audio(#[from] crate::audio::AudioError),
}

pub type Result<T> = std::result::Result<T, EngineError>;
