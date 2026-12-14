//! PCM visualizer tap and FFT band computation.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

pub type PcmTap = Arc<Mutex<VecDeque<f32>>>;

pub fn new_tap() -> PcmTap {
    Arc::new(Mutex::new(VecDeque::with_capacity(4096)))
}

/// Compute `count` normalized FFT bands from the most recent 1024 mono samples.
pub fn bands(tap: &PcmTap, count: usize) -> Vec<f32> {
    const FFT_SIZE: usize = 1024;
    let count = count.clamp(8, 128);
    let mut samples: Vec<f32> = tap
        .lock()
        .map(|tap| tap.iter().rev().take(FFT_SIZE).rev().copied().collect())
        .unwrap_or_default();
    if samples.is_empty() {
        return vec![0.0; count];
    }
    samples.resize(FFT_SIZE, 0.0);
    let mut buffer: Vec<Complex<f32>> = samples
        .iter()
        .enumerate()
        .map(|(index, sample)| {
            // Hann window reduces spectral leakage.
            let window = 0.5
                - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / (FFT_SIZE - 1) as f32).cos();
            Complex::new(sample * window, 0.0)
        })
        .collect();
    let mut planner = FftPlanner::<f32>::new();
    planner.plan_fft_forward(FFT_SIZE).process(&mut buffer);

    let max_bin = FFT_SIZE / 2;
    (0..count)
        .map(|band| {
            let low = (band as f32 / count as f32 * max_bin as f32).floor() as usize;
            let high = (((band + 1) as f32 / count as f32) * max_bin as f32).ceil() as usize;
            let low = low.max(1).min(max_bin - 1);
            let high = high.max(low + 1).min(max_bin);
            let magnitude: f32 = buffer[low..high]
                .iter()
                .map(|value| value.norm())
                .sum::<f32>()
                / (high - low) as f32;
            (magnitude / (FFT_SIZE as f32 / 4.0)).clamp(0.0, 1.0)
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
        assert!(values.iter().any(|value| *value > 0.0));
    }
}
