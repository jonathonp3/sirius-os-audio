/// Audio output trait per docs/SPEC.md
pub trait AudioSink {
    /// Write audio samples to the output device
    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError>;

    /// Set volume (0.0 to 1.0)
    fn set_volume(&mut self, volume: f32) -> Result<(), AudioError>;

    /// Get current volume
    fn volume(&self) -> f32;
}

/// Audio errors
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("Audio device error: {0}")]
    DeviceError(String),

    #[error("Audio write failed: {0}")]
    WriteError(String),
}

/// Null sink for testing (no real audio output)
pub struct NullSink {
    volume: f32,
}

impl NullSink {
    pub fn new() -> Self {
        Self { volume: 0.8 }
    }
}

impl Default for NullSink {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSink for NullSink {
    fn write(&mut self, _samples: &[f32]) -> Result<(), AudioError> {
        // Null sink discards all samples
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) -> Result<(), AudioError> {
        if volume < 0.0 || volume > 1.0 {
            return Err(AudioError::DeviceError(
                "Volume must be 0.0 to 1.0".to_string(),
            ));
        }
        self.volume = volume;
        Ok(())
    }

    fn volume(&self) -> f32 {
        self.volume
    }
}
