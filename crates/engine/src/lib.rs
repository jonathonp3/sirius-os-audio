pub mod audio;
pub mod daemon;
pub mod db;
pub mod error;
pub mod library;
pub mod mcp;
pub mod paths;
pub mod playback;
pub mod playlist;
pub mod queue;
pub mod tags;
pub mod visualizer;

pub use error::{EngineError, Result};
