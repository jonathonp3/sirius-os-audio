pub mod error_codes;
pub mod events;
pub mod library;
pub mod methods;
pub mod player;
pub mod playlist;
pub mod queue;
pub mod system;
pub mod visualizer;

use serde::{Deserialize, Serialize};

/// JSON-RPC 2.0 request
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub jsonrpc: String,
    pub id: i64,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Value>,
}

/// JSON-RPC 2.0 response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub jsonrpc: String,
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Error>,
}

/// JSON-RPC 2.0 error
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Error {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

/// Result used by methods that only report success.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OkResult {
    pub ok: bool,
}

/// Params for methods that take no arguments.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmptyParams {}

/// JSON-RPC 2.0 event (notification)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub jsonrpc: String,
    pub method: String,
    pub params: serde_json::Value,
}

#[cfg(test)]
mod protocol_tests;
