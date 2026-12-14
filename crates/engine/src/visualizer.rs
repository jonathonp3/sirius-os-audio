//! Small PCM visualizer tap and band computation.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub type PcmTap = Arc<Mutex<VecDeque<f32>>>;

pub fn new_tap() -> PcmTap {
    Arc::new(Mutex::new(VecDeque::with_capacity(4096)))
}

/// Compute `count` normalized bands from the most recent 1024 mono samples.
/// This is a compact Goertzel-style analysis, not a full FFT library.
pub fn bands(tap: &PcmTap, count: usize) -> Vec<f32> {
    let count = count.clamp(8, 128);
    let samples: Vec<f32> = tap
        .lock()
        .map(|tap| tap.iter().rev().take(1024).rev().copied().collect())
        .unwrap_or_default();
    if samples.is_empty() {
        return vec![0.0; count];
    }
    let sample_rate = 44_100.0f32;
    (0..count)
        .map(|band| {
            let fraction = (band + 1) as f32 / (count + 1) as f32;
            let frequency = 40.0 * (20_000.0f32 / 40.0).powf(fraction);
            let omega = 2.0 * std::f32::consts::PI * frequency / sample_rate;
            let (mut real, mut imag) = (0.0f32, 0.0f32);
            for (index, sample) in samples.iter().enumerate() {
                real += sample * (omega * index as f32).cos();
                imag -= sample * (omega * index as f32).sin();
            }
            let magnitude = (real * real + imag * imag).sqrt() / samples.len() as f32;
            (magnitude * 8.0).clamp(0.0, 1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_normalized_bands() {
        let tap = new_tap();
        tap.lock()
            .unwrap()
            .extend((0..1024).map(|i| (i as f32 * 0.1).sin() * 0.5));
        let values = bands(&tap, 64);
        assert_eq!(values.len(), 64);
        assert!(values.iter().all(|value| (0.0..=1.0).contains(value)));
    }
}
