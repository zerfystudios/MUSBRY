use anyhow::{Result, ensure};
use openlab_project::{RenderClip, WavInput};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{f32::consts::PI, sync::Arc};

/// A conservative stationary-noise pass before the voice model. Windowing and
/// overlap-add leave the original sample positions intact.
pub(crate) struct NoiseFloor {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    bins: Vec<Complex32>,
    window: Vec<f32>,
    noise: Vec<Vec<f32>>,
    gain: Vec<Vec<f32>>,
    input: Vec<[f32; 2]>,
    overlap: Vec<[f32; 2]>,
    emitted: Vec<[f32; 2]>,
    filled: usize,
    pending: usize,
}

impl NoiseFloor {
    pub(crate) fn learn(
        wav: &mut WavInput,
        clip: &RenderClip,
        rate: u32,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Self>> {
        let size = (rate as usize / 24).next_power_of_two();
        let count = (clip.frames / size as u64).min(32) as usize;
        if count < 6 {
            return Ok(None);
        }
        let channels = wav.info().channels as usize;
        let mut frames = vec![[0.; 2]; size];
        let mut windows = Vec::with_capacity(count);
        let span = clip.frames - size as u64;
        for step in 0..count {
            ensure!(!cancelled(), "Denoise cancelled");
            let start = clip.source_start + span * step as u64 / (count - 1) as u64;
            wav.read_at(start, &mut frames)?;
            let power = frames
                .iter()
                .map(|&[l, r]| sample(l).powi(2) + sample(r).powi(2))
                .sum::<f32>();
            windows.push((start, power));
        }
        windows.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
        let quiet = windows[count / 8].1;
        if quiet < 1e-8 {
            return Ok(None);
        }
        let reference: Vec<_> = windows
            .iter()
            .filter(|(_, power)| (quiet * 0.4..=quiet * 1.8).contains(power))
            .take(10)
            .collect();
        if reference.len() < 3 {
            return Ok(None);
        }
        let dynamic = windows[count * 3 / 4].1 >= quiet * 3.;
        let mut filter = Self::new(size, channels);
        for &&(start, _) in &reference {
            ensure!(!cancelled(), "Denoise cancelled");
            wav.read_at(start, &mut frames)?;
            for ch in 0..channels {
                filter.analyze(&frames, ch);
                for (noise, bin) in filter.noise[ch].iter_mut().zip(&filter.bins) {
                    *noise += bin.norm_sqr() / reference.len() as f32;
                }
            }
        }
        // A nearly constant pitched take can have no room tone to learn.
        // Only trust such a profile if there is broadband energy as well.
        if !dynamic {
            let mut broadband = false;
            for profile in &mut filter.noise {
                if flatness(profile) > 0.18 {
                    broadband = true;
                } else {
                    profile.fill(0.);
                }
            }
            if !broadband {
                return Ok(None);
            }
        }
        Ok(Some(filter))
    }

    fn new(size: usize, channels: usize) -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let scratch = vec![
            Complex32::default();
            forward
                .get_inplace_scratch_len()
                .max(inverse.get_inplace_scratch_len())
        ];
        let hop = size / 2;
        Self {
            forward,
            inverse,
            scratch,
            bins: vec![Complex32::default(); size],
            window: (0..size)
                .map(|i| (PI * (i as f32 + 0.5) / size as f32).sin())
                .collect(),
            noise: vec![vec![0.; size]; channels],
            gain: vec![vec![1.; size]; channels],
            input: vec![[0.; 2]; size],
            overlap: vec![[0.; 2]; hop],
            emitted: vec![[0.; 2]; hop],
            filled: 0,
            pending: 0,
        }
    }

    pub(crate) fn process(
        &mut self,
        mut frames: &[[f32; 2]],
        emit: &mut impl FnMut(&[[f32; 2]]) -> Result<()>,
    ) -> Result<()> {
        let hop = self.overlap.len();
        while !frames.is_empty() {
            let count = frames.len().min(hop - self.filled);
            self.input[hop + self.filled..][..count].copy_from_slice(&frames[..count]);
            self.filled += count;
            frames = &frames[count..];
            if self.filled == hop {
                self.render(hop, emit)?;
            }
        }
        Ok(())
    }

    pub(crate) fn finish(
        &mut self,
        emit: &mut impl FnMut(&[[f32; 2]]) -> Result<()>,
    ) -> Result<()> {
        if self.filled > 0 {
            self.render(self.filled, emit)?;
        }
        self.render(0, emit)
    }

    fn render(
        &mut self,
        count: usize,
        emit: &mut impl FnMut(&[[f32; 2]]) -> Result<()>,
    ) -> Result<()> {
        let size = self.bins.len();
        let hop = size / 2;
        for ch in 0..self.noise.len() {
            transform(
                &self.forward,
                &mut self.scratch,
                &mut self.bins,
                &self.input,
                &self.window,
                ch,
            );
            for ((bin, &noise), gain) in self
                .bins
                .iter_mut()
                .zip(&self.noise[ch])
                .zip(&mut self.gain[ch])
            {
                let power = bin.norm_sqr();
                let target = if noise == 0. {
                    1.
                } else {
                    (power / (power + 2.7 * noise)).clamp(0.33, 1.)
                };
                *gain += (target - *gain) * if target > *gain { 0.82 } else { 0.46 };
                *bin *= *gain;
            }
            self.inverse
                .process_with_scratch(&mut self.bins, &mut self.scratch);
            for i in 0..hop {
                self.emitted[i][ch] =
                    self.overlap[i][ch] + self.bins[i].re * self.window[i] / size as f32;
                self.overlap[i][ch] = self.bins[i + hop].re * self.window[i + hop] / size as f32;
            }
        }
        if self.noise.len() == 1 {
            for frame in &mut self.emitted {
                frame[1] = frame[0];
            }
        }
        emit(&self.emitted[..self.pending])?;
        self.input.copy_within(hop.., 0);
        self.input[hop..].fill([0.; 2]);
        self.pending = count;
        self.filled = 0;
        Ok(())
    }

    fn analyze(&mut self, frames: &[[f32; 2]], channel: usize) {
        transform(
            &self.forward,
            &mut self.scratch,
            &mut self.bins,
            frames,
            &self.window,
            channel,
        );
    }
}

fn transform(
    fft: &Arc<dyn Fft<f32>>,
    scratch: &mut [Complex32],
    bins: &mut [Complex32],
    frames: &[[f32; 2]],
    window: &[f32],
    channel: usize,
) {
    for ((bin, frame), gain) in bins.iter_mut().zip(frames).zip(window) {
        *bin = Complex32::new(sample(frame[channel]) * gain, 0.);
    }
    fft.process_with_scratch(bins, scratch);
}

fn sample(x: f32) -> f32 {
    if x.is_finite() { x.clamp(-8., 8.) } else { 0. }
}

fn flatness(power: &[f32]) -> f32 {
    let arithmetic = power.iter().sum::<f32>() / power.len() as f32;
    let geometric =
        (power.iter().map(|n| n.max(1e-12).ln()).sum::<f32>() / power.len() as f32).exp();
    geometric / arithmetic.max(1e-12)
}
