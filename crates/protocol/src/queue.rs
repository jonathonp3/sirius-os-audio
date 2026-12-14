use serde::{Deserialize, Serialize};

/// queue.get result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueGetResult {
    pub items: Vec<QueueItem>,
    pub position: i64,
    pub shuffle: bool,
    pub repeat: String,
}

/// queue.add request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueAddParams {
    pub track_ids: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
}

/// queue.add result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueAddResult {
    pub items: Vec<QueueItem>,
}

/// queue.remove request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueRemoveParams {
    pub entry_ids: Vec<i64>,
}

/// queue.remove result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueRemoveResult {
    pub items: Vec<QueueItem>,
}

/// queue.reorder request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueReorderParams {
    pub entry_ids: Vec<i64>,
}

/// queue.reorder result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueReorderResult {
    pub items: Vec<QueueItem>,
}

/// QueueItem type
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueItem {
    pub entry_id: i64,
    pub position: i64,
    pub track_id: i64,
}
