#![forbid(unsafe_code)]

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use uuid::Uuid;

pub type Frame = u64;
pub const SCHEMA_VERSION: u32 = 1;
// Leave header room in a classic RIFF file containing two float32 channels.
pub const MAX_TIMELINE_FRAMES: Frame = (u32::MAX as Frame - 128) / 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub schema_version: u32,
    pub id: Uuid,
    pub revision: u64,
    pub name: String,
    pub sample_rate: u32,
    pub assets: BTreeMap<Uuid, Asset>,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub frames: Frame,
    pub channels: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Uuid,
    pub name: String,
    pub gain_db: f32,
    pub muted: bool,
    pub clips: Vec<Clip>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Uuid,
    pub asset: Uuid,
    pub start: Frame,
}

impl Session {
    pub fn new(name: String, sample_rate: u32) -> Result<Self> {
        let session = Self {
            schema_version: SCHEMA_VERSION,
            id: Uuid::new_v4(),
            revision: 0,
            name,
            sample_rate,
            assets: BTreeMap::new(),
            tracks: Vec::new(),
        };
        session.validate()?;
        Ok(session)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version == SCHEMA_VERSION,
            "Unsupported project schema {}",
            self.schema_version
        );
        ensure!(
            (8_000..=192_000).contains(&self.sample_rate),
            "Invalid project sample rate"
        );
        valid_name(&self.name)?;
        for asset in self.assets.values() {
            valid_name(&asset.name)?;
            ensure!(
                (1..=2).contains(&asset.channels),
                "Invalid WAV channel count"
            );
            ensure!(
                (1..=MAX_TIMELINE_FRAMES).contains(&asset.frames),
                "Invalid WAV frame count"
            );
        }
        let mut ids = BTreeSet::new();
        for track in &self.tracks {
            ensure!(ids.insert(track.id), "Duplicate track or clip ID");
            valid_name(&track.name)?;
            ensure!(
                (-60.0..=12.0).contains(&track.gain_db),
                "Track gain is out of range"
            );
            for clip in &track.clips {
                ensure!(ids.insert(clip.id), "Duplicate track or clip ID");
                let asset = self
                    .assets
                    .get(&clip.asset)
                    .context("Clip references an unknown asset")?;
                ensure!(
                    clip.start <= MAX_TIMELINE_FRAMES - asset.frames,
                    "Clip exceeds the RIFF timeline limit"
                );
            }
        }
        Ok(())
    }

    pub fn end(&self) -> Frame {
        self.tracks
            .iter()
            .flat_map(|track| &track.clips)
            .map(|clip| clip.start + self.assets[&clip.asset].frames)
            .max()
            .unwrap_or_default()
    }

    pub fn insert_asset(
        &mut self,
        id: Uuid,
        asset: Asset,
        track: Option<Uuid>,
        start: Frame,
    ) -> Result<Uuid> {
        ensure!(
            !self.assets.contains_key(&id),
            "WAV is already in the project"
        );
        let clip = Clip {
            id: Uuid::new_v4(),
            asset: id,
            start,
        };
        let clip_id = clip.id;
        match track {
            Some(id) => self
                .tracks
                .iter_mut()
                .find(|track| track.id == id)
                .context("The selected track no longer exists")?
                .clips
                .push(clip),
            None => {
                let mut track = Track::new(asset.name.clone());
                track.clips.push(clip);
                self.tracks.push(track);
            }
        }
        self.assets.insert(id, asset);
        Ok(clip_id)
    }
}

impl Track {
    pub fn new(name: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            gain_db: 0.0,
            muted: false,
            clips: Vec::new(),
        }
    }
}

fn valid_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= 160
            && !name.chars().any(char::is_control),
        "Names must contain 1–160 characters and no control characters"
    );
    Ok(())
}
