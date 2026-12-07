use crate::mix::{BLOCK, Mixer};
use anyhow::{Result, ensure};
use ebur128::{EbuR128, Mode};
use openlab_project::{Timeline, WavInput};
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct MixMetrics {
    pub lufs: Option<f64>,
    pub true_peak_db: Option<f64>,
    pub sample_peak_db: Option<f64>,
    pub seconds: f64,
    pub channels: u16,
}

impl MixMetrics {
    /// Match stereo monitoring to the quieter program, keeping both predicted peaks below -1 dBTP.
    /// The renderer duplicates a mono file into both output channels.
    pub fn matched_monitor_gains(self, reference: Self) -> Option<[f32; 2]> {
        let stereo_loudness = |m: Self| {
            m.lufs.map(|l| {
                l + if m.channels == 1 {
                    10.0 * 2.0_f64.log10()
                } else {
                    0.0
                }
            })
        };
        let a = stereo_loudness(self)?;
        let b = stereo_loudness(reference)?;
        let target = a
            .min(b)
            .min(a - 1.0 - self.true_peak_db?)
            .min(b - 1.0 - reference.true_peak_db?);
        Some([a, b].map(|l| 10.0_f64.powf((target - l) / 20.0) as f32))
    }
    pub fn target_gain(self, target: f64, ceiling: f64) -> Option<f64> {
        if !(-36.0..=-6.0).contains(&target) || !(-6.0..=0.0).contains(&ceiling) {
            return None;
        }
        // Leave a small reserve for variation between oversampling filters in playback tools.
        Some((target - self.lufs?).min(ceiling - 0.2 - self.true_peak_db?))
    }
}

fn measure(
    rate: u32,
    channels: u16,
    mut read: impl FnMut(&mut [[f32; 2]]) -> Result<usize>,
    cancelled: impl Fn() -> bool,
) -> Result<MixMetrics> {
    let mut meter = EbuR128::new(
        channels.into(),
        rate,
        Mode::I | Mode::TRUE_PEAK | Mode::HISTOGRAM,
    )?;
    let mut audio = [[0.0; 2]; BLOCK];
    let mut mono = [0.0; BLOCK];
    let mut total = 0_u64;
    loop {
        ensure!(!cancelled(), "Analysis cancelled");
        let count = read(&mut audio)?;
        if count == 0 {
            break;
        }
        let input = if channels == 1 {
            for (out, frame) in mono.iter_mut().zip(&audio[..count]) {
                *out = frame[0];
            }
            &mono[..count]
        } else {
            audio[..count].as_flattened()
        };
        ensure!(
            input.iter().all(|x| x.is_finite()),
            "Analysis encountered non-finite audio"
        );
        meter.add_frames_f32(input)?;
        total += count as u64;
    }
    // Flush the interpolation filter so a transient at the end is included in true peak.
    let loudness = meter.loudness_global()?;
    meter.add_frames_f32(&[0.0; 256])?;
    let mut peaks = [0.0_f64; 2];
    for ch in 0..u32::from(channels) {
        peaks[0] = peaks[0].max(meter.true_peak(ch)?);
        peaks[1] = peaks[1].max(meter.sample_peak(ch)?);
    }
    let db = |value: f64| (value > 0.0).then(|| 20.0 * value.log10());
    Ok(MixMetrics {
        lufs: loudness.is_finite().then_some(loudness),
        true_peak_db: db(peaks[0]),
        sample_peak_db: db(peaks[1]),
        seconds: total as f64 / f64::from(rate),
        channels,
    })
}

pub fn analyze_timeline(timeline: Timeline, cancelled: impl Fn() -> bool) -> Result<MixMetrics> {
    ensure!(timeline.start == 0, "Analyze the full mix from frame zero");
    let mut mixer = Mixer::open(timeline)?;
    measure(mixer.rate, 2, |out| mixer.read(out), cancelled)
}

pub fn analyze_reference(path: &Path, cancelled: impl Fn() -> bool) -> Result<MixMetrics> {
    let mut source = WavInput::open(path)?;
    let info = source.info();
    let mut position = 0;
    measure(
        info.sample_rate,
        info.channels,
        |out| {
            let count = (info.frames - position).min(out.len() as u64) as usize;
            source.read_at(position, &mut out[..count])?;
            position += count as u64;
            Ok(count)
        },
        cancelled,
    )
}
