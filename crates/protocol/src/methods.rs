use serde::{Deserialize, Serialize};

pub use crate::library::{TrackParams, TrackResult};
pub use crate::system::{HelloParams, HelloResult};

/// library.scan request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full: Option<bool>,
}

/// library.scan result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanResult {
    pub scan_id: i64,
}

/// library.scan_status request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanStatusParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan_id: Option<i64>,
}

/// library.scan_status result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanStatusResult {
    pub state: String,
    pub files_seen: i64,
    pub tracks_added: i64,
    pub errors: i64,
}

/// library.search request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchParams {
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<i64>,
}

/// library.search result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub tracks: Vec<Track>,
    pub total: i64,
}

/// Track type
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: i64,
    pub path: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub year: Option<i64>,
    pub genre: Option<String>,
    pub duration_ms: i64,
    pub format: String,
    pub sample_rate: i64,
    pub channels: i64,
    pub bitrate: i64,
    pub missing: bool,
    pub art_id: Option<String>,
}
