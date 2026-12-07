use crate::{
    finite_sample,
    key::{MAJOR, MINOR},
};
use anyhow::Result;
use openlab_core::{Frame, KeyMode, MusicalKey};
use openlab_project::WavInput;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{path::Path, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioIdentity {
    pub tempo: Option<TempoEstimate>,
    pub key: Option<TrackKeyEstimate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TempoEstimate {
    pub bpm: u32,
    pub tentative: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackKeyEstimate {
    pub key: MusicalKey,
    pub tentative: bool,
}

/// Analyze a bounded amount of project media on a worker. Silence or weak evidence yields no estimate.
pub fn analyze_audio_identity(path: &Path) -> Result<AudioIdentity> {
    let mut input = WavInput::open(path)?;
    let info = input.info();
    let decimation = (info.sample_rate / 11_025).max(1);
    let rate = f64::from(info.sample_rate) / f64::from(decimation);
    let mut planner = FftPlanner::new();
    let mut rhythm_fft = Spectrum::new(planner.plan_fft_forward(1024));
    let mut tonal_fft = Spectrum::new(planner.plan_fft_forward(8192));
    let mut rhythms = Vec::new();
    let mut tonality = Tonality::default();
    let window = Frame::from(info.sample_rate) * 24;
    let (starts, size) = if info.frames <= 3 * window {
        (vec![0], info.frames)
    } else {
        let tail = info.frames - window;
        (vec![0, tail / 2, tail], window)
    };
    for start in starts {
        let samples = reduced_audio(&mut input, start, size, decimation)?;
        rhythms.push(onsets(&samples, rate, &mut rhythm_fft));
        tonality.accumulate(&samples, rate, &mut tonal_fft);
    }
    Ok(AudioIdentity {
        tempo: estimate_tempo(&rhythms, rate / 128.),
        key: tonality.estimate(),
    })
}

fn reduced_audio(
    input: &mut WavInput,
    start: Frame,
    frames: Frame,
    factor: u32,
) -> Result<Vec<[f32; 2]>> {
    let mut output = Vec::with_capacity((frames / Frame::from(factor)) as usize);
    let mut position = 0;
    let mut scratch = [[0.; 2]; 4096];
    let mut sum = [0_f64; 2];
    let mut filled = 0;
    while position < frames {
        let count = (frames - position).min(scratch.len() as Frame) as usize;
        input.read_at(start + position, &mut scratch[..count])?;
        for frame in &scratch[..count] {
            for (total, sample) in sum.iter_mut().zip(frame) {
                *total += f64::from(finite_sample(*sample).clamp(-4., 4.));
            }
            filled += 1;
            if filled == factor {
                output.push(sum.map(|sample| (sample / f64::from(factor)) as f32));
                sum = [0.; 2];
                filled = 0;
            }
        }
        position += count as Frame;
    }
    Ok(output)
}

struct Spectrum {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    data: Vec<Complex32>,
    scratch: Vec<Complex32>,
    magnitude: Vec<f64>,
}

impl Spectrum {
    fn new(fft: Arc<dyn Fft<f32>>) -> Self {
        let n = fft.len();
        let window = (0..n)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
            .collect();
        Self {
            scratch: vec![Complex32::default(); fft.get_inplace_scratch_len()],
            fft,
            window,
            data: vec![Complex32::default(); n],
            magnitude: vec![0.; n / 2],
        }
    }

    fn measure(&mut self, frames: &[[f32; 2]]) -> &[f64] {
        for ((slot, [left, right]), window) in self.data.iter_mut().zip(frames).zip(&self.window) {
            *slot = Complex32::new(left * window, right * window);
        }
        self.fft
            .process_with_scratch(&mut self.data, &mut self.scratch);
        // Pack the two real channels into one FFT. Combining their magnitude avoids phase cancellation.
        self.magnitude[0] = 0.;
        let n = self.data.len();
        for (k, magnitude) in self.magnitude.iter_mut().enumerate().skip(1) {
            let energy = (self.data[k].norm_sqr() + self.data[n - k].norm_sqr()) * 0.5;
            *magnitude = f64::from(energy.sqrt()) * 2. / n as f64;
        }
        &self.magnitude
    }
}

fn onsets(audio: &[[f32; 2]], rate: f64, fft: &mut Spectrum) -> Vec<f64> {
    let mut rows = Vec::new();
    let n = fft.window.len();
    let hz = rate / n as f64;
    let low = (175. / hz).round() as usize;
    let high = (1_150. / hz).round() as usize;
    let mut previous = vec![0.; n / 2];
    for frame in audio.windows(n).step_by(128) {
        let spectrum = fft.measure(frame);
        let mut flux = [0.; 3];
        for (i, (&magnitude, last)) in spectrum.iter().zip(&mut previous).enumerate().skip(2) {
            let log = (magnitude * 800.).ln_1p();
            let band = if i < low {
                0
            } else if i < high {
                1
            } else {
                2
            };
            flux[band] += (log - *last).max(0.);
            *last = log;
        }
        rows.push(flux);
    }
    if rows.len() < 2 {
        return Vec::new();
    }
    rows[0] = [0.; 3];
    let scales: [f64; 3] = std::array::from_fn(|band| {
        (rows.iter().map(|f| f[band] * f[band]).sum::<f64>() / rows.len() as f64).sqrt()
    });
    if scales.into_iter().sum::<f64>() < 0.12 {
        return Vec::new();
    }
    let envelope: Vec<_> = rows
        .into_iter()
        .map(|flux| {
            flux.into_iter()
                .zip(scales)
                .zip([0.58, 0.27, 0.15])
                .map(|((value, scale), weight)| {
                    weight * (value / scale.max(0.12) - 0.8).clamp(0., 8.)
                })
                .sum::<f64>()
        })
        .collect();
    let mut smooth = envelope.clone();
    for (i, window) in envelope.windows(3).enumerate() {
        smooth[i + 1] = window[0] * 0.2 + window[1] * 0.6 + window[2] * 0.2;
    }
    smooth
}

fn estimate_tempo(rhythms: &[Vec<f64>], fps: f64) -> Option<TempoEstimate> {
    let sections: Vec<_> = rhythms
        .iter()
        .filter(|section| {
            section
                .windows(3)
                .filter(|w| w[1] >= 0.40 && w[1] > w[0] && w[1] >= w[2])
                .count()
                >= 3
        })
        .collect();
    if sections.is_empty() {
        return None;
    }
    let min_lag = (fps * 60. / 240.).floor() as usize;
    let max_lag = (fps * 60. / 40.).ceil() as usize;
    let correlation: Vec<_> = (0..=2 * max_lag + 2)
        .map(|lag| {
            let mut sums = [0.; 3];
            for section in &sections {
                let overlap = section.len().saturating_sub(lag);
                for (&a, &b) in section.iter().take(overlap).zip(section.iter().skip(lag)) {
                    sums[0] += a * b;
                    sums[1] += a * a;
                    sums[2] += b * b;
                }
            }
            sums[0] / (sums[1] * sums[2]).sqrt().max(1e-10)
        })
        .collect();
    let score = |lag: usize| {
        let bpm = fps * 60. / lag as f64;
        let half = correlation[(lag / 2).max(1)].max(correlation[lag.div_ceil(2)]);
        correlation[lag] + 0.23 * correlation[2 * lag]
            - 0.22 * half
            - 0.075 * (bpm / 120.).log2().powi(2)
    };
    let mut candidates: Vec<_> = (min_lag..=max_lag)
        .filter(|&k| {
            correlation[k] >= 0.32
                && correlation[k] >= correlation[k - 1]
                && correlation[k] >= correlation[k + 1]
        })
        .map(|k| (score(k), k))
        .collect();
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let &(strength, lag) = candidates.first()?;
    if strength < 0.28 {
        return None;
    }
    let [a, peak, b] = [correlation[lag - 1], correlation[lag], correlation[lag + 1]];
    let curvature = a - 2. * peak + b;
    let shift = if curvature < -1e-8 {
        (0.5 * (a - b) / curvature).clamp(-0.5, 0.5)
    } else {
        0.
    };
    let bpm = (fps * 60. / (lag as f64 + shift)).round() as u32;
    let close = candidates
        .iter()
        .skip(1)
        .any(|&(other, other_lag)| lag.abs_diff(other_lag) > 2 && strength - other < 0.08);
    Some(TempoEstimate {
        bpm: bpm.clamp(40, 240),
        tentative: close || peak < 0.54,
    })
}

#[derive(Default)]
struct Tonality {
    chroma: [f64; 12],
    bass: [f64; 12],
    first: Option<[f64; 12]>,
    last: [f64; 12],
    frames: usize,
}

impl Tonality {
    fn accumulate(&mut self, audio: &[[f32; 2]], rate: f64, fft: &mut Spectrum) {
        let n = fft.window.len();
        let hz = rate / n as f64;
        let low = (43. / hz).ceil() as usize;
        let high = ((2_600. / hz).floor() as usize).min(n / 2 - 18);
        for frame in audio.windows(n).step_by((rate / 10.).round() as usize) {
            let spectrum = fft.measure(frame);
            let max = spectrum[low..high].iter().copied().fold(0., f64::max);
            if max < 0.0002 {
                continue;
            }
            let energy = spectrum[low..high].iter().map(|v| v * v).sum::<f64>();
            let mut peak_energy = 0.;
            let mut peaks: Vec<(f64, f64)> = Vec::new();
            let mut chroma = [0.; 12];
            let mut bass = [0.; 12];
            for i in low..high {
                let [a, b, c] = [spectrum[i - 1], spectrum[i], spectrum[i + 1]];
                if b < max * 0.045 || b <= a || b <= c {
                    continue;
                }
                let floor = spectrum[i - 10..i - 3]
                    .iter()
                    .chain(&spectrum[i + 4..i + 11])
                    .sum::<f64>()
                    / 14.;
                if b < floor * 4.5 {
                    continue;
                }
                let [a, b_log, c] = [a.max(1e-12).ln(), b.ln(), c.max(1e-12).ln()];
                let fraction = (0.5 * (a - c) / (a - 2. * b_log + c)).clamp(-0.5, 0.5);
                let frequency = (i as f64 + fraction) * hz;
                let note = 69. + 12. * (frequency / 440.).log2();
                let pitch = note.round();
                let error = (note - pitch).abs();
                if error > 0.38 {
                    continue;
                }
                peak_energy += b * b;
                let harmonic = peaks.iter().any(|&(lower, magnitude)| {
                    let ratio = frequency / lower;
                    let order = ratio.round();
                    (2.0..=7.0).contains(&order)
                        && (ratio - order).abs() < 0.025 * order
                        && magnitude > 0.36 * b
                });
                peaks.push((frequency, b));
                let bin = (pitch as i32).rem_euclid(12) as usize;
                let weight = b.powf(0.72) * (1. - error) * if harmonic { 0.08 } else { 1. };
                chroma[bin] += weight;
                if frequency < 270. {
                    bass[bin] += weight * (130. / frequency).min(2.);
                }
            }
            if peak_energy < energy * 0.20 {
                continue;
            }
            let total = chroma.iter().sum::<f64>();
            if total <= 0. {
                continue;
            }
            let chroma = chroma.map(|v| v / total);
            for i in 0..12 {
                self.chroma[i] += chroma[i];
                self.bass[i] += bass[i] / total;
            }
            self.first.get_or_insert(chroma);
            self.last = chroma;
            self.frames += 1;
        }
    }

    fn estimate(&self) -> Option<TrackKeyEstimate> {
        let first = self.first?;
        let mass = self.chroma.iter().sum::<f64>();
        let distinct = self
            .chroma
            .iter()
            .filter(|&&value| value > 0.045 * mass)
            .count();
        if self.frames < 4 || distinct < 3 {
            return None;
        }
        let bass_mass = self.bass.iter().sum::<f64>().max(1e-8);
        let mean = mass / 12.;
        let variance = self
            .chroma
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>();
        if variance < mass * mass * 0.002 {
            return None;
        }
        let mut candidates = Vec::new();
        for (mode, profile, scale) in [
            (KeyMode::Major, MAJOR, [0, 2, 4, 5, 7, 9, 11]),
            (KeyMode::Minor, MINOR, [0, 2, 3, 5, 7, 8, 10]),
        ] {
            let target_mean = profile.iter().sum::<f64>() / 12.;
            let profile = profile.map(|v| v - target_mean);
            let norm = (variance * profile.iter().map(|v| v * v).sum::<f64>()).sqrt();
            for root in 0..12 {
                let weight = |delta| self.chroma[(root + delta) % 12];
                let fit = scale.iter().map(|&i| weight(i)).sum::<f64>() / mass;
                if fit < 0.74 {
                    continue;
                }
                let correlation = profile
                    .iter()
                    .enumerate()
                    .map(|(i, p)| p * (weight(i) - mean))
                    .sum::<f64>()
                    / norm;
                let tonic = 0.48 * self.bass[root] / bass_mass
                    + 0.10 * first[root]
                    + 0.20 * self.last[root];
                let support = weight(0) >= mass * 0.06 && weight(scale[2]) >= mass * 0.045;
                candidates.push((
                    correlation + 0.8 * fit + tonic,
                    fit,
                    support,
                    MusicalKey {
                        root: root as u8,
                        mode,
                    },
                ));
            }
        }
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        let &(score, fit, support, key) = candidates.first()?;
        let margin = candidates
            .get(1)
            .map_or(f64::INFINITY, |next| score - next.0);
        Some(TrackKeyEstimate {
            key,
            tentative: distinct < 4 || !support || fit < 0.84 || margin < 0.10,
        })
    }
}
