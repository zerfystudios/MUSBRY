use crate::{
    noise_floor::NoiseFloor,
    pitch::{pitch_source, write_rendered_asset},
};
use anyhow::{Result, ensure};
use nnnoiseless::DenoiseState;
use openlab_dsp::Resampler;
use openlab_project::RenderClip;
use std::path::Path;

const MODEL_RATE: u32 = 48_000;
const BLOCK: usize = DenoiseState::FRAME_SIZE;
const PCM_SCALE: f32 = 32768.;
// Keep some of the original phrasing when the model classes a breath or a
// quiet sung consonant as noise.
const DRY: f32 = 0.14;
const VOICED_DRY: f32 = 0.72;

/// Render only the selected WAV range. Timeline fades are applied later by
/// the mixer, and the result has the same channel layout and frame count.
pub fn render_denoise(
    clip: &RenderClip,
    rate: u32,
    path: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<()> {
    let mut input = pitch_source(clip, rate)?;
    let channels = input.info().channels;
    let mut floor = NoiseFloor::learn(&mut input, clip, rate, &cancelled)?;
    let converter = |from, to| (from != to).then(|| Resampler::new(from, to)).transpose();
    let mut to_model = converter(rate, MODEL_RATE)?;
    let mut from_model = converter(MODEL_RATE, rate)?;
    let mut denoiser = Suppressor::new(channels);
    let mut buffer = [[0.; 2]; 2048];
    write_rendered_asset(path, rate, channels, |output| {
        let mut written = 0;
        let mut last = [0.; 2];
        let mut write = |frame| {
            if written < clip.frames {
                output.write(frame)?;
                last = frame;
                written += 1;
            }
            Ok(())
        };
        {
            let mut write_block = |frames: &[[f32; 2]]| {
                if let Some(resampler) = &mut from_model {
                    resampler.process(frames, &mut write)
                } else {
                    frames.iter().copied().try_for_each(&mut write)
                }
            };
            let mut feed_sample = |frame| denoiser.push(frame, &mut write_block);
            let mut feed_native = |frames: &[[f32; 2]]| {
                if let Some(resampler) = &mut to_model {
                    resampler.process(frames, &mut feed_sample)
                } else {
                    frames.iter().copied().try_for_each(&mut feed_sample)
                }
            };
            let mut start = 0;
            while start < clip.frames {
                ensure!(!cancelled(), "Denoise cancelled");
                let count = (clip.frames - start).min(buffer.len() as u64) as usize;
                let frames = &mut buffer[..count];
                input.read_at(clip.source_start + start, frames)?;
                if let Some(filter) = &mut floor {
                    filter.process(frames, &mut feed_native)?;
                } else {
                    feed_native(frames)?;
                }
                start += count as u64;
            }
            if let Some(filter) = &mut floor {
                filter.finish(&mut feed_native)?;
            }
            if let Some(resampler) = &mut to_model {
                resampler.finish(&mut feed_sample)?;
            }
            denoiser.finish(&mut write_block)?;
        }
        if let Some(resampler) = &mut from_model {
            resampler.finish(write)?;
        }
        // Round-trip conversion can round the final frame count at high rates.
        for _ in written..clip.frames {
            output.write(last)?;
        }
        ensure!(!cancelled(), "Denoise cancelled");
        Ok(())
    })
}

struct Suppressor {
    models: Vec<Box<DenoiseState<'static>>>,
    next: [[f32; BLOCK]; 2],
    previous: [[f32; BLOCK]; 2],
    filled: usize,
    pending: usize,
    mix: [f32; 2],
}

impl Suppressor {
    fn new(channels: u16) -> Self {
        Self {
            models: (0..channels).map(|_| DenoiseState::new()).collect(),
            next: [[0.; BLOCK]; 2],
            previous: [[0.; BLOCK]; 2],
            filled: 0,
            pending: 0,
            mix: [DRY; 2],
        }
    }

    fn push(
        &mut self,
        frame: [f32; 2],
        emit: &mut impl FnMut(&[[f32; 2]]) -> Result<()>,
    ) -> Result<()> {
        for (ch, sample) in frame.into_iter().enumerate().take(self.models.len()) {
            let sample = if sample.is_finite() { sample } else { 0. };
            self.next[ch][self.filled] = sample.clamp(-1., 1. - 1. / PCM_SCALE) * PCM_SCALE;
        }
        self.filled += 1;
        if self.filled == BLOCK {
            self.process(BLOCK, emit)?;
        }
        Ok(())
    }

    fn finish(&mut self, emit: &mut impl FnMut(&[[f32; 2]]) -> Result<()>) -> Result<()> {
        if self.filled > 0 {
            self.process(self.filled, emit)?;
        }
        self.process(0, emit)
    }

    fn process(
        &mut self,
        count: usize,
        emit: &mut impl FnMut(&[[f32; 2]]) -> Result<()>,
    ) -> Result<()> {
        let mut cleaned = [[0.; 2]; BLOCK];
        let mut model_output = [0.; BLOCK];
        for (ch, model) in self.models.iter_mut().enumerate() {
            let probability = model.process_frame(&mut model_output, &self.next[ch]);
            let voice = ((probability - 0.2) / 0.65).clamp(0., 1.);
            let target = DRY + voice * voice * (VOICED_DRY - DRY);
            let previous_mix = self.mix[ch];
            self.mix[ch] = target;
            for (i, frame) in cleaned[..self.pending].iter_mut().enumerate() {
                // Crossfade model confidence changes within the aligned block.
                let dry = previous_mix + (target - previous_mix) * (i + 1) as f32 / BLOCK as f32;
                frame[ch] = (model_output[i] * (1. - dry) + self.previous[ch][i] * dry) / PCM_SCALE;
            }
        }
        // RNNoise's overlap-add output is one block behind its input.
        if self.pending > 0 {
            emit(&cleaned[..self.pending])?;
        }
        self.previous = self.next;
        self.next.fill([0.; BLOCK]);
        self.pending = count;
        self.filled = 0;
        Ok(())
    }
}
