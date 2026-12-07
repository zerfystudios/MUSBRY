use crate::{finite_sample, instrument::Voice};
use anyhow::{Context, Result, ensure};
use openlab_core::{
    DrumSource, Frame, Note, TrackKind, drum_pitch_ratio, drum_release_frames, stock_drum_frames,
};
use openlab_dsp::db_gain;
use openlab_project::{RenderDrum, WavInput};

pub(crate) struct Drum {
    samples: Vec<[f32; 2]>,
    speed: f64,
    levels: [f64; 2],
    fades: [f32; 2],
}

pub(crate) struct DrumHit {
    pub(crate) length: Frame,
    natural: Frame,
    speed: f64,
    sustain: Frame,
    fades: [Frame; 2],
}

impl Drum {
    pub(crate) fn load(render: RenderDrum, rate: u32) -> Result<Self> {
        let channel = render.channel;
        let mut samples = match channel.source {
            DrumSource::Stock(key) => {
                let (first, end) = channel.span(stock_drum_frames(key, rate));
                let voice = stock_voice(key, rate);
                (first..end)
                    .map(|frame| voice.sample(frame).map(|sample| sample as f32))
                    .collect()
            }
            DrumSource::Sample(_) => {
                let (path, info) = render.sample.context("Drum sample path is missing")?;
                let mut reader = WavInput::open(&path)?;
                ensure!(
                    reader.info() == info && info.sample_rate == rate,
                    "Drum sample metadata changed"
                );
                let (first, end) = channel.span(info.frames);
                let mut samples = vec![[0.; 2]; (end - first) as usize];
                reader.read_at(first, &mut samples)?;
                for frame in &mut samples {
                    *frame = frame.map(finite_sample);
                }
                samples
            }
        };
        if channel.reverse {
            samples.reverse();
        }
        let mut dc = [0.; 2];
        if channel.remove_dc {
            for frame in &samples {
                for i in 0..2 {
                    dc[i] += f64::from(frame[i]);
                }
            }
            dc = dc.map(|sum| sum / samples.len() as f64);
        }
        let peak = if channel.normalize {
            samples
                .iter()
                .flat_map(|frame| {
                    frame
                        .iter()
                        .zip(dc)
                        .map(|(&x, dc)| (f64::from(x) - dc).abs())
                })
                .fold(0., f64::max)
        } else {
            0.
        };
        let scale = if peak > 1e-10 { 0.97 / peak } else { 1. };
        let polarity = if channel.invert { -1. } else { 1. };
        let limit = f64::from(f32::MAX);
        for frame in &mut samples {
            for (value, dc) in frame.iter_mut().zip(dc) {
                *value = ((f64::from(*value) - dc) * scale * polarity).clamp(-limit, limit) as f32;
            }
            if channel.swap_stereo {
                frame.swap(0, 1);
            }
        }

        let speed = channel.speed();
        let gain = db_gain(f64::from(channel.gain_db));
        let pan = f64::from(channel.pan);
        let fades = [channel.fade_in, channel.fade_out];
        Ok(Self {
            samples,
            speed,
            levels: [gain * (1. - pan.max(0.)), gain * (1. + pan.min(0.))],
            fades,
        })
    }

    pub(crate) fn hit(&self, note: Note, rate: u32) -> DrumHit {
        let speed = self.speed * drum_pitch_ratio(note.drum_pitch);
        let natural = (self.samples.len() as f64 / speed).ceil() as Frame;
        let sustain = if note.drum_pitch.is_some() {
            note.frames.min(natural)
        } else {
            natural
        };
        let length = (sustain + drum_release_frames(rate)).min(natural);
        let fades = self
            .fades
            .map(|f| (f64::from(f) * natural as f64).round() as Frame);
        DrumHit {
            length,
            natural,
            speed,
            sustain,
            fades,
        }
    }

    pub(crate) fn sample(&self, offset: Frame, velocity: u8, hit: &DrumHit) -> [f64; 2] {
        let at = offset as f64 * hit.speed;
        let i = (at as usize).min(self.samples.len() - 1);
        let fraction = at.fract();
        let next = self.samples[(i + 1).min(self.samples.len() - 1)];
        let fade_in = if hit.fades[0] == 0 {
            1.
        } else {
            (offset as f64 / hit.fades[0] as f64).min(1.)
        };
        let fade_out = if hit.fades[1] == 0 {
            1.
        } else {
            ((hit.natural - 1 - offset) as f64 / hit.fades[1] as f64).min(1.)
        };
        let gate = if offset < hit.sustain || hit.length == hit.sustain {
            1.
        } else {
            (hit.length - 1 - offset) as f64 / (hit.length - hit.sustain) as f64
        };
        let level = gate * fade_in * fade_out * f64::from(velocity) / 127.;
        std::array::from_fn(|ch| {
            let a = f64::from(self.samples[i][ch]);
            let b = f64::from(next[ch]);
            (a + fraction * (b - a)) * self.levels[ch] * level
        })
    }
}

fn stock_voice(key: u8, rate: u32) -> Voice {
    Voice::new(
        Note {
            start: 0,
            frames: stock_drum_frames(key, rate),
            key,
            velocity: 127,
            drum_pitch: None,
        },
        TrackKind::Drums,
        rate,
    )
}

pub fn stock_drum_waveform(key: u8, rate: u32) -> [[f32; 2]; 96] {
    let voice = stock_voice(key, rate);
    let frames = stock_drum_frames(key, rate);
    std::array::from_fn(|bin| {
        let first = bin as Frame * frames / 96;
        let end = (bin as Frame + 1) * frames / 96;
        (first..end).step_by(8).fold([0_f32; 2], |[lo, hi], frame| {
            let sample = voice.sample(frame)[0] as f32;
            [lo.min(sample), hi.max(sample)]
        })
    })
}
