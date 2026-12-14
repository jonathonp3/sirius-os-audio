use serde::{Deserialize, Serialize};

use crate::OkResult;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisualizerSubscribeParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bands: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualizerSubscribeResult {
    pub subscription_id: i64,
    pub bands: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualizerUnsubscribeParams {
    pub subscription_id: i64,
}

pub type VisualizerUnsubscribeResult = OkResult;
