#![forbid(unsafe_code)]

mod drums;
mod song;
pub use drums::{
    DRUM_ROOT, DrumChannel, DrumSource, MAX_DRUM_SAMPLE_FRAMES, MAX_DRUM_SAMPLE_SECONDS,
    STOCK_DRUMS, drum_pitch_ratio, drum_release_frames, stock_drum_frames, stock_drum_name,
};
pub use song::{SongSection, night_drive, song_sheet};

use anyhow::{Context, Result, ensure};
use openlab_dsp::Insert;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
pub use uuid::Uuid;

pub type Frame = u64;
pub const SCHEMA_VERSION: u32 = 8;
pub const DEFAULT_BPM: u32 = 120;
pub const NOTE_RELEASE_MS: u64 = 60;
// Leave header room in a classic RIFF file containing two float32 channels.
pub const MAX_TIMELINE_FRAMES: Frame = (u32::MAX as Frame - 128) / 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub schema_version: u32,
    pub id: Uuid,
    pub revision: u64,
    pub name: String,
    pub sample_rate: u32,
    #[serde(default = "default_bpm")]
    pub tempo_bpm: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<MusicalKey>,
    #[serde(default)]
    pub first_wav_import_done: bool,
    pub assets: BTreeMap<Uuid, Asset>,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub sections: Vec<SongSection>,
}

fn default_bpm() -> u32 {
    DEFAULT_BPM
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyMode {
    Major,
    Minor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicalKey {
    pub root: u8,
    pub mode: KeyMode,
}

impl MusicalKey {
    pub fn label(self) -> String {
        const NOTES: [&str; 12] = [
            "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
        ];
        let mode = match self.mode {
            KeyMode::Major => "major",
            KeyMode::Minor => "minor",
        };
        format!("{} {mode}", NOTES[usize::from(self.root % 12)])
    }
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
    #[serde(default)]
    pub kind: TrackKind,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub output: Option<Uuid>,
    #[serde(default)]
    pub gain_points: Vec<GainPoint>,
    #[serde(default)]
    pub inserts: Vec<Insert>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rack_name: Option<String>,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drum_channels: Option<Vec<DrumChannel>>,
    #[serde(default)]
    pub frozen: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    #[default]
    Audio,
    Bus,
    Synth,
    Drums,
}

impl TrackKind {
    pub fn has_notes(self) -> bool {
        matches!(self, Self::Synth | Self::Drums)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub start: Frame,
    pub frames: Frame,
    pub key: u8,
    pub velocity: u8,
    /// Drum piano rolls use a separate pitch, while key still addresses the sound channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drum_pitch: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GainPoint {
    pub frame: Frame,
    pub db: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Uuid,
    pub asset: Uuid,
    pub start: Frame,
    #[serde(default)]
    pub source_start: Frame,
    #[serde(default)]
    pub length: Option<Frame>,
    #[serde(default)]
    pub fade_in: Frame,
    #[serde(default)]
    pub fade_out: Frame,
    #[serde(default)]
    pub take: Option<Take>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processed: Option<ProcessedSource>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProcessedSource {
    pub asset: Uuid,
    pub source_start: Frame,
    pub bypass: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub group: Uuid,
    pub active: bool,
}

impl Clip {
    pub fn frames(&self, asset: &Asset) -> Frame {
        self.length
            .unwrap_or_else(|| asset.frames.saturating_sub(self.source_start))
    }

    pub fn playback_source(&self) -> (Uuid, Frame) {
        self.processed
            .filter(|p| !p.bypass)
            .map_or((self.asset, self.source_start), |p| {
                (p.asset, p.source_start)
            })
    }

    pub fn audible(&self) -> bool {
        self.take.is_none_or(|take| take.active)
    }
}

impl Session {
    pub fn new(name: String, sample_rate: u32) -> Result<Self> {
        let session = Self {
            schema_version: SCHEMA_VERSION,
            id: Uuid::new_v4(),
            revision: 0,
            name,
            sample_rate,
            tempo_bpm: DEFAULT_BPM,
            key: None,
            first_wav_import_done: false,
            assets: BTreeMap::new(),
            tracks: Vec::new(),
            sections: Vec::new(),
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
        ensure!(
            (40..=240).contains(&self.tempo_bpm),
            "Project BPM is out of range"
        );
        ensure!(
            self.key.is_none_or(|key| key.root < 12),
            "Invalid project key"
        );
        valid_name(&self.name)?;
        ensure!(self.sections.len() <= 256, "At most 256 song sections");
        ensure!(
            self.sections.windows(2).all(|s| s[0].frame < s[1].frame),
            "Give each section a distinct timestamp in timeline order"
        );
        for section in &self.sections {
            section.validate()?;
        }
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
        let mut drum_frames = 0;
        for track in &self.tracks {
            ensure!(ids.insert(track.id), "Duplicate track or clip ID");
            valid_name(&track.name)?;
            if let Some(name) = &track.rack_name {
                valid_name(name)?;
            }
            ensure!(
                (-60.0..=12.0).contains(&track.gain_db),
                "Track gain is out of range"
            );
            ensure!(
                (-1.0..=1.0).contains(&track.pan),
                "Track pan is out of range"
            );
            ensure!(
                track.kind == TrackKind::Audio || track.clips.is_empty(),
                "Only audio tracks can contain WAV clips"
            );
            ensure!(
                track.kind.has_notes() || track.notes.is_empty(),
                "Notes require a synth or drum track"
            );
            if let Some(channels) = &track.drum_channels {
                ensure!(
                    track.kind == TrackKind::Drums,
                    "Drum channels need a drum track"
                );
                let mut keys = BTreeSet::new();
                for channel in channels {
                    drum_frames += channel.validate(&self.assets, self.sample_rate)?;
                    ensure!(keys.insert(channel.key), "Duplicate drum channel key");
                }
                ensure!(
                    track.notes.iter().all(|note| keys.contains(&note.key)),
                    "Drum note references a removed channel"
                );
                ensure!(
                    drum_frames <= MAX_DRUM_SAMPLE_FRAMES,
                    "The project drum sample cache limit is 64 MiB"
                );
            }
            if let Some(id) = track.frozen {
                ensure!(
                    track.kind != TrackKind::Bus
                        && self
                            .assets
                            .get(&id)
                            .is_some_and(|asset| asset.channels == 2),
                    "Frozen track is missing its stereo render"
                );
            }
            for insert in &track.inserts {
                insert.settings.validate()?;
            }
            ensure!(
                track
                    .gain_points
                    .windows(2)
                    .all(|p| p[0].frame < p[1].frame),
                "Automation points must be ordered and unique"
            );
            for point in &track.gain_points {
                ensure!(
                    point.frame <= MAX_TIMELINE_FRAMES && (-60.0..=12.0).contains(&point.db),
                    "Invalid gain automation point"
                );
            }
            let note_limit = MAX_TIMELINE_FRAMES - release_frames(self.sample_rate);
            for note in &track.notes {
                ensure!(
                    (1..=note_limit).contains(&note.frames)
                        && note.start <= note_limit - note.frames
                        && note.key < 128
                        && (1..=127).contains(&note.velocity)
                        && note.drum_pitch.is_none_or(|pitch| pitch < 128
                            && track.kind == TrackKind::Drums
                            && track.drum_channels.is_some()),
                    "Invalid MIDI note"
                );
            }
            let mut takes = BTreeMap::new();
            for clip in &track.clips {
                ensure!(ids.insert(clip.id), "Duplicate track or clip ID");
                let asset = self
                    .assets
                    .get(&clip.asset)
                    .context("Clip references an unknown asset")?;
                let frames = clip.frames(asset);
                ensure!(
                    (1..=asset.frames).contains(&frames)
                        && clip.source_start <= asset.frames - frames,
                    "Clip exceeds its source WAV"
                );
                ensure!(
                    clip.start <= MAX_TIMELINE_FRAMES - frames,
                    "Clip exceeds the RIFF timeline limit"
                );
                ensure!(
                    clip.fade_in <= frames && clip.fade_out <= frames,
                    "Clip fade exceeds its length"
                );
                if let Some(p) = clip.processed {
                    let render = self
                        .assets
                        .get(&p.asset)
                        .context("Missing processed audio")?;
                    ensure!(
                        p.asset != clip.asset
                            && frames <= render.frames
                            && p.source_start <= render.frames - frames,
                        "Processed audio range is invalid"
                    );
                }
                if let Some(take) = clip.take {
                    *takes.entry(take.group).or_insert(0) += usize::from(take.active);
                }
            }
            ensure!(
                takes.values().all(|&active| active == 1),
                "Each take group needs one active take"
            );
        }
        self.render_order()?;
        Ok(())
    }

    pub fn upgrade(&mut self) -> Result<()> {
        if matches!(self.schema_version, 1..=7) {
            self.first_wav_import_done |= !self.assets.is_empty();
            self.schema_version = SCHEMA_VERSION;
        }
        self.validate()
    }

    pub fn end(&self) -> Frame {
        self.tracks
            .iter()
            .map(|track| self.track_end(track))
            .max()
            .unwrap_or_default()
    }

    pub fn track_end(&self, track: &Track) -> Frame {
        if let Some(id) = track.frozen {
            return self.assets[&id].frames;
        }
        let mut drum_lengths = [0; 128];
        if let Some(channels) = &track.drum_channels {
            for channel in channels.iter().filter(|channel| !channel.muted) {
                let frames = match channel.source {
                    DrumSource::Stock(key) => stock_drum_frames(key, self.sample_rate),
                    DrumSource::Sample(id) => self.assets[&id].frames,
                };
                drum_lengths[usize::from(channel.key)] = channel.duration(frames);
            }
        }
        track
            .clips
            .iter()
            .filter(|clip| clip.audible())
            .map(|clip| clip.start + clip.frames(&self.assets[&clip.asset]))
            .chain(track.notes.iter().map(|note| {
                let duration = if note.drum_pitch.is_some() {
                    note.frames + drum_release_frames(self.sample_rate)
                } else {
                    (note.frames + release_frames(self.sample_rate))
                        .max(drum_lengths[usize::from(note.key)])
                };
                (note.start + duration).min(MAX_TIMELINE_FRAMES)
            }))
            .max()
            .unwrap_or_default()
    }

    /// Return leaf-to-master processing order and the destination slot for every original track.
    pub fn render_order(&self) -> Result<(Vec<usize>, Vec<Option<usize>>)> {
        let slots: BTreeMap<_, _> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, track)| (track.id, i))
            .collect();
        ensure!(slots.len() == self.tracks.len(), "Duplicate track ID");
        let mut waiting = vec![0; self.tracks.len()];
        let mut outputs = Vec::with_capacity(self.tracks.len());
        for track in &self.tracks {
            let parent = if let Some(id) = track.output {
                let &parent = slots.get(&id).context("Track output bus is missing")?;
                ensure!(
                    self.tracks[parent].kind == TrackKind::Bus,
                    "Track outputs must target a bus"
                );
                waiting[parent] += 1;
                Some(parent)
            } else {
                None
            };
            outputs.push(parent);
        }
        let mut leaves: VecDeque<_> = waiting
            .iter()
            .enumerate()
            .filter_map(|(i, &count)| (count == 0).then_some(i))
            .collect();
        let mut order = Vec::with_capacity(waiting.len());
        while let Some(index) = leaves.pop_front() {
            order.push(index);
            if let Some(parent) = outputs[index] {
                waiting[parent] -= 1;
                if waiting[parent] == 0 {
                    leaves.push_back(parent);
                }
            }
        }
        ensure!(
            order.len() == self.tracks.len(),
            "Bus routing would create feedback"
        );
        Ok((order, outputs))
    }

    pub fn split(&mut self, clip_id: Uuid, at: Frame) -> Result<Uuid> {
        let track = self
            .tracks
            .iter_mut()
            .find(|track| track.clips.iter().any(|clip| clip.id == clip_id))
            .context("Clip is missing")?;
        let index = track
            .clips
            .iter()
            .position(|clip| clip.id == clip_id)
            .unwrap();
        let clip = &mut track.clips[index];
        ensure!(clip.take.is_none(), "Keep the active take before splitting");
        let length = clip.frames(&self.assets[&clip.asset]);
        ensure!(
            at > clip.start && at < clip.start + length,
            "Place the playhead inside the clip"
        );
        let left = at - clip.start;
        let right = length - left;
        let id = Uuid::new_v4();
        let other = Clip {
            id,
            start: at,
            source_start: clip.source_start + left,
            length: Some(right),
            fade_in: 0,
            fade_out: clip.fade_out.min(right),
            take: None,
            asset: clip.asset,
            processed: clip.processed.map(|mut p| {
                p.source_start += left;
                p
            }),
        };
        clip.length = Some(left);
        clip.fade_in = clip.fade_in.min(left);
        clip.fade_out = 0;
        track.clips.insert(index + 1, other);
        Ok(id)
    }

    pub fn trim(&mut self, clip_id: Uuid, at: Frame, trim_start: bool) -> Result<()> {
        let clip = self
            .tracks
            .iter_mut()
            .flat_map(|track| &mut track.clips)
            .find(|clip| clip.id == clip_id)
            .context("Clip is missing")?;
        let before = clip.frames(&self.assets[&clip.asset]);
        ensure!(
            at > clip.start && at < clip.start + before,
            "Place the playhead inside the clip"
        );
        let offset = at - clip.start;
        let length = if trim_start {
            clip.source_start += offset;
            if let Some(p) = &mut clip.processed {
                p.source_start += offset;
            }
            clip.start = at;
            before - offset
        } else {
            offset
        };
        clip.length = Some(length);
        clip.fade_in = clip.fade_in.min(length);
        clip.fade_out = clip.fade_out.min(length);
        Ok(())
    }

    pub fn select_take(&mut self, id: Uuid, clip: Uuid) -> Result<()> {
        let track = self
            .tracks
            .iter_mut()
            .find(|track| track.id == id)
            .context("Track is missing")?;
        let group = track
            .clips
            .iter()
            .find(|item| item.id == clip)
            .and_then(|item| item.take)
            .context("Take is missing")?
            .group;
        for item in &mut track.clips {
            if let Some(take) = &mut item.take
                && take.group == group
            {
                take.active = item.id == clip;
            }
        }
        Ok(())
    }

    /// Keep the selected take in the arrangement and retain other source WAVs in the asset catalog.
    pub fn keep_take(&mut self, id: Uuid, clip: Uuid) -> Result<()> {
        let track = self
            .tracks
            .iter_mut()
            .find(|track| track.id == id)
            .context("Track is missing")?;
        let group = track
            .clips
            .iter()
            .find(|item| item.id == clip && item.audible())
            .and_then(|item| item.take)
            .context("Select the active take first")?
            .group;
        track
            .clips
            .retain(|item| item.id == clip || item.take.is_none_or(|take| take.group != group));
        track
            .clips
            .iter_mut()
            .find(|item| item.id == clip)
            .unwrap()
            .take = None;
        Ok(())
    }

    /// Insert a copy below the selected track, sharing immutable project media.
    pub fn paste_track(&mut self, mut track: Track, below: Option<Uuid>) -> Uuid {
        let slot = below
            .and_then(|id| self.tracks.iter().position(|track| track.id == id))
            .map_or(self.tracks.len(), |index| index + 1);
        track.id = Uuid::new_v4();
        let stem: String = track.name.chars().take(155).collect();
        track.name = format!("{} copy", stem.trim_end());
        track.output = track
            .output
            .filter(|id| self.tracks.iter().any(|bus| bus.id == *id));
        let mut groups = BTreeMap::new();
        for clip in &mut track.clips {
            clip.id = Uuid::new_v4();
            if let Some(take) = &mut clip.take {
                take.group = *groups.entry(take.group).or_insert_with(Uuid::new_v4);
            }
        }
        let id = track.id;
        self.tracks.insert(slot, track);
        id
    }

    pub fn duplicate_track(&mut self, id: Uuid) -> Result<Uuid> {
        let track = self
            .tracks
            .iter()
            .find(|track| track.id == id)
            .context("Track is missing")?
            .clone();
        Ok(self.paste_track(track, Some(id)))
    }

    /// Paste an independent region that shares the project's immutable audio.
    pub fn paste_clip(&mut self, source: &Clip, destination: Uuid, start: Frame) -> Result<Uuid> {
        let track = self
            .tracks
            .iter_mut()
            .find(|track| track.id == destination)
            .context("Destination track is missing")?;
        ensure!(track.accepts_audio(), "Choose an unfrozen audio track");
        let asset = self
            .assets
            .get(&source.asset)
            .context("Copied source audio is unavailable")?;
        let frames = source.frames(asset);
        ensure!(
            start
                .checked_add(frames)
                .is_some_and(|end| end <= MAX_TIMELINE_FRAMES),
            "Clip exceeds the RIFF timeline limit"
        );
        let id = Uuid::new_v4();
        track.clips.push(Clip {
            id,
            start,
            take: None,
            ..source.clone()
        });
        Ok(id)
    }

    /// Move a track to a gap between rows without changing its routing or timeline positions.
    pub fn reorder_track(&mut self, id: Uuid, slot: usize) -> Result<()> {
        ensure!(
            slot <= self.tracks.len(),
            "Invalid destination track position"
        );
        let source = self
            .tracks
            .iter()
            .position(|track| track.id == id)
            .context("Track is missing")?;
        let destination = slot - usize::from(slot > source);
        if source != destination {
            let track = self.tracks.remove(source);
            self.tracks.insert(destination, track);
        }
        Ok(())
    }

    /// Find consecutive repeat positions, using the edited clip length as the interval.
    pub fn repeat_positions(&self, track: &Track, source: &Clip, through: Frame) -> Vec<Frame> {
        if !track.accepts_audio() || !source.audible() {
            return Vec::new();
        }
        let length = source.frames(&self.assets[&source.asset]);
        let steps = (through
            .min(MAX_TIMELINE_FRAMES - length)
            .saturating_sub(source.start)
            / length)
            .min(512);
        let first = source.start + length;
        let mut available = steps as usize;
        let mut filled = [false; 512];
        for clip in track.clips.iter().filter(|clip| clip.audible()) {
            let clip_end = clip.start + clip.frames(&self.assets[&clip.asset]);
            if clip_end <= first {
                continue;
            }
            let slot = (clip.start.saturating_sub(first) / length) as usize;
            if slot >= available {
                continue;
            }
            let at = first + slot as Frame * length;
            if clip.start == at
                && clip.asset == source.asset
                && clip.source_start == source.source_start
                && clip_end == at + length
                && clip.fade_in == source.fade_in
                && clip.fade_out == source.fade_out
                && clip.processed == source.processed
            {
                filled[slot] = true;
            } else {
                available = slot;
            }
        }
        filled[..available]
            .iter()
            .enumerate()
            .filter_map(|(slot, &filled)| (!filled).then_some(first + slot as Frame * length))
            .collect()
    }

    pub fn paint_repeats(&mut self, id: Uuid, through: Frame) -> Result<()> {
        let (index, track, clip) = self
            .tracks
            .iter()
            .enumerate()
            .find_map(|(index, track)| {
                track
                    .clips
                    .iter()
                    .find(|clip| clip.id == id)
                    .map(|clip| (index, track, clip))
            })
            .context("Clip is missing")?;
        let positions = self.repeat_positions(track, clip, through);
        let source = clip.clone();
        self.tracks[index]
            .clips
            .extend(positions.into_iter().map(|start| Clip {
                id: Uuid::new_v4(),
                start,
                take: None,
                ..source.clone()
            }));
        Ok(())
    }

    pub fn remove_track(&mut self, id: Uuid) -> Result<()> {
        let index = self
            .tracks
            .iter()
            .position(|track| track.id == id)
            .context("Track is missing")?;
        let removed = self.tracks.remove(index);
        for track in &mut self.tracks {
            if track.output == Some(id) {
                track.output = removed.output;
            }
        }
        Ok(())
    }

    pub fn move_clip(&mut self, id: Uuid, destination: Uuid, start: Frame) -> Result<()> {
        let (source, index) = self
            .tracks
            .iter()
            .enumerate()
            .find_map(|(source, track)| {
                track
                    .clips
                    .iter()
                    .position(|clip| clip.id == id)
                    .map(|index| (source, index))
            })
            .context("Clip is missing")?;
        let target = self
            .tracks
            .iter()
            .position(|track| track.id == destination)
            .context("Destination track is missing")?;
        ensure!(
            self.tracks[source].frozen.is_none() && self.tracks[target].accepts_audio(),
            "Choose an unfrozen audio track"
        );

        let clip = &self.tracks[source].clips[index];
        ensure!(
            start <= MAX_TIMELINE_FRAMES - clip.frames(&self.assets[&clip.asset]),
            "Clip exceeds the RIFF timeline limit"
        );
        if source == target {
            self.tracks[source].clips[index].start = start;
            return Ok(());
        }

        // Move the take group together so alternate takes remain available at the new track.
        let group = clip.take.map(|take| take.group);
        let offset = start as i64 - clip.start as i64;
        let belongs = |item: &Clip| {
            item.id == id
                || group.is_some_and(|group| item.take.is_some_and(|take| take.group == group))
        };
        let mut members = Vec::new();
        for member in self.tracks[source]
            .clips
            .iter()
            .filter(|item| belongs(item))
        {
            let position = member
                .start
                .checked_add_signed(offset)
                .filter(|&position| {
                    position <= MAX_TIMELINE_FRAMES - member.frames(&self.assets[&member.asset])
                })
                .context("An alternate take falls outside the timeline at that position")?;
            let mut member = member.clone();
            member.start = position;
            members.push(member);
        }
        self.tracks[source].clips.retain(|item| !belongs(item));
        self.tracks[target].clips.extend(members);
        Ok(())
    }

    pub fn remove_clip(&mut self, id: Uuid) -> Result<()> {
        for track in &mut self.tracks {
            if let Some(i) = track.clips.iter().position(|clip| clip.id == id) {
                let removed = track.clips.remove(i);
                if let Some(take) = removed.take.filter(|take| take.active)
                    && let Some(other) = track
                        .clips
                        .iter_mut()
                        .filter_map(|clip| clip.take.as_mut())
                        .find(|item| item.group == take.group)
                {
                    other.active = true;
                }
                return Ok(());
            }
        }
        anyhow::bail!("Clip is missing")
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
        let mut clip = Clip {
            id: Uuid::new_v4(),
            asset: id,
            start,
            source_start: 0,
            length: None,
            fade_in: 0,
            fade_out: 0,
            take: None,
            processed: None,
        };
        let clip_id = clip.id;
        match track {
            Some(id) => {
                let track = self
                    .tracks
                    .iter_mut()
                    .find(|track| track.id == id)
                    .context("The selected track no longer exists")?;
                ensure!(
                    track.accepts_audio(),
                    "Choose an unfrozen audio track for recording"
                );
                if let Some(index) = track.clips.iter().position(|item| item.start == start) {
                    let group = if let Some(take) = track.clips[index].take {
                        take.group
                    } else {
                        let group = Uuid::new_v4();
                        track.clips[index].take = Some(Take {
                            group,
                            active: false,
                        });
                        group
                    };
                    for item in &mut track.clips {
                        if let Some(take) = &mut item.take
                            && take.group == group
                        {
                            take.active = false;
                        }
                    }
                    clip.take = Some(Take {
                        group,
                        active: true,
                    });
                }
                track.clips.push(clip);
            }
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
    pub fn drum_channels(&self) -> std::borrow::Cow<'_, [DrumChannel]> {
        self.drum_channels.as_deref().map_or_else(
            || std::borrow::Cow::Owned(DrumChannel::defaults(&self.notes)),
            std::borrow::Cow::Borrowed,
        )
    }

    pub fn edit_drum_channels(&mut self) -> &mut Vec<DrumChannel> {
        self.drum_channels
            .get_or_insert_with(|| DrumChannel::defaults(&self.notes))
    }

    pub fn free_drum_key(&self) -> Option<u8> {
        let channels = self.drum_channels();
        (36..128)
            .chain(0..36)
            .find(|key| channels.iter().all(|channel| channel.key != *key))
    }

    pub fn accepts_audio(&self) -> bool {
        self.kind == TrackKind::Audio && self.frozen.is_none()
    }

    pub fn new(name: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            gain_db: 0.0,
            muted: false,
            clips: Vec::new(),
            kind: TrackKind::Audio,
            pan: 0.0,
            solo: false,
            output: None,
            gain_points: Vec::new(),
            inserts: Vec::new(),
            rack_name: None,
            notes: Vec::new(),
            drum_channels: None,
            frozen: None,
        }
    }
}

pub fn release_frames(rate: u32) -> Frame {
    Frame::from(rate) * NOTE_RELEASE_MS / 1000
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
