//! Playback transport built on symphonia/cpal through rodio.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::{Duration, Instant};

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::source::Source;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};

use crate::error::{EngineError, Result};
use sirius_audio_protocol::methods::Track;
use sirius_audio_protocol::player::{AudioDevice, PlayerStateResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Stopped,
    Playing,
    Paused,
}

pub struct PlaybackEngine {
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    sink: Option<Sink>,
    status: PlaybackStatus,
    track: Option<Track>,
    path: Option<String>,
    duration_ms: i64,
    position_ms: i64,
    base_ms: i64,
    volume: f64,
    paused_at: Option<Instant>,
    started: Option<Instant>,
    device: Option<String>,
    null_mode: bool,
}

impl Default for PlaybackEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackEngine {
    pub fn new() -> Self {
        let (stream, handle) = match OutputStream::try_default() {
            Ok((stream, handle)) => (Some(stream), Some(handle)),
            Err(_) => (None, None),
        };
        let device = stream.as_ref().map(|_| "default".to_string());
        Self {
            _stream: stream,
            handle,
            sink: None,
            status: PlaybackStatus::Stopped,
            track: None,
            path: None,
            duration_ms: 0,
            position_ms: 0,
            base_ms: 0,
            volume: 0.8,
            paused_at: None,
            started: None,
            device,
            null_mode: false,
        }
    }

    /// Test transport with no output device.
    pub fn null() -> Self {
        Self {
            _stream: None,
            handle: None,
            sink: None,
            status: PlaybackStatus::Stopped,
            track: None,
            path: None,
            duration_ms: 0,
            position_ms: 0,
            base_ms: 0,
            volume: 0.8,
            paused_at: None,
            started: None,
            device: None,
            null_mode: true,
        }
    }

    pub fn play(&mut self, track: Track, path: &Path) -> Result<()> {
        self.play_at(track, path, 0)
    }

    fn play_at(&mut self, track: Track, path: &Path, offset_ms: i64) -> Result<()> {
        if !path.is_file() {
            return Err(EngineError::InvalidPath(path.display().to_string()));
        }
        self.stop();
        self.duration_ms = track.duration_ms;
        self.position_ms = offset_ms.clamp(0, track.duration_ms.max(0));
        self.base_ms = self.position_ms;
        self.path = Some(path.display().to_string());
        self.track = Some(track);
        if !self.null_mode {
            let handle = self.handle.as_ref().ok_or_else(|| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(
                    "no output device".into(),
                ))
            })?;
            let sink = Sink::try_new(handle).map_err(|error| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
            })?;
            let file = File::open(path)?;
            let decoder = Decoder::new(BufReader::new(file)).map_err(|error| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
            })?;
            let source: Box<dyn Source<Item = i16> + Send> = if self.position_ms > 0 {
                Box::new(decoder.skip_duration(Duration::from_millis(self.position_ms as u64)))
            } else {
                Box::new(decoder)
            };
            sink.append(source);
            sink.set_volume(self.volume as f32);
            sink.play();
            self.sink = Some(sink);
        }
        self.status = PlaybackStatus::Playing;
        self.started = Some(Instant::now() - Duration::from_millis(self.position_ms as u64));
        self.paused_at = None;
        Ok(())
    }

    pub fn pause(&mut self) {
        if self.status == PlaybackStatus::Playing {
            if let Some(sink) = &self.sink {
                sink.pause();
            }
            self.status = PlaybackStatus::Paused;
            self.paused_at = Some(Instant::now());
        }
    }

    pub fn resume(&mut self) {
        if self.status == PlaybackStatus::Paused {
            if let Some(sink) = &self.sink {
                sink.play();
            }
            self.status = PlaybackStatus::Playing;
            if let (Some(started), Some(paused)) = (self.started, self.paused_at) {
                let elapsed = paused.duration_since(started);
                self.started = Some(Instant::now() - elapsed);
            }
            self.paused_at = None;
        }
    }

    pub fn toggle(&mut self) {
        match self.status {
            PlaybackStatus::Playing => self.pause(),
            PlaybackStatus::Paused => self.resume(),
            PlaybackStatus::Stopped => {}
        }
    }

    pub fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.status = PlaybackStatus::Stopped;
        self.position_ms = 0;
        self.base_ms = 0;
        self.started = None;
        self.paused_at = None;
    }

    pub fn seek(&mut self, position_ms: i64) -> Result<i64> {
        let position_ms = position_ms.clamp(0, self.duration_ms.max(0));
        if let Some(sink) = &self.sink {
            if sink
                .try_seek(Duration::from_millis(position_ms as u64))
                .is_err()
            {
                if let (Some(track), Some(path)) = (self.track.clone(), self.path.clone()) {
                    let was_paused = self.status == PlaybackStatus::Paused;
                    self.play_at(track, Path::new(&path), position_ms)?;
                    if was_paused {
                        self.pause();
                    }
                    return Ok(position_ms);
                }
            }
        }
        self.position_ms = position_ms;
        self.base_ms = 0;
        if self.status == PlaybackStatus::Playing {
            self.started = Some(Instant::now() - Duration::from_millis(position_ms as u64));
        }
        Ok(position_ms)
    }

    pub fn set_device(&mut self, name: &str) -> Result<String> {
        let host = rodio::cpal::default_host();
        let device = host
            .output_devices()
            .map_err(|error| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
            })?
            .find(|device| device.name().ok().as_deref() == Some(name))
            .ok_or_else(|| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(format!(
                    "unknown output device `{name}`"
                )))
            })?;
        let (stream, handle) = OutputStream::try_from_device(&device).map_err(|error| {
            EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
        })?;
        let was_paused = self.status == PlaybackStatus::Paused;
        let position = self.position_ms();
        let track = self.track.clone();
        let path = self.path.clone();
        self.stop();
        self._stream = Some(stream);
        self.handle = Some(handle);
        self.device = Some(name.to_string());
        if let (Some(track), Some(path)) = (track, path) {
            self.play_at(track, Path::new(&path), position)?;
            if was_paused {
                self.pause();
            }
        }
        Ok(name.to_string())
    }

    pub fn set_volume(&mut self, volume: f64) -> f64 {
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(sink) = &self.sink {
            sink.set_volume(self.volume as f32);
        }
        self.volume
    }

    pub fn position_ms(&self) -> i64 {
        if self.sink.as_ref().is_some_and(Sink::empty) && self.status == PlaybackStatus::Playing {
            return self.duration_ms.max(self.position_ms);
        }
        if self.status == PlaybackStatus::Playing {
            if let Some(sink) = &self.sink {
                return (self.base_ms + sink.get_pos().as_millis() as i64)
                    .min(self.duration_ms.max(0));
            }
            if let Some(started) = self.started {
                return (started.elapsed().as_millis() as i64).min(self.duration_ms.max(0));
            }
        }
        self.position_ms
    }

    pub fn state(&self) -> PlayerStateResult {
        let status = if self.status == PlaybackStatus::Playing
            && self.sink.as_ref().is_some_and(Sink::empty)
        {
            PlaybackStatus::Stopped
        } else {
            self.status
        };
        let state = match status {
            PlaybackStatus::Stopped => "stopped",
            PlaybackStatus::Playing => "playing",
            PlaybackStatus::Paused => "paused",
        };
        PlayerStateResult {
            state: state.into(),
            track: self.track.clone(),
            position_ms: self.position_ms(),
            duration_ms: self.duration_ms,
            volume: self.volume,
            device: self.device.clone(),
        }
    }

    pub fn track(&self) -> Option<&Track> {
        self.track.as_ref()
    }

    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn devices() -> Vec<AudioDevice> {
        let host = rodio::cpal::default_host();
        let default_name = host
            .default_output_device()
            .and_then(|device| device.name().ok());
        host.output_devices()
            .map(|devices| {
                devices
                    .filter_map(|device| {
                        let name = device.name().ok()?;
                        Some(AudioDevice {
                            id: name.clone(),
                            name: name.clone(),
                            is_default: default_name.as_deref() == Some(name.as_str()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::BufReader;

    fn track(path: &Path) -> Track {
        Track {
            id: 1,
            path: path.to_string_lossy().to_string(),
            title: Some("Tone".into()),
            artist: Some("Test".into()),
            album: None,
            album_artist: None,
            track_no: None,
            disc_no: None,
            duration_ms: 150,
            format: "flac".into(),
            sample_rate: 44100,
            channels: 1,
            bitrate: 142,
            missing: false,
            art_id: None,
        }
    }

    #[test]
    fn null_transport_tracks_position_pause_and_seek() {
        let path = Path::new("tests/fixtures/tone.flac");
        let mut engine = PlaybackEngine::null();
        engine.play(track(path), path).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(engine.state().state, "playing");
        assert!(engine.position_ms() > 0);
        engine.pause();
        assert_eq!(engine.state().state, "paused");
        let paused = engine.position_ms();
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(engine.position_ms(), paused);
        engine.resume();
        assert_eq!(engine.state().state, "playing");
        assert_eq!(engine.seek(100).unwrap(), 100);
        assert_eq!(engine.set_volume(2.0), 1.0);
        engine.stop();
        assert_eq!(engine.state().state, "stopped");
    }

    #[test]
    fn decodes_the_flac_fixture() {
        let file = File::open("tests/fixtures/tone.flac").unwrap();
        let decoder = Decoder::new(BufReader::new(file)).unwrap();
        assert!(decoder.count() > 0);
    }
}
