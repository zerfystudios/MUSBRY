use anyhow::{Result, ensure};
use std::f64::consts::PI;

const PHASES: u64 = 256;

/// Round a timeline duration to the nearest destination frame, keeping nonempty clips nonempty.
pub fn resampled_frames(frames: u64, source_rate: u32, target_rate: u32) -> u64 {
    let scaled = u128::from(frames) * u128::from(target_rate);
    let rounded = (scaled + u128::from(source_rate) / 2) / u128::from(source_rate);
    u64::try_from(rounded)
        .unwrap_or(u64::MAX)
        .max(u64::from(frames > 0))
}

/// Sequential, band-limited stereo conversion. Run on a worker, outside the audio callback.
pub struct Resampler {
    source_rate: u32,
    target_rate: u32,
    radius: usize,
    coefficients: Vec<f32>,
    history: Vec<[f32; 2]>,
    history_start: u64,
    received: u64,
    emitted: u64,
    finished: bool,
}

impl Resampler {
    pub fn new(source_rate: u32, target_rate: u32) -> Result<Self> {
        ensure!(
            [source_rate, target_rate]
                .into_iter()
                .all(|r| (8_000..=192_000).contains(&r)),
            "Sample-rate conversion supports 8–192 kHz"
        );
        let ratio = (f64::from(target_rate) / f64::from(source_rate)).min(1.);
        let radius = (48. / ratio).ceil() as usize;
        let cutoff = ratio * 0.94;
        let taps = radius * 2;
        let mut coefficients = Vec::with_capacity(taps * (PHASES + 1) as usize);
        // Blackman-windowed sinc with a wider kernel when downsampling.
        for step in 0..=PHASES {
            let start = coefficients.len();
            let phase = step as f64 / PHASES as f64;
            let mut sum = 0.;
            for i in 0..taps {
                let distance = i as f64 - radius as f64 + 1. - phase;
                let x = PI * cutoff * distance;
                let sinc = if x == 0. { 1. } else { x.sin() / x };
                let angle = PI * distance / radius as f64;
                let window = 0.42 + 0.5 * angle.cos() + 0.08 * (2. * angle).cos();
                let weight = sinc * window;
                coefficients.push(weight as f32);
                sum += weight;
            }
            for weight in &mut coefficients[start..] {
                *weight /= sum as f32;
            }
        }
        Ok(Self {
            source_rate,
            target_rate,
            radius,
            coefficients,
            history: Vec::new(),
            history_start: 0,
            received: 0,
            emitted: 0,
            finished: false,
        })
    }

    pub fn reset(&mut self) {
        self.history.clear();
        self.history_start = 0;
        self.received = 0;
        self.emitted = 0;
        self.finished = false;
    }

    pub fn process(
        &mut self,
        frames: &[[f32; 2]],
        emit: impl FnMut([f32; 2]) -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.finished, "Reset the resampler before reusing it");
        self.history.extend(
            frames
                .iter()
                .map(|frame| frame.map(|sample| if sample.is_normal() { sample } else { 0. })),
        );
        self.received += frames.len() as u64;
        self.render(emit)
    }

    pub fn finish(&mut self, emit: impl FnMut([f32; 2]) -> Result<()>) -> Result<()> {
        self.finished = true;
        self.render(emit)
    }

    fn render(&mut self, mut emit: impl FnMut([f32; 2]) -> Result<()>) -> Result<()> {
        let target = resampled_frames(self.received, self.source_rate, self.target_rate);
        let output_rate = u64::from(self.target_rate);
        let input_rate = u64::from(self.source_rate);
        let taps = self.radius * 2;
        while self.emitted < target {
            let time = self.emitted * input_rate;
            let center = time / output_rate;
            if !self.finished && center + self.radius as u64 >= self.received {
                break;
            }
            let fractional = time % output_rate * PHASES;
            let phase = (fractional / output_rate) as usize;
            let blend = (fractional % output_rate) as f32 / output_rate as f32;
            let start = center as i64 + 1 - self.radius as i64;
            let (lower, upper) = self.coefficients[phase * taps..][..2 * taps].split_at(taps);
            let mut left = 0.;
            let mut right = 0.;
            for (i, (&low, &high)) in lower.iter().zip(upper).enumerate() {
                let index = (start + i as i64).clamp(0, self.received as i64 - 1) as u64;
                let sample = self.history[(index - self.history_start) as usize];
                let weight = f64::from(low + blend * (high - low));
                left += f64::from(sample[0]) * weight;
                right += f64::from(sample[1]) * weight;
            }
            let limit = f64::from(f32::MAX);
            emit([
                left.clamp(-limit, limit) as f32,
                right.clamp(-limit, limit) as f32,
            ])?;
            self.emitted += 1;
        }
        let next = self.emitted * input_rate / output_rate;
        let keep_from = next.saturating_sub(self.radius as u64).min(self.received);
        self.history
            .drain(..(keep_from - self.history_start) as usize);
        self.history_start = keep_from;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(input: &[[f32; 2]], from: u32, to: u32, block: usize) -> Vec<[f32; 2]> {
        let mut resampler = Resampler::new(from, to).unwrap();
        let mut rendered = Vec::new();
        let mut emit = |frame| {
            rendered.push(frame);
            Ok(())
        };
        for chunk in input.chunks(block) {
            resampler.process(chunk, &mut emit).unwrap();
        }
        resampler.finish(emit).unwrap();
        rendered
    }

    fn tone(frequency: f64, rate: u32, frames: usize) -> Vec<[f32; 2]> {
        (0..frames)
            .map(|i| {
                let left = (2. * PI * frequency * i as f64 / f64::from(rate)).sin() as f32;
                [left, 0.25]
            })
            .collect()
    }

    #[test]
    fn output_is_chunk_independent_and_keeps_pitch_duration_and_stereo() {
        for rate in [8_000, 22_050, 32_000, 44_100] {
            let input = tone(440., rate, rate as usize / 10);
            let output = convert(&input, rate, 48_000, 333);
            assert_eq!(output.len(), 4_800);
            assert_eq!(output, convert(&input, rate, 48_000, input.len()));
            let reference = tone(440., 48_000, 4_800);
            for (frame, expected) in output[400..4400].iter().zip(&reference[400..4400]) {
                assert!((frame[0] - expected[0]).abs() < 0.003, "rate {rate}");
                assert!((frame[1] - expected[1]).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn conversion_preserves_high_frequencies_that_fit_both_rates() {
        let input = tone(18_000., 44_100, 4_410);
        let output = convert(&input, 44_100, 48_000, 256);
        let reference = tone(18_000., 48_000, 4_800);
        for (frame, expected) in output[400..4400].iter().zip(&reference[400..4400]) {
            assert!((frame[0] - expected[0]).abs() < 0.001);
        }
    }

    #[test]
    fn downsampling_filters_frequencies_above_the_new_nyquist() {
        let input = tone(13_000., 48_000, 4_800);
        let output = convert(&input, 48_000, 16_000, 441);
        assert_eq!(output.len(), 1_600);
        assert!(output[100..1500].iter().all(|frame| frame[0].abs() < 0.001));
        assert!(output.iter().all(|frame| (frame[1] - 0.25).abs() < 1e-6));
    }
}
