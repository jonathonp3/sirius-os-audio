use serde::{Deserialize, Serialize};

use crate::methods::Track;
use crate::OkResult;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QueueGetParams {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueGetResult {
    pub items: Vec<QueueItem>,
    pub position: i64,
    pub shuffle: bool,
    pub repeat: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueAddParams {
    pub track_ids: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueAddResult {
    pub items: Vec<QueueItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueRemoveParams {
    pub entry_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueRemoveResult {
    pub items: Vec<QueueItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueReorderParams {
    pub entry_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueReorderResult {
    pub items: Vec<QueueItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QueueClearParams {}

pub type QueueClearResult = OkResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueSetShuffleParams {
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueSetShuffleResult {
    pub shuffle: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueSetRepeatParams {
    pub mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueSetRepeatResult {
    pub repeat: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueItem {
    pub entry_id: i64,
    pub position: i64,
    pub track_id: i64,
    pub track: Track,
}
