use serde::{Deserialize, Serialize};

use crate::methods::Track;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerStateResult {
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub volume: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerStateParams {}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerCrossfadeParams {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerCrossfadeResult {
    pub crossfade_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerPlayParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerStateOnly {
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerPlayResult {
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
}

pub type PlayerPauseResult = PlayerStateOnly;
pub type PlayerToggleResult = PlayerStateOnly;
pub type PlayerStopResult = PlayerStateOnly;
pub type PlayerNextResult = PlayerPlayResult;
pub type PlayerPreviousResult = PlayerPlayResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSeekParams {
    pub position_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSeekResult {
    pub position_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerVolumeParams {
    pub volume: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerVolumeResult {
    pub volume: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    #[serde(rename = "default")]
    pub is_default: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerDevicesParams {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerDevicesResult {
    pub devices: Vec<AudioDevice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSetDeviceParams {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSetDeviceResult {
    pub device: AudioDevice,
}
