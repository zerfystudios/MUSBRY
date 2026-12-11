use anyhow::{Context, Result, ensure};
use audio_stretch::Stretch;
use openlab_core::Frame;
use openlab_project::{RecordingWav, RenderClip, WavInput};
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct PitchRegion {
    pub start: Frame,
    pub end: Frame,
    pub midi: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Chromatic,
    Major,
    Minor,
}
impl Scale {
    pub(crate) fn intervals(self) -> &'static [i32] {
        match self {
            Self::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            Self::Major => &[0, 2, 4, 5, 7, 9, 11],
            Self::Minor => &[0, 2, 3, 5, 7, 8, 10],
        }
    }

    pub fn target(self, key: u8, pitch: f32) -> f32 {
        if self == Self::Chromatic {
            return pitch.round();
        }
        let degrees = self.intervals();
        let center = pitch.round() as i32;
        ((center - 3)..=(center + 3))
            .filter(|n| degrees.contains(&(n - i32::from(key)).rem_euclid(12)))
            .min_by(|a, b| {
                (*a as f32 - pitch)
                    .abs()
                    .total_cmp(&(*b as f32 - pitch).abs())
            })
            .unwrap() as f32
    }
}
#[derive(Clone, Copy, Debug)]
pub struct PitchEdit {
    pub region: PitchRegion,
    pub shift: f32,
}
#[derive(Clone, Copy)]
pub struct PitchSettings {
    pub transition_ms: f32,
    pub preserve_formants: bool,
}
pub const MAX_SECONDS: Frame = 120;

pub struct PitchAnalysis {
    pub regions: Vec<PitchRegion>,
    pub key: Option<crate::VocalKeyEstimate>,
}

pub fn analyze_vocal_pitch(
    clip: &RenderClip,
    rate: u32,
    cancelled: impl Fn() -> bool,
) -> Result<PitchAnalysis> {
    let runs = detect_runs(clip, rate, cancelled)?;
    let evidence: Vec<_> = runs
        .iter()
        .filter(|(_, ticks)| *ticks >= 3)
        .map(|(region, _)| *region)
        .collect();
    let key = crate::key::estimate(&evidence, rate);
    let regions = sustained_regions(runs, rate);
    Ok(PitchAnalysis { regions, key })
}

pub fn analyze_pitch(
    clip: &RenderClip,
    rate: u32,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<PitchRegion>> {
    Ok(sustained_regions(detect_runs(clip, rate, cancelled)?, rate))
}

fn sustained_regions(runs: Vec<(PitchRegion, u32)>, rate: u32) -> Vec<PitchRegion> {
    runs.into_iter()
        .filter_map(|(region, ticks)| {
            (ticks >= 4 && region.end - region.start >= Frame::from(rate) * 55 / 1000)
                .then_some(region)
        })
        .collect()
}

fn detect_runs(
    clip: &RenderClip,
    rate: u32,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<(PitchRegion, u32)>> {
    ensure!(
        clip.frames <= Frame::from(rate) * MAX_SECONDS,
        "Pitch tools accept clips up to two minutes"
    );
    let mut out = Vec::new();
    let mut run: Option<(i32, Frame, f32, u32)> = None;
    let mut finish = |(_, start, sum, n), end: Frame| {
        if end > start {
            out.push((
                PitchRegion {
                    start,
                    end,
                    midi: sum / n as f32,
                },
                n,
            ));
        }
    };
    crate::melody::scan_pitch(clip, rate, cancelled, |edge, note| {
        let key = note.map(|(midi, _)| midi.round() as i32);
        if run.is_some_and(|r| Some(r.0) != key)
            && let Some(r) = run.take()
        {
            finish(r, edge);
        }
        if let Some((midi, _)) = note {
            let r = run.get_or_insert((key.unwrap(), edge, 0., 0));
            r.2 += midi;
            r.3 += 1;
        }
    })?;
    if let Some(r) = run {
        finish(r, clip.frames);
    }
    Ok(out)
}

pub fn render_pitch(
    clip: &RenderClip,
    rate: u32,
    edits: &[PitchEdit],
    settings: PitchSettings,
    path: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<()> {
    ensure!(
        clip.frames <= Frame::from(rate) * MAX_SECONDS,
        "Pitch tools accept clips up to two minutes"
    );
    ensure!(
        (2.0..=80.0).contains(&settings.transition_ms),
        "Invalid pitch transition"
    );
    let mut cursor = 0;
    for e in edits {
        ensure!(
            cursor <= e.region.start
                && e.region.start < e.region.end
                && e.region.end <= clip.frames
                && (-12.0..=12.0).contains(&e.shift),
            "Invalid or overlapping pitch edits"
        );
        cursor = e.region.end;
    }
    let mut input = pitch_source(clip, rate)?;
    let info = input.info();
    write_rendered_asset(path, rate, info.channels, |output| {
        render_edits(&mut input, output, clip, edits, settings, cancelled)
    })
}

pub(crate) fn pitch_source(clip: &RenderClip, rate: u32) -> Result<WavInput> {
    let input = WavInput::open(&clip.path)?;
    let info = input.info();
    ensure!(
        info.sample_rate == rate
            && info.frames == clip.source_frames
            && clip.source_start <= info.frames
            && clip.frames <= info.frames - clip.source_start,
        "Clip source changed"
    );
    Ok(input)
}

pub(crate) fn write_rendered_asset(
    path: &Path,
    rate: u32,
    channels: u16,
    render: impl FnOnce(&mut RecordingWav) -> Result<()>,
) -> Result<()> {
    let mut stage =
        tempfile::NamedTempFile::new_in(path.parent().context("Audio output needs a directory")?)?;
    let mut output = RecordingWav::from_file(stage.reopen()?, rate, channels)?;
    render(&mut output)?;
    output.finish()?;
    stage.as_file_mut().sync_all()?;
    stage
        .persist_noclobber(path)
        .context("Save new rendered audio asset")?;
    Ok(())
}

fn render_edits(
    input: &mut WavInput,
    output: &mut RecordingWav,
    clip: &RenderClip,
    edits: &[PitchEdit],
    settings: PitchSettings,
    cancelled: impl Fn() -> bool,
) -> Result<()> {
    let info = input.info();
    let channels = usize::from(info.channels);
    let rate = info.sample_rate;
    let mut shifter = Stretch::with_seed(217);
    shifter.preset_default(channels, rate as f32, false);
    let padding = (shifter.input_latency() + shifter.output_latency()) as Frame;
    let blend = (settings.transition_ms * rate as f32 / 1000.) as usize;
    let mut position = 0;
    let mut block = [[0.; 2]; 2048];
    for e in edits.iter().filter(|e| e.shift.abs() >= 0.01) {
        ensure!(!cancelled(), "Pitch render cancelled");
        copy_range(
            input,
            output,
            clip.source_start + position,
            e.region.start - position,
            &mut block,
            &cancelled,
        )?;
        let start = e.region.start.saturating_sub(padding);
        let end = (e.region.end + padding).min(clip.frames);
        let source_length = (end - start) as usize;
        let length = source_length.max(shifter.output_seek_length(1.0) + 1);
        let mut planar = vec![vec![0.; length]; channels];
        let mut shifted = planar.clone();
        for index in (0..source_length).step_by(block.len()) {
            ensure!(!cancelled(), "Pitch render cancelled");
            let count = block.len().min(source_length - index);
            input.read_at(
                clip.source_start + start + index as Frame,
                &mut block[..count],
            )?;
            for (ch, track) in planar.iter_mut().enumerate() {
                for (out, frame) in track[index..index + count].iter_mut().zip(&block[..count]) {
                    *out = crate::finite_sample(frame[ch]);
                }
            }
        }
        shifter.reset();
        shifter.set_transpose_semitones(e.shift, 0.);
        shifter.set_formant_semitones(0., settings.preserve_formants);
        ensure!(
            shifter.exact(&planar, length, &mut shifted, length),
            "Pitch shifter could not process this region"
        );
        let offset = (e.region.start - start) as usize;
        let region = (e.region.end - e.region.start) as usize;
        for n in 0..region {
            let wet = (n.min(region - 1 - n) as f32 / blend.max(1) as f32).min(1.);
            let mut frame = [0.; 2];
            for ch in 0..channels {
                let raw = planar[ch][offset + n];
                frame[ch] = raw + (crate::finite_sample(shifted[ch][offset + n]) - raw) * wet;
            }
            output.write(frame)?;
        }
        position = e.region.end;
    }
    copy_range(
        input,
        output,
        clip.source_start + position,
        clip.frames - position,
        &mut block,
        &cancelled,
    )
}

pub(crate) fn copy_range(
    input: &mut WavInput,
    output: &mut RecordingWav,
    mut at: Frame,
    mut left: Frame,
    buffer: &mut [[f32; 2]],
    cancelled: &impl Fn() -> bool,
) -> Result<()> {
    while left > 0 {
        ensure!(!cancelled(), "Pitch render cancelled");
        let count = left.min(buffer.len() as Frame) as usize;
        input.read_at(at, &mut buffer[..count])?;
        for &frame in &buffer[..count] {
            output.write(frame.map(crate::finite_sample))?;
        }
        at += count as Frame;
        left -= count as Frame;
    }
    Ok(())
}
