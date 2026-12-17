//! Playback transport built on symphonia/cpal through rodio.

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use opus_pure::{OggOpusReader, OpusDecoder as PureOpusDecoder, Trim, MAX_PACKET_SAMPLES};
use rodio::buffer::SamplesBuffer;
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::source::Source;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};
use symphonia::core::audio::SampleBuffer as SymphoniaSampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::error::{EngineError, Result};
use sirius_audio_protocol::methods::Track;
use sirius_audio_protocol::player::{AudioDevice, PlayerStateResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone)]
pub struct SharedPlayback {
    pub state: PlayerStateResult,
    pub updated: Instant,
}

fn stopped_state() -> SharedPlayback {
    SharedPlayback {
        state: PlayerStateResult {
            state: "stopped".into(),
            track: None,
            position_ms: 0,
            duration_ms: 0,
            volume: 0.8,
            device: None,
        },
        updated: Instant::now(),
    }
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
    shared: Arc<Mutex<SharedPlayback>>,
    tap: crate::visualizer::PcmTap,
    sequence: Arc<Mutex<(Option<Track>, i64)>>,
    sequence_offset: Arc<Mutex<i64>>,
    crossfade_ms: i64,
}

impl Default for PlaybackEngine {
    fn default() -> Self {
        Self::new()
    }
}

fn is_mp4_audio(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "m4a" | "m4v" | "mp4" | "aac" | "alac"
    )
}

fn try_decode_ogg_opus(path: &Path, offset_ms: i64) -> Result<Option<SamplesBuffer<i16>>> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if extension != "opus" && extension != "ogg" {
        return Ok(None);
    }
    let mut reader = match OggOpusReader::new(BufReader::new(File::open(path)?)) {
        Ok(reader) => reader,
        Err(error) => {
            if extension == "ogg" {
                return Ok(None);
            }
            return Err(EngineError::Audio(crate::audio::AudioError::DeviceError(
                error.to_string(),
            )));
        }
    };
    let head = reader.head().clone();
    let channels = head.channel_count as usize;
    let mut decoder = head.decoder(48_000).map_err(|error| {
        EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
    })?;
    let mut trim = Trim::new(&head, 48_000, channels).map_err(|error| {
        EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
    })?;
    let mut block = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
    let mut samples: Vec<i16> = Vec::new();
    for packet in reader.packets() {
        let packet = packet.map_err(|error| {
            EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
        })?;
        let frames = decoder
            .decode(&packet.data, MAX_PACKET_SAMPLES, &mut block)
            .map_err(|error| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
            })?;
        for sample in trim.keep(&packet, &block[..frames * channels]) {
            samples.push((sample.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
    let skip = (offset_ms.max(0) as usize * 48_000 * channels).min(samples.len());
    samples.drain(..skip);
    Ok(Some(SamplesBuffer::new(channels as u16, 48_000, samples)))
}

fn try_decode_webm_opus(path: &Path, offset_ms: i64) -> Result<Option<SamplesBuffer<i16>>> {
    if !path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("webm"))
    {
        return Ok(None);
    }
    let file = Box::new(File::open(path)?);
    let stream = MediaSourceStream::new(file, Default::default());
    let mut hint = Hint::new();
    hint.with_extension("webm");
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|error| {
            EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
        })?;
    let mut format = probed.format;
    let track = format.default_track().ok_or_else(|| {
        EngineError::Audio(crate::audio::AudioError::DeviceError(
            "no audio track".into(),
        ))
    })?;
    if track.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_OPUS {
        return Ok(None);
    }
    let track_id = track.id;
    let channels = track
        .codec_params
        .channels
        .map(|channels| channels.count())
        .unwrap_or(2)
        .max(1);
    let pre_skip = track.codec_params.delay.unwrap_or(312) as usize;
    let mut decoder = PureOpusDecoder::new(48_000, channels).map_err(|error| {
        EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
    })?;
    let mut output = vec![0i16; MAX_PACKET_SAMPLES * channels];
    let mut samples: Vec<i16> = Vec::new();
    let mut skipped = 0usize;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(symphonia::core::errors::Error::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break
            }
            Err(error) => {
                return Err(EngineError::Audio(crate::audio::AudioError::DeviceError(
                    error.to_string(),
                )))
            }
        };
        if packet.track_id() != track_id || packet.data.is_empty() {
            continue;
        }
        let frames = decoder
            .decode_s16(&packet.data, MAX_PACKET_SAMPLES, &mut output)
            .map_err(|error| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
            })?;
        let mut start = 0;
        if skipped < pre_skip {
            let skip_frames = (pre_skip - skipped).min(frames);
            start = skip_frames * channels;
            skipped += skip_frames;
        }
        samples.extend_from_slice(&output[start..frames * channels]);
    }
    let skip = (offset_ms.max(0) as usize * 48_000 * channels).min(samples.len());
    samples.drain(..skip);
    Ok(Some(SamplesBuffer::new(channels as u16, 48_000, samples)))
}

fn decode_mp4_audio(path: &Path, offset_ms: i64) -> Result<SamplesBuffer<i16>> {
    let file = Box::new(File::open(path)?);
    let stream = MediaSourceStream::new(file, Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        let extension = if extension.eq_ignore_ascii_case("alac") {
            "m4a"
        } else {
            extension
        };
        hint.with_extension(extension);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|error| {
            EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
        })?;
    let mut format = probed.format;
    let track = format.default_track().ok_or_else(|| {
        EngineError::Audio(crate::audio::AudioError::DeviceError(
            "no audio track".into(),
        ))
    })?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| {
            EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
        })?;
    let mut samples: Vec<i16> = Vec::new();
    let mut channels = track
        .codec_params
        .channels
        .map(|channels| channels.count())
        .unwrap_or(2) as u16;
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(44_100);
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(symphonia::core::errors::Error::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break
            }
            Err(error) => {
                return Err(EngineError::Audio(crate::audio::AudioError::DeviceError(
                    error.to_string(),
                )))
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(error) => {
                return Err(EngineError::Audio(crate::audio::AudioError::DeviceError(
                    error.to_string(),
                )))
            }
        };
        channels = decoded.spec().channels.count() as u16;
        sample_rate = decoded.spec().rate;
        let mut buffer =
            SymphoniaSampleBuffer::<i16>::new(decoded.capacity() as u64, *decoded.spec());
        buffer.copy_interleaved_ref(decoded);
        samples.extend_from_slice(buffer.samples());
    }
    let skip = (offset_ms.max(0) as u64 * sample_rate as u64 * channels as u64 / 1000) as usize;
    let samples: Vec<i16> = samples.into_iter().skip(skip).collect();
    Ok(SamplesBuffer::new(channels, sample_rate, samples))
}

fn resample_source(
    source: Box<dyn Source<Item = i16> + Send>,
    target_rate: u32,
    target_channels: u16,
) -> SamplesBuffer<i16> {
    let source_rate = source.sample_rate().max(1);
    let source_channels = source.channels().max(1) as usize;
    let target_channels = target_channels.max(1) as usize;
    let samples: Vec<i16> = source.collect();
    let frames = samples.len() / source_channels;
    if frames == 0 {
        return SamplesBuffer::new(target_channels as u16, target_rate, Vec::new());
    }
    let ratio = source_rate as f64 / target_rate as f64;
    let output_frames = (frames as f64 / ratio).round().max(1.0) as usize;
    let mut output = Vec::with_capacity(output_frames * target_channels);
    let frame = |index: usize| -> &[i16] {
        let start = index.min(frames - 1) * source_channels;
        &samples[start..start + source_channels]
    };
    for output_index in 0..output_frames {
        let position = output_index as f64 * ratio;
        let index = position.floor() as usize;
        let fraction = position - index as f64;
        let current = frame(index);
        let next = frame(index + 1);
        for channel in 0..target_channels {
            let sample = |frame: &[i16]| -> f64 {
                if source_channels == 1 {
                    frame[0] as f64
                } else if target_channels == 1 {
                    frame.iter().map(|sample| *sample as f64).sum::<f64>() / source_channels as f64
                } else {
                    frame[channel.min(source_channels - 1)] as f64
                }
            };
            let value = sample(current) * (1.0 - fraction) + sample(next) * fraction;
            output.push(value.clamp(i16::MIN as f64, i16::MAX as f64) as i16);
        }
    }
    SamplesBuffer::new(target_channels as u16, target_rate, output)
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
            shared: Arc::new(Mutex::new(stopped_state())),
            tap: crate::visualizer::new_tap(),
            sequence: Arc::new(Mutex::new((None, 0))),
            sequence_offset: Arc::new(Mutex::new(0)),
            crossfade_ms: 0,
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
            shared: Arc::new(Mutex::new(stopped_state())),
            tap: crate::visualizer::new_tap(),
            sequence: Arc::new(Mutex::new((None, 0))),
            sequence_offset: Arc::new(Mutex::new(0)),
            crossfade_ms: 0,
        }
    }

    pub fn restore_position(&mut self, position_ms: i64) {
        self.position_ms = position_ms.max(0);
        self.base_ms = 0;
        self.sync_shared();
    }

    pub fn play(&mut self, track: Track, path: &Path) -> Result<()> {
        self.play_queue(vec![(track, path.to_path_buf())], 0)
    }

    pub fn play_from(&mut self, track: Track, path: &Path, offset_ms: i64) -> Result<()> {
        self.play_queue(vec![(track, path.to_path_buf())], offset_ms)
    }

    pub fn set_crossfade(&mut self, crossfade_ms: i64) {
        self.crossfade_ms = crossfade_ms.clamp(0, 12_000);
    }

    pub fn crossfade_ms(&self) -> i64 {
        self.crossfade_ms
    }

    /// Preload a sequence and let the source hand off gaplessly or crossfade.
    pub fn play_queue(
        &mut self,
        tracks: Vec<(Track, std::path::PathBuf)>,
        offset_ms: i64,
    ) -> Result<()> {
        if tracks.is_empty() {
            return Err(EngineError::InvalidPath("empty playback queue".into()));
        }
        for (_, path) in &tracks {
            if !path.is_file() {
                return Err(EngineError::InvalidPath(path.display().to_string()));
            }
        }
        self.stop();
        let mut starts = VecDeque::new();
        for (index, (track, path)) in tracks.iter().enumerate() {
            let source: Box<dyn Source<Item = i16> + Send> = if let Some(webm) =
                try_decode_webm_opus(path, if index == 0 { offset_ms } else { 0 })?
            {
                Box::new(webm)
            } else if let Some(ogg) =
                try_decode_ogg_opus(path, if index == 0 { offset_ms } else { 0 })?
            {
                Box::new(ogg)
            } else if is_mp4_audio(path) {
                Box::new(decode_mp4_audio(
                    path,
                    if index == 0 { offset_ms } else { 0 },
                )?)
            } else {
                let file = File::open(path)?;
                let decoder = Decoder::new(BufReader::new(file)).map_err(|error| {
                    EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
                })?;
                if index == 0 && offset_ms > 0 {
                    Box::new(decoder.skip_duration(Duration::from_millis(offset_ms as u64)))
                } else {
                    Box::new(decoder)
                }
            };
            starts.push_back(SequenceStart {
                track: track.clone(),
                source,
                duration_ms: track.duration_ms,
            });
        }
        if let Some(first_source) = starts.front() {
            let target_rate = first_source.source.sample_rate().max(1);
            let target_channels = first_source.source.channels().max(1);
            let mut normalized = VecDeque::with_capacity(starts.len());
            for (index, mut start) in starts.into_iter().enumerate() {
                if index > 0
                    && (start.source.sample_rate() != target_rate
                        || start.source.channels() != target_channels)
                {
                    start.source =
                        Box::new(resample_source(start.source, target_rate, target_channels));
                }
                normalized.push_back(start);
            }
            starts = normalized;
        }
        let first = tracks[0].0.clone();
        self.duration_ms = first.duration_ms;
        self.position_ms = offset_ms.clamp(0, first.duration_ms.max(0));
        self.track = Some(first.clone());
        self.path = Some(tracks[0].1.display().to_string());
        *self.sequence.lock().unwrap() = (Some(first), self.duration_ms);
        *self.sequence_offset.lock().unwrap() = 0;
        if !self.null_mode {
            let handle = self.handle.as_ref().ok_or_else(|| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(
                    "no output device".into(),
                ))
            })?;
            let sink = Sink::try_new(handle).map_err(|error| {
                EngineError::Audio(crate::audio::AudioError::DeviceError(error.to_string()))
            })?;
            let sequence = SequenceSource::new(
                starts,
                self.crossfade_ms,
                self.shared.clone(),
                self.sequence.clone(),
                self.sequence_offset.clone(),
            );
            sink.append(TapSource {
                inner: sequence,
                tap: self.tap.clone(),
            });
            sink.set_volume(self.volume as f32);
            sink.play();
            self.sink = Some(sink);
        }
        self.status = PlaybackStatus::Playing;
        self.started = Some(Instant::now() - Duration::from_millis(self.position_ms as u64));
        self.base_ms = self.position_ms;
        self.paused_at = None;
        self.sync_shared();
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
        self.sync_shared();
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
        self.sync_shared();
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
        self.sync_shared();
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
                    self.play_from(track, Path::new(&path), position_ms)?;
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
            self.play_from(track, Path::new(&path), position)?;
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
        self.sync_shared();
        self.volume
    }

    pub fn position_ms(&self) -> i64 {
        let sequence_duration = self
            .sequence
            .lock()
            .map(|value| value.1)
            .unwrap_or(self.duration_ms)
            .max(self.duration_ms);
        if self.status == PlaybackStatus::Playing {
            if let Some(sink) = &self.sink {
                let offset = *self
                    .sequence_offset
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                return (self.base_ms + sink.get_pos().as_millis() as i64 - offset)
                    .max(0)
                    .min(sequence_duration.max(0));
            }
            if let Some(started) = self.started {
                return (started.elapsed().as_millis() as i64).min(self.duration_ms.max(0));
            }
        }
        self.position_ms
    }

    pub fn shared(&self) -> Arc<Mutex<SharedPlayback>> {
        self.shared.clone()
    }

    fn sync_shared(&self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.state = self.current_state();
            shared.updated = Instant::now();
        }
    }

    fn current_state(&self) -> PlayerStateResult {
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
        let (sequence_track, sequence_duration) = self
            .sequence
            .lock()
            .map(|value| value.clone())
            .unwrap_or((None, self.duration_ms));
        PlayerStateResult {
            state: state.into(),
            track: sequence_track.or_else(|| self.track.clone()),
            position_ms: self.position_ms(),
            duration_ms: sequence_duration.max(self.duration_ms),
            volume: self.volume,
            device: self.device.clone(),
        }
    }

    pub fn state(&self) -> PlayerStateResult {
        self.sync_shared();
        self.current_state()
    }

    pub fn track(&self) -> Option<&Track> {
        self.track.as_ref()
    }

    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn tap(&self) -> crate::visualizer::PcmTap {
        self.tap.clone()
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

struct SequenceStart {
    track: Track,
    source: Box<dyn Source<Item = i16> + Send>,
    duration_ms: i64,
}

struct SequenceState {
    start: SequenceStart,
    sample_rate: u32,
    channels: u16,
    samples_played: u64,
    samples_total: u64,
}

struct SequenceSource {
    starts: VecDeque<SequenceStart>,
    current: Option<SequenceState>,
    next: Option<SequenceState>,
    crossfade_ms: i64,
    crossfade_samples: u64,
    fade_samples: u64,
    shared: Arc<Mutex<SharedPlayback>>,
    sequence: Arc<Mutex<(Option<Track>, i64)>>,
    offset: Arc<Mutex<i64>>,
    next_offset: i64,
}

impl SequenceSource {
    fn new(
        starts: VecDeque<SequenceStart>,
        crossfade_ms: i64,
        shared: Arc<Mutex<SharedPlayback>>,
        sequence: Arc<Mutex<(Option<Track>, i64)>>,
        offset: Arc<Mutex<i64>>,
    ) -> Self {
        Self {
            starts,
            current: None,
            next: None,
            crossfade_ms,
            crossfade_samples: 0,
            fade_samples: 0,
            shared,
            sequence,
            offset,
            next_offset: 0,
        }
    }

    fn activate(&mut self) -> bool {
        let Some(start) = self.starts.pop_front() else {
            return false;
        };
        let sample_rate = start.source.sample_rate().max(1);
        let channels = start.source.channels().max(1);
        let samples_total = if start.duration_ms > 0 {
            (start.duration_ms as u64 * sample_rate as u64 * channels as u64) / 1000
        } else {
            0
        };
        let track = start.track.clone();
        let duration = start.duration_ms;
        self.crossfade_samples =
            (self.crossfade_ms.max(0) as u64 * sample_rate as u64 * channels as u64) / 1000;
        if let Ok(mut offset) = self.offset.lock() {
            *offset = self.next_offset;
        }
        self.next_offset += duration - self.crossfade_ms.max(0);
        self.current = Some(SequenceState {
            start,
            sample_rate,
            channels,
            samples_played: 0,
            samples_total,
        });
        if let Ok(mut sequence) = self.sequence.lock() {
            *sequence = (Some(track.clone()), duration);
        }
        if let Ok(mut shared) = self.shared.lock() {
            shared.state.track = Some(track);
            shared.state.duration_ms = duration;
            shared.state.position_ms = 0;
            shared.updated = Instant::now();
        }
        true
    }
}

impl Iterator for SequenceSource {
    type Item = i16;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.current.is_none() && !self.activate() {
                return None;
            }
            // Prepare the next source once the current one is within the fade window.
            if self.next.is_none() && !self.starts.is_empty() {
                let Some(current) = &self.current else {
                    continue;
                };
                let remaining = current.samples_total.saturating_sub(current.samples_played);
                if self.crossfade_samples > 0 && remaining <= self.crossfade_samples {
                    let Some(start) = self.starts.pop_front() else {
                        continue;
                    };
                    let sample_rate = start.source.sample_rate().max(1);
                    let channels = start.source.channels().max(1);
                    let samples_total =
                        (start.duration_ms.max(0) as u64 * sample_rate as u64 * channels as u64)
                            / 1000;
                    self.next = Some(SequenceState {
                        start,
                        sample_rate,
                        channels,
                        samples_played: 0,
                        samples_total,
                    });
                }
            }
            let Some(current) = self.current.as_mut() else {
                continue;
            };
            let sample = current.start.source.next();
            let Some(sample) = sample else {
                self.current = self.next.take().or_else(|| {
                    let start = self.starts.pop_front()?;
                    let sample_rate = start.source.sample_rate().max(1);
                    let channels = start.source.channels().max(1);
                    let samples_total =
                        start.duration_ms.max(0) as u64 * sample_rate as u64 * channels as u64
                            / 1000;
                    Some(SequenceState {
                        start,
                        sample_rate,
                        channels,
                        samples_played: 0,
                        samples_total,
                    })
                });
                self.fade_samples = 0;
                if self.current.is_some() {
                    let track = self.current.as_ref().map(|state| state.start.track.clone());
                    let duration = self
                        .current
                        .as_ref()
                        .map(|state| state.start.duration_ms)
                        .unwrap_or(0);
                    if let Ok(mut sequence) = self.sequence.lock() {
                        *sequence = (track.clone(), duration);
                    }
                    if let Ok(mut shared) = self.shared.lock() {
                        shared.state.track = track;
                        shared.state.duration_ms = duration;
                        shared.state.position_ms = 0;
                        shared.updated = Instant::now();
                    }
                }
                continue;
            };
            current.samples_played += current.channels as u64;
            let mut mixed = sample as f32;
            if let Some(next) = self.next.as_mut() {
                if self.crossfade_samples > 0 {
                    let progress =
                        (self.fade_samples as f32 / self.crossfade_samples as f32).clamp(0.0, 1.0);
                    if let Some(next_sample) = next.start.source.next() {
                        next.samples_played += next.channels as u64;
                        mixed = mixed * (1.0 - progress) + (next_sample as f32) * progress;
                        self.fade_samples += current.channels as u64;
                        if self.fade_samples >= self.crossfade_samples {
                            self.current = self.next.take();
                            self.fade_samples = 0;
                            if let Some(current) = &self.current {
                                let track = Some(current.start.track.clone());
                                let duration = current.start.duration_ms;
                                if let Ok(mut sequence) = self.sequence.lock() {
                                    *sequence = (track.clone(), duration);
                                }
                                if let Ok(mut shared) = self.shared.lock() {
                                    shared.state.track = track;
                                    shared.state.duration_ms = duration;
                                    shared.state.position_ms = 0;
                                    shared.updated = Instant::now();
                                }
                            }
                        }
                    }
                }
            }
            return Some(mixed.clamp(i16::MIN as f32, i16::MAX as f32) as i16);
        }
    }
}

impl Source for SequenceSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        self.current
            .as_ref()
            .map(|state| state.channels)
            .unwrap_or(2)
    }

    fn sample_rate(&self) -> u32 {
        self.current
            .as_ref()
            .map(|state| state.sample_rate)
            .unwrap_or(44_100)
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct TapSource<S> {
    inner: S,
    tap: crate::visualizer::PcmTap,
}

impl<S: Iterator<Item = i16>> Iterator for TapSource<S> {
    type Item = i16;

    fn next(&mut self) -> Option<Self::Item> {
        let sample = self.inner.next()?;
        if let Ok(mut tap) = self.tap.lock() {
            tap.push_back(sample as f32 / 32768.0);
            while tap.len() > 4096 {
                tap.pop_front();
            }
        }
        Some(sample)
    }
}

impl<S: Source<Item = i16>> Source for TapSource<S> {
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }

    fn channels(&self) -> u16 {
        self.inner.channels()
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

#[test]
fn sequence_is_gapless_without_crossfade() {
    let shared = Arc::new(Mutex::new(stopped_state()));
    let sequence = Arc::new(Mutex::new((None, 0)));
    let track = |id: i64| Track {
        id,
        path: format!("{id}"),
        title: None,
        artist: None,
        album: None,
        album_artist: None,
        track_no: None,
        disc_no: None,
        year: None,
        genre: None,
        duration_ms: 100,
        format: "wav".into(),
        sample_rate: 8000,
        channels: 1,
        bitrate: 0,
        missing: false,
        art_id: None,
    };
    let mut starts = VecDeque::new();
    starts.push_back(SequenceStart {
        track: track(1),
        source: Box::new(SamplesBuffer::new(1, 8000, vec![1i16; 800])),
        duration_ms: 100,
    });
    starts.push_back(SequenceStart {
        track: track(2),
        source: Box::new(SamplesBuffer::new(1, 8000, vec![2i16; 800])),
        duration_ms: 100,
    });
    let mut source =
        SequenceSource::new(starts, 0, shared, sequence.clone(), Arc::new(Mutex::new(0)));
    let samples: Vec<i16> = source.by_ref().take(2000).collect();
    assert_eq!(samples.len(), 1600);
    assert_eq!(samples[0], 1);
    assert_eq!(samples[800], 2);
    assert_eq!(
        sequence.lock().unwrap().0.as_ref().map(|track| track.id),
        Some(2)
    );
}

#[test]
fn resamples_mixed_rates_and_channels() {
    use rodio::buffer::SamplesBuffer;
    let source: Box<dyn Source<Item = i16> + Send> =
        Box::new(SamplesBuffer::new(2, 48_000, vec![100i16; 96_000]));
    let resampled = resample_source(source, 44_100, 1);
    assert_eq!(resampled.sample_rate(), 44_100);
    assert_eq!(resampled.channels(), 1);
    assert_eq!(resampled.count(), 44_100);
}

#[test]
fn sequence_crossfades_and_advances_track() {
    let shared = Arc::new(Mutex::new(stopped_state()));
    let sequence = Arc::new(Mutex::new((None, 0)));
    let first = Track {
        id: 1,
        path: "one".into(),
        title: None,
        artist: None,
        album: None,
        album_artist: None,
        track_no: None,
        disc_no: None,
        year: None,
        genre: None,
        duration_ms: 100,
        format: "wav".into(),
        sample_rate: 8000,
        channels: 1,
        bitrate: 0,
        missing: false,
        art_id: None,
    };
    let second = Track {
        id: 2,
        path: "two".into(),
        title: None,
        artist: None,
        album: None,
        album_artist: None,
        track_no: None,
        disc_no: None,
        year: None,
        genre: None,
        duration_ms: 100,
        format: "wav".into(),
        sample_rate: 8000,
        channels: 1,
        bitrate: 0,
        missing: false,
        art_id: None,
    };
    let mut starts = VecDeque::new();
    starts.push_back(SequenceStart {
        track: first,
        source: Box::new(SamplesBuffer::new(1, 8000, vec![100i16; 800])),
        duration_ms: 100,
    });
    starts.push_back(SequenceStart {
        track: second,
        source: Box::new(SamplesBuffer::new(1, 8000, vec![200i16; 800])),
        duration_ms: 100,
    });
    let mut source = SequenceSource::new(
        starts,
        50,
        shared.clone(),
        sequence.clone(),
        Arc::new(Mutex::new(0)),
    );
    let samples: Vec<i16> = source.by_ref().take(2000).collect();
    assert_eq!(samples.len(), 1200);
    assert!(samples.contains(&100));
    assert!(samples.contains(&200));
    assert_eq!(
        sequence.lock().unwrap().0.as_ref().map(|track| track.id),
        Some(2)
    );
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
            year: None,
            genre: None,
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
    fn null_transport_handles_alac() {
        let path = Path::new("tests/fixtures/tone.alac");
        let mut engine = PlaybackEngine::null();
        engine.play(track(path), path).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(engine.state().state, "playing");
        assert!(engine.position_ms() > 0);
        engine.stop();
    }

    #[test]
    fn sequence_advances_from_aac_to_flac() {
        let shared = Arc::new(Mutex::new(stopped_state()));
        let sequence = Arc::new(Mutex::new((None, 0)));
        let aac = decode_mp4_audio(Path::new("tests/fixtures/tone.m4a"), 0).unwrap();
        let flac = Decoder::new(BufReader::new(
            File::open("tests/fixtures/tone.flac").unwrap(),
        ))
        .unwrap();
        let mut starts = VecDeque::new();
        starts.push_back(SequenceStart {
            track: Track {
                id: 1,
                path: "aac".into(),
                title: None,
                artist: None,
                album: None,
                album_artist: None,
                track_no: None,
                disc_no: None,
                year: None,
                genre: None,
                duration_ms: 323,
                format: "m4a".into(),
                sample_rate: 44100,
                channels: 1,
                bitrate: 0,
                missing: false,
                art_id: None,
            },
            source: Box::new(aac),
            duration_ms: 323,
        });
        starts.push_back(SequenceStart {
            track: Track {
                id: 2,
                path: "flac".into(),
                title: None,
                artist: None,
                album: None,
                album_artist: None,
                track_no: None,
                disc_no: None,
                year: None,
                genre: None,
                duration_ms: 150,
                format: "flac".into(),
                sample_rate: 44100,
                channels: 1,
                bitrate: 0,
                missing: false,
                art_id: None,
            },
            source: Box::new(flac),
            duration_ms: 150,
        });
        let mut source =
            SequenceSource::new(starts, 0, shared, sequence.clone(), Arc::new(Mutex::new(0)));
        let samples: Vec<i16> = source.by_ref().take(30000).collect();
        assert!(samples.len() > 20000, "len {}", samples.len());
        assert_eq!(
            sequence.lock().unwrap().0.as_ref().map(|track| track.id),
            Some(2)
        );
    }

    #[test]
    fn decodes_opus_webm_ogg_vorbis_and_mp3() {
        for fixture in ["tests/fixtures/tone.opus", "tests/fixtures/tone.webm"] {
            let source = if fixture.ends_with("webm") {
                try_decode_webm_opus(Path::new(fixture), 0)
                    .unwrap()
                    .unwrap()
            } else {
                try_decode_ogg_opus(Path::new(fixture), 0).unwrap().unwrap()
            };
            assert_eq!(source.sample_rate(), 48_000);
            assert!(source.count() > 0, "{fixture}");
        }
        assert!(try_decode_ogg_opus(Path::new("tests/fixtures/tone.ogg"), 0)
            .unwrap()
            .is_none());
        let fixture = "tests/fixtures/tone.mp3";
        let source = Decoder::new(BufReader::new(File::open(fixture).unwrap())).unwrap();
        assert!(source.count() > 0, "{fixture}");
    }

    #[test]
    fn decodes_the_aac_fixture() {
        let source = decode_mp4_audio(Path::new("tests/fixtures/tone.m4a"), 0).unwrap();
        assert_eq!(source.sample_rate(), 44100);
        assert_eq!(source.channels(), 1);
        assert!(source.count() > 0);
    }

    #[test]
    fn decodes_the_alac_fixture() {
        let directory = tempfile::tempdir().unwrap();
        let m4a = directory.path().join("tone.m4a");
        std::fs::copy("tests/fixtures/tone.alac", &m4a).unwrap();
        for fixture in [Path::new("tests/fixtures/tone.alac"), m4a.as_path()] {
            let source = decode_mp4_audio(fixture, 0).unwrap();
            assert_eq!(source.sample_rate(), 44100, "{}", fixture.display());
            assert_eq!(source.channels(), 1, "{}", fixture.display());
            assert!(source.count() > 0, "{}", fixture.display());
        }
    }

    #[test]
    fn decodes_the_flac_fixture() {
        let file = File::open("tests/fixtures/tone.flac").unwrap();
        let decoder = Decoder::new(BufReader::new(file)).unwrap();
        assert!(decoder.count() > 0);
    }
}
