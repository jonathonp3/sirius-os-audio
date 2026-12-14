use serde::{Deserialize, Serialize};

use crate::methods::ScanStatusResult;
use crate::OkResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloParams {
    pub client: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloResult {
    pub engine: String,
    pub version: String,
    pub protocol: i64,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemStatusParams {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemStatusResult {
    pub version: String,
    pub uptime_s: i64,
    pub clients: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan: Option<ScanStatusResult>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemShutdownParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

pub type SystemShutdownResult = OkResult;
