use crate::{WavInfo, WavInput};
use anyhow::{Context, Result, ensure};
use openlab_core::{
    Asset, Clip, DrumChannel, DrumSource, Frame, GainPoint, MAX_DRUM_SAMPLE_SECONDS,
    MAX_TIMELINE_FRAMES, MediaSlice, MusicalKey, Note, Session, Track, TrackKind, Uuid,
    stock_drum_frames,
};
use openlab_dsp::{Insert, Resampler, resampled_frames};
use std::{
    collections::{HashSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const MANIFEST: &str = "Project.musbry";
const LEGACY_MANIFEST: &str = "Project.openlab";
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_HISTORY_BYTES: usize = 16 * 1024 * 1024;
const MAX_HISTORY_STEPS: usize = 32;

pub struct Project {
    root: PathBuf,
    manifest: &'static str,
    session: Session,
    saved_revision: Option<u64>,
    undo: VecDeque<Vec<u8>>,
    redo: VecDeque<Vec<u8>>,
    _lock: File,
}

pub struct OpenedProject {
    pub project: Project,
    pub recovered: bool,
}

#[derive(Clone)]
pub struct Timeline {
    pub sample_rate: u32,
    pub start: Frame,
    pub end: Frame,
    pub tracks: Vec<RenderTrack>,
}

#[derive(Clone)]
pub struct RenderTrack {
    pub kind: TrackKind,
    pub clips: Vec<RenderClip>,
    pub notes: Vec<Note>,
    pub drums: Option<Vec<RenderDrum>>,
    pub inserts: Vec<Insert>,
    pub gain_db: f32,
    pub pan: f32,
    pub gain_points: Vec<GainPoint>,
    pub output: Option<usize>,
    pub end: Frame,
}

#[derive(Clone, PartialEq)]
pub struct RenderDrum {
    pub channel: DrumChannel,
    pub sample: Option<(PathBuf, WavInfo)>,
}

#[derive(Clone, PartialEq)]
pub struct RenderClip {
    pub path: PathBuf,
    pub start: Frame,
    pub frames: Frame,
    pub source_start: Frame,
    pub source_frames: Frame,
    pub fade_in: Frame,
    pub fade_out: Frame,
    pub channels: u16,
}

pub struct LiveTimeline {
    pub timeline: Timeline,
    pub audible: Vec<bool>,
}

pub struct AssetTarget {
    pub id: Uuid,
    pub path: PathBuf,
    sample_rate: u32,
}

impl Project {
    pub const EXTENSION: &str = "musbry";
    pub const LEGACY_EXTENSION: &str = "openlab";

    pub fn create(root: &Path, name: String, sample_rate: u32) -> Result<Self> {
        let session = Session::new(name, sample_rate)?;
        let manifest = if root
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(Self::LEGACY_EXTENSION))
        {
            LEGACY_MANIFEST
        } else {
            MANIFEST
        };
        fs::create_dir(root)
            .with_context(|| format!("Create a new project folder at {}", root.display()))?;
        let root = root.canonicalize()?;
        let lock = project_lock(&root)?;
        for name in ["Media", "Peaks", "Presets", "Renders", "Recovery"] {
            fs::create_dir(root.join(name))?;
        }
        let mut project = Self {
            root,
            manifest,
            session,
            saved_revision: None,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            _lock: lock,
        };
        project.save()?;
        Ok(project)
    }

    /// The manifest is the entry point. A newer valid autosave is opened in memory for review.
    pub fn open(manifest: &Path) -> Result<OpenedProject> {
        let directory = manifest
            .parent()
            .context("Project manifest has no parent")?;
        let manifest = Self::manifest_name(manifest)
            .context("Select Project.musbry or Project.openlab inside the project folder")?;
        let root = if directory.as_os_str().is_empty() {
            Path::new(".")
        } else {
            directory
        }
        .canonicalize()?;
        let lock = project_lock(&root)?;
        safe_entry(&root.join("Media"), true)?;
        safe_entry(&root.join("Recovery"), true)?;
        let primary = read_manifest(&root.join(manifest));
        let recovery = read_manifest(&Self::autosave_path(&root, manifest));
        let (session, saved_revision, recovered) = match (primary, recovery) {
            (Ok(saved), Ok(recovery))
                if recovery.id == saved.id && recovery.revision > saved.revision =>
            {
                (recovery, Some(saved.revision), true)
            }
            (Ok(saved), _) => {
                let revision = saved.revision;
                (saved, Some(revision), false)
            }
            (Err(_), Ok(recovery)) => (recovery, None, true),
            (Err(primary), Err(recovery)) => {
                return Err(primary.context(format!(
                    "No usable project snapshot. Autosave: {recovery:#}"
                )));
            }
        };
        Ok(OpenedProject {
            project: Self {
                root,
                manifest,
                session,
                saved_revision,
                undo: VecDeque::new(),
                redo: VecDeque::new(),
                _lock: lock,
            },
            recovered,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn is_manifest_path(path: &Path) -> bool {
        Self::manifest_name(path).is_some()
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join(self.manifest)
    }

    fn manifest_name(path: &Path) -> Option<&'static str> {
        let filename = path.file_name()?;
        [MANIFEST, LEGACY_MANIFEST]
            .into_iter()
            .find(|name| filename.eq_ignore_ascii_case(name))
    }

    fn autosave_path(root: &Path, manifest: &str) -> PathBuf {
        root.join("Recovery")
            .join("Autosave")
            .with_extension(Path::new(manifest).extension().expect("Manifest extension"))
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_revision != Some(self.session.revision)
    }

    pub fn save(&mut self) -> Result<()> {
        write_manifest(&self.manifest_path(), &self.session)?;
        self.saved_revision = Some(self.session.revision);
        Ok(())
    }

    /// Validate and durably snapshot before publishing a new revision to the UI.
    pub fn edit<T>(&mut self, apply: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let mut next = self.session.clone();
        let result = apply(&mut next)?;
        if next == self.session {
            return Ok(result);
        }
        let previous = serde_json::to_vec(&self.session)?;
        self.commit_edit(next)?;
        push_history(&mut self.undo, previous);
        self.redo.clear();
        Ok(result)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn step_history(&mut self, undo: bool) -> Result<()> {
        let stack = if undo { &self.undo } else { &self.redo };
        let Some(snapshot) = stack.back() else {
            return Ok(());
        };
        let mut next: Session = serde_json::from_slice(snapshot)?;
        // The asset catalog owns files even when the edit that attached them is undone.
        next.assets.extend(self.session.assets.clone());
        let previous = serde_json::to_vec(&self.session)?;
        self.commit_edit(next)?;
        let (source, target) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        source.pop_back();
        push_history(target, previous);
        Ok(())
    }

    fn commit_edit(&mut self, mut next: Session) -> Result<()> {
        next.revision = self
            .session
            .revision
            .checked_add(1)
            .context("Project revision overflow")?;
        write_manifest(&Self::autosave_path(&self.root, self.manifest), &next)?;
        self.session = next;
        Ok(())
    }

    pub fn peak_source(&self, id: Uuid) -> Option<crate::PeakSource> {
        self.session
            .assets
            .contains_key(&id)
            .then(|| crate::PeakSource {
                root: self.root.clone(),
                id,
            })
    }

    pub fn next_asset(&self) -> Result<AssetTarget> {
        self.asset_target(Uuid::new_v4())
    }

    fn asset_target(&self, id: Uuid) -> Result<AssetTarget> {
        let directory = self.root.join("Media");
        safe_entry(&directory, true)?;
        Ok(AssetTarget {
            id,
            path: directory.join(format!("{id}.wav")),
            sample_rate: self.session.sample_rate,
        })
    }

    pub fn attach(
        &mut self,
        id: Uuid,
        name: String,
        track: Option<Uuid>,
        start: Frame,
    ) -> Result<Uuid> {
        let asset = self.audio_asset(id, name)?;
        self.edit(|session| session.insert_asset(id, asset, track, start))
    }

    /// Attach imported audio and adopt the first file's measurements in the same undo step.
    pub fn attach_import(
        &mut self,
        id: Uuid,
        name: String,
        start: Frame,
        tempo: Option<u32>,
        key: Option<MusicalKey>,
    ) -> Result<Uuid> {
        let asset = self.audio_asset(id, name)?;
        self.edit(|session| {
            let clip = session.insert_asset(id, asset, None, start)?;
            if !session.first_wav_import_done {
                session.first_wav_import_done = true;
                if let Some(tempo) = tempo {
                    session.tempo_bpm = tempo;
                }
                if let Some(key) = key {
                    session.key = Some(key);
                }
            }
            Ok(clip)
        })
    }

    fn audio_asset(&self, id: Uuid, name: String) -> Result<Asset> {
        let info = self.asset_target(id)?.inspect()?;
        let name: String = name.chars().filter(|c| !c.is_control()).take(160).collect();
        let name = if name.trim().is_empty() {
            "Audio".to_owned()
        } else {
            name
        };
        Ok(Asset {
            name,
            channels: info.channels,
            frames: info.frames,
        })
    }

    pub fn recovery_takes(&self) -> Result<Vec<Uuid>> {
        let media = self.root.join("Media");
        safe_entry(&media, true)?;
        let mut candidates = Vec::new();
        for entry in fs::read_dir(media)? {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "wav") {
                continue;
            }
            let Some(id) = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| Uuid::parse_str(stem).ok())
            else {
                continue;
            };
            if !self.session.assets.contains_key(&id) && self.asset_target(id)?.inspect().is_ok() {
                candidates.push(id);
            }
        }
        candidates.sort_unstable();
        Ok(candidates)
    }

    pub fn freeze_timeline(&self, id: Uuid) -> Result<Timeline> {
        let track = self
            .session
            .tracks
            .iter()
            .find(|track| track.id == id)
            .context("Track is missing")?;
        ensure!(
            track.frozen.is_none() && track.kind != TrackKind::Bus,
            "Choose an unfrozen source track"
        );
        let mut lane = self.render_track(track, None)?;
        ensure!(lane.end > 0, "There is no material to freeze");
        lane.pan = 0.0;
        lane.gain_db = 0.0;
        lane.gain_points.clear();
        Ok(Timeline {
            sample_rate: self.session.sample_rate,
            start: 0,
            end: lane.end,
            tracks: vec![lane],
        })
    }

    pub fn complete_freeze(&mut self, track: Uuid, id: Uuid) -> Result<()> {
        let info = self.asset_target(id)?.inspect()?;
        ensure!(info.channels == 2, "Frozen audio must be stereo");
        self.edit(|session| {
            let track = session
                .tracks
                .iter_mut()
                .find(|item| item.id == track)
                .context("Track is missing")?;
            ensure!(
                track.frozen.is_none() && track.kind != TrackKind::Bus,
                "Track cannot be frozen"
            );
            ensure!(
                !session.assets.contains_key(&id),
                "Frozen WAV is already owned"
            );
            session.assets.insert(
                id,
                Asset {
                    name: "Frozen audio".into(),
                    frames: info.frames,
                    channels: info.channels,
                },
            );
            track.frozen = Some(id);
            Ok(())
        })
    }

    pub fn timeline(&self, start: Frame) -> Result<Timeline> {
        let end = self.session.end();
        ensure!(start < end, "There is no audio after the playhead");
        Ok(self.render_timeline(start, end, None)?.timeline)
    }

    /// Keep muted tracks in the mixer so their processors can stay warm during a live mute.
    pub fn live_timeline(&self, mute_overrides: &HashSet<Uuid>) -> Result<LiveTimeline> {
        self.render_timeline(0, self.session.end().max(1), Some(mute_overrides))
    }

    fn render_timeline(
        &self,
        start: Frame,
        end: Frame,
        mute_overrides: Option<&HashSet<Uuid>>,
    ) -> Result<LiveTimeline> {
        let (order, outputs) = self.session.render_order()?;
        let all = &self.session.tracks;
        let mut active = vec![false; all.len()];
        let any_solo = all.iter().any(|t| t.solo);
        // Parents occur first in reverse render order.
        let mut branch_solo = vec![false; all.len()];
        let mut branch_muted = vec![false; all.len()];
        for &index in order.iter().rev() {
            let track = &all[index];
            branch_solo[index] =
                track.solo || outputs[index].is_some_and(|parent| branch_solo[parent]);
            let muted = track.muted ^ mute_overrides.is_some_and(|set| set.contains(&track.id));
            branch_muted[index] =
                muted || outputs[index].is_some_and(|parent| branch_muted[parent]);
            active[index] = !any_solo || branch_solo[index];
        }
        for &index in &order {
            if active[index]
                && !branch_muted[index]
                && let Some(parent) = outputs[index]
            {
                active[parent] = true;
            }
        }
        let mut slots = vec![None; all.len()];
        let mut tracks = Vec::new();
        let mut audible = Vec::new();
        for &index in order.iter().rev() {
            let enabled = active[index] && !branch_muted[index];
            if !enabled && mute_overrides.is_none() {
                continue;
            }
            let track = &all[index];
            slots[index] = Some(tracks.len());
            tracks.push(self.render_track(track, outputs[index].and_then(|parent| slots[parent]))?);
            audible.push(enabled);
        }
        Ok(LiveTimeline {
            timeline: Timeline {
                sample_rate: self.session.sample_rate,
                start,
                end,
                tracks,
            },
            audible,
        })
    }

    fn render_track(&self, track: &Track, output: Option<usize>) -> Result<RenderTrack> {
        let mut clips = Vec::new();
        let (notes, inserts) = if let Some(id) = track.frozen {
            let asset = &self.session.assets[&id];
            clips.push(RenderClip {
                path: self.media_file(id, asset)?,
                start: 0,
                frames: asset.frames,
                source_start: 0,
                source_frames: asset.frames,
                fade_in: 0,
                fade_out: 0,
                channels: 2,
            });
            (Vec::new(), Vec::new())
        } else {
            for clip in track.clips.iter().filter(|clip| clip.audible()) {
                clips.push(self.render_clip(clip, clip.playback_source())?);
            }
            (track.notes.clone(), track.inserts.clone())
        };
        let drums = if track.frozen.is_none() {
            track
                .drum_channels
                .as_ref()
                .map(|channels| {
                    channels
                        .iter()
                        .map(|channel| self.render_drum(channel))
                        .collect::<Result<Vec<_>>>()
                })
                .transpose()?
        } else {
            None
        };
        Ok(RenderTrack {
            kind: track.kind,
            clips,
            notes,
            drums,
            inserts,
            gain_db: track.gain_db,
            pan: track.pan,
            gain_points: track.gain_points.clone(),
            output,
            end: self.session.track_end(track),
        })
    }

    fn render_drum(&self, channel: &DrumChannel) -> Result<RenderDrum> {
        let sample = match channel.source {
            DrumSource::Stock(_) => None,
            DrumSource::Sample(id) => {
                let asset = &self.session.assets[&id];
                Some((
                    self.media_file(id, asset)?,
                    WavInfo {
                        sample_rate: self.session.sample_rate,
                        frames: asset.frames,
                        channels: asset.channels,
                    },
                ))
            }
        };
        Ok(RenderDrum {
            channel: channel.clone(),
            sample,
        })
    }

    pub fn drum_preview(&self, id: Uuid, key: u8) -> Result<Timeline> {
        self.drum_note_preview(id, key, None)
    }

    pub fn drum_note_preview(&self, id: Uuid, key: u8, pitch: Option<u8>) -> Result<Timeline> {
        ensure!(
            pitch.is_none_or(|pitch| pitch < 128),
            "Invalid audition pitch"
        );
        let track = self
            .session
            .tracks
            .iter()
            .find(|track| track.id == id && track.kind == TrackKind::Drums)
            .context("Drum track is missing")?;
        let channels = track.drum_channels();
        let mut channel = channels
            .iter()
            .find(|channel| channel.key == key)
            .context("Drum channel is missing")?
            .clone();
        channel.muted = false;
        let rate = self.session.sample_rate;
        let frames = match channel.source {
            DrumSource::Stock(voice) => stock_drum_frames(voice, rate),
            DrumSource::Sample(asset) => self.session.assets[&asset].frames,
        };
        let (first, last) = channel.span(frames);
        let natural = ((last - first) as f64
            / (channel.speed() * openlab_core::drum_pitch_ratio(pitch)))
        .ceil() as Frame;
        let length = if pitch.is_some() {
            natural.min(Frame::from(rate) / 2)
        } else {
            natural
        };
        let end = natural.min(length + openlab_core::drum_release_frames(rate));
        let drums = Some(vec![self.render_drum(&channel)?]);
        Ok(Timeline {
            sample_rate: rate,
            start: 0,
            end,
            tracks: vec![RenderTrack {
                kind: TrackKind::Drums,
                clips: Vec::new(),
                notes: vec![Note {
                    start: 0,
                    frames: length,
                    key,
                    velocity: 100,
                    drum_pitch: pitch,
                }],
                drums,
                inserts: Vec::new(),
                gain_db: 0.,
                pan: 0.,
                gain_points: Vec::new(),
                output: None,
                end,
            }],
        })
    }

    pub fn attach_drum_sample(
        &mut self,
        track: Uuid,
        replace: Option<u8>,
        id: Uuid,
        name: String,
    ) -> Result<u8> {
        let info = self.asset_target(id)?.inspect()?;
        let name: String = name.chars().filter(|c| !c.is_control()).take(160).collect();
        let name = if name.trim().is_empty() {
            "Sample".to_owned()
        } else {
            name
        };
        self.edit(|session| {
            ensure!(
                !session.assets.contains_key(&id),
                "WAV is already in the project"
            );
            let track = session
                .tracks
                .iter_mut()
                .find(|item| {
                    item.id == track && item.kind == TrackKind::Drums && item.frozen.is_none()
                })
                .context("Choose an unfrozen drum track")?;
            let key = if let Some(key) = replace {
                track
                    .edit_drum_channels()
                    .iter_mut()
                    .find(|channel| channel.key == key)
                    .context("Drum channel is missing")?
                    .change_source(DrumSource::Sample(id), name.clone());
                key
            } else {
                let key = track
                    .free_drum_key()
                    .context("All 128 drum channels are assigned")?;
                let mut channel = DrumChannel::stock(key, key);
                channel.change_source(DrumSource::Sample(id), name.clone());
                track.edit_drum_channels().push(channel);
                key
            };
            session.assets.insert(
                id,
                Asset {
                    name,
                    frames: info.frames,
                    channels: info.channels,
                },
            );
            Ok(key)
        })
    }

    pub fn source_clip(&self, id: Uuid) -> Result<RenderClip> {
        let clip = self.audio_clip(id)?;
        self.render_clip(clip, clip.dry_source())
    }

    pub fn audible_clip_source(&self, id: Uuid) -> Result<RenderClip> {
        let clip = self.audio_clip(id)?;
        self.render_clip(clip, clip.playback_source())
    }

    pub fn audio_clip(&self, id: Uuid) -> Result<&Clip> {
        self.session
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|c| c.id == id)
            .context("Select an audio clip")
    }

    fn render_clip(&self, clip: &Clip, (id, offset): (Uuid, Frame)) -> Result<RenderClip> {
        let asset = &self.session.assets[&id];
        Ok(RenderClip {
            path: self.media_file(id, asset)?,
            start: clip.start,
            frames: clip.frames(&self.session.assets[&clip.asset]),
            source_start: offset,
            source_frames: asset.frames,
            fade_in: clip.fade_in,
            fade_out: clip.fade_out,
            channels: asset.channels,
        })
    }

    pub fn denoise_sources(&self, id: Uuid) -> Result<(RenderClip, Option<RenderClip>)> {
        let clip = self
            .session
            .tracks
            .iter()
            .filter(|track| track.accepts_audio())
            .flat_map(|track| &track.clips)
            .find(|clip| clip.id == id)
            .context("Select a clip on an unfrozen audio track")?;
        ensure!(clip.denoised.is_none(), "This clip is already denoised");
        let dry = self.render_clip(clip, clip.dry_source())?;
        // Render the pitch or plugin version too, even if it is currently bypassed.
        let processed = clip
            .processed
            .map(|source| self.render_clip(clip, (source.asset, source.source_start)))
            .transpose()?;
        Ok((dry, processed))
    }

    pub fn attach_denoised(&mut self, id: Uuid, dry: Uuid, processed: Option<Uuid>) -> Result<()> {
        let (dry_source, processed_source) = self.denoise_sources(id)?;
        ensure!(
            !self.session.assets.contains_key(&dry)
                && processed
                    .is_none_or(|asset| asset != dry && !self.session.assets.contains_key(&asset)),
            "Denoise needs new audio assets"
        );
        ensure!(
            processed.is_some() == processed_source.is_some(),
            "Clip processing changed"
        );
        let validated = |target, source: &RenderClip, name: &str| {
            let info = self.asset_target(target)?.inspect()?;
            ensure!(
                info.frames == source.frames && info.channels == source.channels,
                "Denoise changed the clip length or channel layout"
            );
            Ok(Asset {
                name: name.into(),
                frames: info.frames,
                channels: info.channels,
            })
        };
        let dry_asset = validated(dry, &dry_source, "Denoised audio")?;
        let processed_asset = processed
            .zip(processed_source)
            .map(|(target, source)| -> Result<_> {
                let previous = self
                    .audio_clip(id)?
                    .processed
                    .context("Clip processing changed")?;
                let name = &self.session.assets[&previous.asset].name;
                Ok((target, validated(target, &source, name)?))
            })
            .transpose()?;
        self.edit(|song| {
            let clip = song
                .tracks
                .iter_mut()
                .flat_map(|track| &mut track.clips)
                .find(|clip| clip.id == id)
                .context("Clip was removed")?;
            clip.denoised = Some(MediaSlice {
                asset: dry,
                source_start: 0,
            });
            song.assets.insert(dry, dry_asset);
            if let Some((id, asset)) = processed_asset {
                let previous = clip.processed.as_mut().context("Clip processing changed")?;
                previous.asset = id;
                previous.source_start = 0;
                song.assets.insert(id, asset);
            }
            Ok(())
        })
    }

    pub fn attach_processed(&mut self, clip: Uuid, asset: Uuid, name: String) -> Result<()> {
        let info = self.asset_target(asset)?.inspect()?;
        ensure!(
            self.source_clip(clip)?.frames == info.frames,
            "Processed audio changed the clip length"
        );
        self.edit(|song| {
            let track = song
                .tracks
                .iter_mut()
                .find(|t| t.clips.iter().any(|c| c.id == clip))
                .context("Clip was removed")?;
            ensure!(track.frozen.is_none(), "Unfreeze the track first");
            let clip = track.clips.iter_mut().find(|c| c.id == clip).unwrap();
            clip.processed = Some(openlab_core::ProcessedSource {
                asset,
                source_start: 0,
                bypass: false,
            });
            song.assets.insert(
                asset,
                Asset {
                    name,
                    frames: info.frames,
                    channels: info.channels,
                },
            );
            Ok(())
        })
    }

    fn media_file(&self, id: Uuid, asset: &Asset) -> Result<PathBuf> {
        let path = self.asset_target(id)?.path;
        safe_entry(&path, false)
            .with_context(|| format!("Missing or inaccessible media: {}", asset.name))?;
        Ok(path)
    }
}

fn push_history(stack: &mut VecDeque<Vec<u8>>, bytes: Vec<u8>) {
    stack.push_back(bytes);
    let mut size: usize = stack.iter().map(Vec::len).sum();
    while stack.len() > MAX_HISTORY_STEPS || (stack.len() > 1 && size > MAX_HISTORY_BYTES) {
        size -= stack.pop_front().unwrap().len();
    }
}

impl AssetTarget {
    pub fn import(&self, source: &Path) -> Result<()> {
        self.import_bounded(source, MAX_TIMELINE_FRAMES)
    }

    pub fn import_drum(&self, source: &Path) -> Result<()> {
        let limit = Frame::from(self.sample_rate) * Frame::from(MAX_DRUM_SAMPLE_SECONDS);
        self.import_bounded(source, limit)
            .with_context(|| format!("Import a drum WAV up to {MAX_DRUM_SAMPLE_SECONDS} seconds"))
    }

    fn import_bounded(&self, source: &Path, limit: Frame) -> Result<()> {
        let directory = self.path.parent().context("Media file has no parent")?;
        safe_entry(directory, true)?;
        let mut file = File::open(source).with_context(|| format!("Read {}", source.display()))?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= u64::from(u32::MAX) + 8,
            "Choose a regular WAV file within the RIFF size limit"
        );
        let mut input = WavInput::open(source)?;
        let info = input.info();
        let frames = resampled_frames(info.frames, info.sample_rate, self.sample_rate);
        ensure!(
            (1..=limit).contains(&frames),
            "Converted WAV exceeds the supported length"
        );
        let mut stage = NamedTempFile::new_in(directory)?;
        if info.sample_rate == self.sample_rate {
            std::io::copy(&mut file, &mut stage)?;
            stage.flush()?;
        } else {
            let mut writer =
                crate::RecordingWav::from_file(stage.reopen()?, self.sample_rate, info.channels)?;
            let mut converter = Resampler::new(info.sample_rate, self.sample_rate)?;
            let mut buffer = [[0.; 2]; 4096];
            let mut at = 0;
            while at < info.frames {
                let count = (info.frames - at).min(buffer.len() as Frame) as usize;
                input.read_at(at, &mut buffer[..count])?;
                converter.process(&buffer[..count], |frame| writer.write(frame))?;
                at += count as Frame;
            }
            converter.finish(|frame| writer.write(frame))?;
            writer.finish()?;
        }
        self.inspect_path(stage.path())?;
        stage.as_file().sync_all()?;
        stage
            .persist_noclobber(&self.path)
            .with_context(|| format!("Store imported WAV at {}", self.path.display()))?;
        Ok(())
    }

    fn inspect(&self) -> Result<WavInfo> {
        self.inspect_path(&self.path)
    }

    fn inspect_path(&self, path: &Path) -> Result<WavInfo> {
        safe_entry(path, false)?;
        self.check_rate(WavInput::open(path)?.info())
    }

    fn check_rate(&self, info: WavInfo) -> Result<WavInfo> {
        ensure!(
            info.sample_rate == self.sample_rate,
            "WAV is {} Hz. This project needs {} Hz audio.",
            info.sample_rate,
            self.sample_rate
        );
        Ok(info)
    }
}

fn project_lock(root: &Path) -> Result<File> {
    let path = root.join(".project-lock");
    if path.symlink_metadata().is_ok() {
        safe_entry(&path, false)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    file.try_lock()
        .context("This project is already open or cannot be locked")?;
    Ok(file)
}

fn read_manifest(path: &Path) -> Result<Session> {
    safe_entry(path, false)?;
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_MANIFEST_BYTES,
        "Project manifest exceeds the size limit"
    );
    let mut session: Session =
        serde_json::from_slice(&bytes).with_context(|| format!("Read {}", path.display()))?;
    session.upgrade()?;
    Ok(session)
}

fn write_manifest(path: &Path, session: &Session) -> Result<()> {
    session.validate()?;
    let bytes = serde_json::to_vec_pretty(session)?;
    ensure!(
        bytes.len() as u64 <= MAX_MANIFEST_BYTES,
        "Project manifest exceeds the size limit"
    );
    let directory = path.parent().context("Manifest has no parent directory")?;
    safe_entry(directory, true)?;
    let mut stage = NamedTempFile::new_in(directory)?;
    stage.write_all(&bytes)?;
    stage.as_file().sync_all()?;
    stage
        .persist(path)
        .with_context(|| format!("Replace manifest {}", path.display()))?;
    Ok(())
}

pub(crate) fn safe_entry(path: &Path, directory: bool) -> Result<()> {
    let metadata =
        fs::symlink_metadata(path).with_context(|| format!("Inspect {}", path.display()))?;
    ensure!(
        if directory {
            metadata.is_dir()
        } else {
            metadata.is_file()
        },
        "Unexpected entry type at {}",
        path.display()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            metadata.file_attributes() & 0x400 == 0,
            "Reparse point rejected at {}",
            path.display()
        );
    }
    Ok(())
}
