use serde::{Deserialize, Serialize};

use crate::methods::Track;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerStateEvent {
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
    pub position_ms: i64,
    pub volume: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerPositionEvent {
    pub position_ms: i64,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryChangedEvent {
    pub track_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackChangedEvent {
    pub track_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueChangedEvent {
    pub revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanEvent {
    pub scan_id: i64,
    pub state: String,
    pub files_seen: i64,
    pub tracks_added: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistChangedEvent {
    pub id: i64,
    pub revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualizerBandsEvent {
    pub subscription_id: i64,
    pub bands: Vec<f32>,
}
