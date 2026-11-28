use crate::finite_sample;
use anyhow::{Context, Result, ensure};
use openlab_core::{Frame, MAX_TIMELINE_FRAMES};
use openlab_project::{RecordingWav, RenderClip, Timeline, WavInput};
use std::path::Path;
use tempfile::NamedTempFile;

pub(crate) const BLOCK: usize = 1024;

pub struct ExportReport {
    pub frames: Frame,
    pub sample_rate: u32,
    pub peak: f32,
}

pub fn export_wav(timeline: Timeline, path: &Path) -> Result<ExportReport> {
    let mut mixer = Mixer::open(timeline)?;
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stage = NamedTempFile::new_in(directory)?;
    let mut wav = RecordingWav::from_file(stage.reopen()?, mixer.rate, 2)?;
    let mut block = [[0.0; 2]; BLOCK];
    let mut peak = 0.0_f32;
    loop {
        let size = mixer.read(&mut block)?;
        if size == 0 {
            break;
        }
        for &frame in &block[..size] {
            peak = peak.max(frame[0].abs()).max(frame[1].abs());
            wav.write(frame)?;
        }
    }
    wav.finish()?;
    stage
        .persist_noclobber(path)
        .with_context(|| format!("Save a new WAV at {}", path.display()))?;
    Ok(ExportReport {
        frames: mixer.length(),
        sample_rate: mixer.rate,
        peak,
    })
}

struct Source {
    clip: RenderClip,
    reader: WavInput,
}

pub(crate) struct Mixer {
    sources: Vec<Source>,
    pub(crate) rate: u32,
    start: Frame,
    position: Frame,
    end: Frame,
}

impl Mixer {
    pub(crate) fn open(timeline: Timeline) -> Result<Self> {
        ensure!(
            timeline.start < timeline.end && timeline.end <= MAX_TIMELINE_FRAMES,
            "Invalid render range"
        );
        let mut sources = Vec::with_capacity(timeline.clips.len());
        for clip in timeline.clips {
            let reader = WavInput::open(&clip.path)?;
            let info = reader.info();
            ensure!(
                info.sample_rate == timeline.sample_rate
                    && info.frames == clip.frames
                    && info.channels == clip.channels,
                "WAV metadata changed at {}",
                clip.path.display()
            );
            ensure!(
                clip.gain.is_finite()
                    && (0.0..=4.0).contains(&clip.gain)
                    && clip.start <= MAX_TIMELINE_FRAMES - clip.frames,
                "Invalid clip position or gain"
            );
            sources.push(Source { clip, reader });
        }
        Ok(Self {
            sources,
            rate: timeline.sample_rate,
            start: timeline.start,
            position: timeline.start,
            end: timeline.end,
        })
    }

    pub(crate) fn length(&self) -> Frame {
        self.end - self.start
    }

    pub(crate) fn read(&mut self, destination: &mut [[f32; 2]]) -> Result<usize> {
        let count = destination
            .len()
            .min(BLOCK)
            .min((self.end - self.position) as usize);
        let block_end = self.position + count as Frame;
        let mut mix = [[0.0_f64; 2]; BLOCK];
        let mut incoming = [[0.0_f32; 2]; BLOCK];
        for source in &mut self.sources {
            let clip = &source.clip;
            let start = clip.start.max(self.position);
            let end = (clip.start + clip.frames).min(block_end);
            if start >= end {
                continue;
            }
            let first = (start - self.position) as usize;
            let span = (end - start) as usize;
            source
                .reader
                .read_at(start - clip.start, &mut incoming[..span])
                .with_context(|| format!("Read media {}", clip.path.display()))?;
            for (mixed, frame) in mix[first..first + span].iter_mut().zip(&incoming) {
                mixed[0] += f64::from(finite_sample(frame[0])) * clip.gain;
                mixed[1] += f64::from(finite_sample(frame[1])) * clip.gain;
            }
        }
        for (output, sum) in destination[..count].iter_mut().zip(mix) {
            let limit = f64::from(f32::MAX);
            *output = [
                sum[0].clamp(-limit, limit) as f32,
                sum[1].clamp(-limit, limit) as f32,
            ];
        }
        self.position = block_end;
        Ok(count)
    }
}
