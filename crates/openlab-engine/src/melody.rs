use anyhow::{Result, ensure};
use openlab_core::{Frame, Note};
use openlab_project::{RenderClip, WavInput};

/// Detect one pitched line in a dry source range. Frames returned use the session clock.
pub fn extract_melody(
    clip: RenderClip,
    rate: u32,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<Note>> {
    let mut notes = Vec::new();
    let mut run: Option<(u8, Frame, f64, u32)> = None;
    scan_pitch(&clip, rate, cancelled, |edge, note| {
        let note = note.map(|(midi, rms)| (midi.round() as u8, rms));
        if run.as_ref().map(|r| r.0) != note.map(|v| v.0)
            && let Some(previous) = run.take()
        {
            finish_run(&mut notes, previous, edge, clip.start, rate);
        }
        if let Some((key, rms)) = note {
            let entry = run.get_or_insert((key, edge, 0., 0));
            entry.2 += rms;
            entry.3 += 1;
        }
    })?;
    if let Some(previous) = run {
        finish_run(&mut notes, previous, clip.frames, clip.start, rate);
    }
    Ok(notes)
}

pub(crate) fn scan_pitch(
    clip: &RenderClip,
    rate: u32,
    cancelled: impl Fn() -> bool,
    visit: impl FnMut(Frame, Option<(f32, f64)>),
) -> Result<()> {
    scan_pitch_at(clip, rate, (10, 40), cancelled, visit)
}

pub(crate) fn scan_pitch_at(
    clip: &RenderClip,
    rate: u32,
    (hop_ms, window_ms): (u32, u32),
    cancelled: impl Fn() -> bool,
    mut visit: impl FnMut(Frame, Option<(f32, f64)>),
) -> Result<()> {
    let mut audio = WavInput::open(&clip.path)?;
    let info = audio.info();
    ensure!(
        info.sample_rate == rate
            && info.frames == clip.source_frames
            && clip.source_start <= info.frames
            && clip.frames <= info.frames - clip.source_start,
        "Source WAV changed"
    );
    ensure!(
        clip.frames <= u64::from(rate) * 300,
        "Melody extraction supports clips up to five minutes"
    );
    // Work near 8 kHz. Smooth before decimation, retaining each channel for antiphase stereo.
    let stride = (rate / 8000).max(1);
    let hz = f64::from(rate) / f64::from(stride);
    let hop = (hz * f64::from(hop_ms) / 1000.).round() as usize;
    let window = hop * (window_ms / hop_ms) as usize;
    let mut samples = vec![[0.0; 2]; window / 2];
    samples.reserve(window);
    let mut curve = vec![0.0_f64; (hz / 70.).ceil() as usize + 2];
    let mut filter = [[0_f32; 2]; 2];
    let alpha = (1.0 - (-std::f64::consts::TAU * 1800.0 / f64::from(rate)).exp()) as f32;
    let mut index = 0u64;
    let mut frame = [[0.0; 2]; 2048];
    let mut position = 0;
    let tick = hop as u64 * u64::from(stride);
    let mut center = 0_u64;
    let mut accept = |sample: [f32; 2]| {
        samples.push(sample);
        if samples.len() != window {
            return;
        }
        let edge = center.saturating_sub(tick / 2).min(clip.frames);
        visit(edge, detect(&samples, hz, &mut curve));
        center += tick;
        samples.copy_within(hop.., 0);
        samples.truncate(window - hop);
    };
    while position < clip.frames {
        ensure!(!cancelled(), "Melody extraction cancelled");
        let count = (clip.frames - position).min(frame.len() as u64) as usize;
        audio.read_at(clip.source_start + position, &mut frame[..count])?;
        for pair in &frame[..count] {
            for (ch, &s) in pair.iter().enumerate() {
                let s = crate::finite_sample(s).clamp(-1.0, 1.0);
                filter[0][ch] += alpha * (s - filter[0][ch]);
                filter[1][ch] += alpha * (filter[0][ch] - filter[1][ch]);
            }
            if index.is_multiple_of(u64::from(stride)) {
                accept(filter[1]);
            }
            index += 1;
        }
        position += count as u64;
    }
    for _ in 0..window / 2 {
        accept([0., 0.]);
    }
    Ok(())
}

fn finish_run(
    notes: &mut Vec<Note>,
    (key, start, energy, ticks): (u8, Frame, f64, u32),
    end: Frame,
    offset: Frame,
    rate: u32,
) {
    let frames = end.saturating_sub(start);
    if frames >= u64::from(rate) / 20 && ticks >= 4 {
        let rms = energy / f64::from(ticks);
        notes.push(Note {
            start: offset + start,
            frames,
            key,
            velocity: (100. + 30. * rms.max(1e-6).log10())
                .round()
                .clamp(16., 120.) as u8,
            drum_pitch: None,
        });
    }
}

/// First sufficiently periodic minimum of the cumulative mean normalized difference.
pub(super) fn detect(samples: &[[f32; 2]], rate: f64, curve: &mut [f64]) -> Option<(f32, f64)> {
    let mut sum = [0.0_f64; 2];
    let mut squares = [0.0_f64; 2];
    for frame in samples {
        for c in 0..2 {
            let s = f64::from(frame[c]);
            sum[c] += s;
            squares[c] += s * s;
        }
    }
    let n = samples.len() as f64;
    let rms = [0, 1].map(|c| (squares[c] / n - (sum[c] / n).powi(2)).max(0.).sqrt());
    let ch = usize::from(rms[1] > rms[0]);
    if rms[ch] < 0.004 {
        return None;
    }
    let length = samples.len() - curve.len();
    let mut cumulative = 0.;
    curve[0] = 1.;
    for (lag, out) in curve.iter_mut().enumerate().skip(1) {
        let d: f64 = samples[..length]
            .iter()
            .zip(&samples[lag..])
            .map(|(a, b)| f64::from(a[ch] - b[ch]).powi(2))
            .sum();
        cumulative += d;
        *out = if cumulative > f64::EPSILON {
            d * lag as f64 / cumulative
        } else {
            1.0
        };
    }
    let mut lag = (rate / 1050.).floor() as usize;
    while lag + 1 < curve.len() {
        if curve[lag] < 0.12 {
            while lag + 1 < curve.len() - 1 && curve[lag + 1] < curve[lag] {
                lag += 1;
            }
            let (a, b, c) = (curve[lag - 1], curve[lag], curve[lag + 1]);
            let denom = a - 2. * b + c;
            let delta = if denom.abs() > 1e-9 {
                ((a - c) / (2. * denom)).clamp(-0.5, 0.5)
            } else {
                0.
            };
            let hz = rate / (lag as f64 + delta);
            if !(70.0..=1050.).contains(&hz) {
                return None;
            }
            return Some(((69. + 12. * (hz / 440.).log2()) as f32, rms[ch]));
        }
        lag += 1;
    }
    None
}
