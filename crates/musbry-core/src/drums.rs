use crate::{Asset, Frame, Note, Uuid, valid_name};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_DRUM_SAMPLE_SECONDS: u32 = 10;
pub const MAX_DRUM_SAMPLE_FRAMES: Frame = 8_388_608;
pub const DRUM_ROOT: u8 = 60;

pub fn drum_pitch_ratio(pitch: Option<u8>) -> f64 {
    2_f64.powf((f64::from(pitch.unwrap_or(DRUM_ROOT)) - f64::from(DRUM_ROOT)) / 12.)
}

pub fn drum_release_frames(rate: u32) -> Frame {
    Frame::from(rate / 200).max(1)
}

pub const STOCK_DRUMS: &[u8] = &[36, 39, 42, 38, 46, 37, 45];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum DrumSource {
    Stock(u8),
    Sample(Uuid),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrumChannel {
    pub key: u8,
    pub name: String,
    pub source: DrumSource,
    pub muted: bool,
    pub gain_db: f32,
    pub pan: f32,
    pub pitch: f32,
    pub start: f32,
    pub end: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub reverse: bool,
    pub normalize: bool,
    pub remove_dc: bool,
    pub invert: bool,
    pub swap_stereo: bool,
}

impl DrumChannel {
    pub fn stock(key: u8, voice: u8) -> Self {
        Self {
            key,
            name: stock_drum_name(voice),
            source: DrumSource::Stock(voice),
            muted: false,
            gain_db: 0.,
            pan: 0.,
            pitch: 0.,
            start: 0.,
            end: 1.,
            fade_in: 0.,
            fade_out: 0.,
            reverse: false,
            normalize: false,
            remove_dc: false,
            invert: false,
            swap_stereo: false,
        }
    }

    pub fn defaults(notes: &[Note]) -> Vec<Self> {
        let mut keys = [false; 128];
        let mut channels = Vec::new();
        for key in STOCK_DRUMS[..4]
            .iter()
            .copied()
            .chain(notes.iter().map(|n| n.key))
        {
            if !keys[usize::from(key)] {
                keys[usize::from(key)] = true;
                channels.push(Self::stock(key, key));
            }
        }
        channels
    }

    pub fn change_source(&mut self, source: DrumSource, name: String) {
        self.source = source;
        self.name = name;
        self.start = 0.;
        self.end = 1.;
    }

    pub fn span(&self, source_frames: Frame) -> (Frame, Frame) {
        let first = ((source_frames as f64 * f64::from(self.start)).floor() as Frame)
            .min(source_frames - 1);
        let end = ((source_frames as f64 * f64::from(self.end)).ceil() as Frame)
            .clamp(first + 1, source_frames);
        (first, end)
    }

    pub fn speed(&self) -> f64 {
        2_f64.powf(f64::from(self.pitch) / 12.)
    }

    pub fn duration(&self, frames: Frame) -> Frame {
        let (start, end) = self.span(frames);
        ((end - start) as f64 / self.speed()).ceil() as Frame
    }

    pub(crate) fn validate(&self, assets: &BTreeMap<Uuid, Asset>, rate: u32) -> Result<Frame> {
        valid_name(&self.name)?;
        ensure!(self.key < 128, "Invalid drum channel key");
        ensure!(
            (-60.0..=12.0).contains(&self.gain_db)
                && (-1.0..=1.0).contains(&self.pan)
                && (-24.0..=24.0).contains(&self.pitch),
            "Invalid drum channel gain, pan or pitch"
        );
        ensure!(
            (0.0..1.0).contains(&self.start)
                && (0.0..=1.0).contains(&self.end)
                && self.end > self.start
                && [self.fade_in, self.fade_out]
                    .into_iter()
                    .all(|v| (0.0..=1.0).contains(&v)),
            "Invalid drum sample trim or fade"
        );
        match self.source {
            DrumSource::Stock(key) => {
                ensure!(key < 128, "Invalid stock drum sound");
                Ok(0)
            }
            DrumSource::Sample(id) => {
                let asset = assets.get(&id).context("Drum sample is missing")?;
                ensure!(
                    asset.frames <= Frame::from(rate) * Frame::from(MAX_DRUM_SAMPLE_SECONDS),
                    "Drum samples can be up to {MAX_DRUM_SAMPLE_SECONDS} seconds"
                );
                Ok(asset.frames)
            }
        }
    }
}

pub fn stock_drum_name(key: u8) -> String {
    match key {
        35 | 36 => "Kick".into(),
        37 => "Rim".into(),
        38 | 40 => "Snare".into(),
        39 => "Clap".into(),
        42 | 44 => "Closed hat".into(),
        45 => "Low tom".into(),
        46 => "Open hat".into(),
        _ => format!("Drum {key}"),
    }
}

pub fn stock_drum_frames(key: u8, rate: u32) -> Frame {
    let ms = match key {
        35 | 36 | 46 => 360,
        38..=40 | 45 => 260,
        _ => 150,
    };
    Frame::from(rate) * ms / 1000
}
