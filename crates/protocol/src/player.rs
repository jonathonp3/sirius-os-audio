use serde::{Deserialize, Serialize};

/// player.state result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerStateResult {
    pub state: String,
    pub current_track_id: Option<i64>,
    pub position_ms: i64,
    pub volume: f64,
    pub shuffle: bool,
    pub repeat: String,
}

/// player.volume request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerVolumeParams {
    pub volume: f64,
}

/// player.volume result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerVolumeResult {
    pub volume: f64,
}
