use crate::{WavInfo, WavInput};
use anyhow::{Context, Result, ensure};
use openlab_core::{Asset, Frame, Session, Uuid};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const MANIFEST: &str = "Project.openlab";
const AUTOSAVE: &str = "Autosave.openlab";
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

pub struct Project {
    root: PathBuf,
    session: Session,
    saved_revision: Option<u64>,
    _lock: File,
}

pub struct OpenedProject {
    pub project: Project,
    pub recovered: bool,
}

pub struct Timeline {
    pub sample_rate: u32,
    pub start: Frame,
    pub end: Frame,
    pub clips: Vec<RenderClip>,
}

pub struct RenderClip {
    pub path: PathBuf,
    pub start: Frame,
    pub frames: Frame,
    pub channels: u16,
    pub gain: f64,
}

pub struct AssetTarget {
    pub id: Uuid,
    pub path: PathBuf,
    sample_rate: u32,
}

impl Project {
    pub fn create(root: &Path, name: String, sample_rate: u32) -> Result<Self> {
        let session = Session::new(name, sample_rate)?;
        fs::create_dir(root)
            .with_context(|| format!("Create a new project folder at {}", root.display()))?;
        let root = root.canonicalize()?;
        let lock = project_lock(&root)?;
        for name in ["Media", "Peaks", "Presets", "Renders", "Recovery"] {
            fs::create_dir(root.join(name))?;
        }
        let mut project = Self {
            root,
            session,
            saved_revision: None,
            _lock: lock,
        };
        project.save()?;
        Ok(project)
    }

    /// The manifest is the entry point. A newer valid autosave is opened in memory for review.
    pub fn open(manifest: &Path) -> Result<OpenedProject> {
        ensure!(
            manifest
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case(MANIFEST)),
            "Select Project.openlab inside an OpenLab project folder"
        );
        let directory = manifest
            .parent()
            .context("Project manifest has no parent")?;
        let root = if directory.as_os_str().is_empty() {
            Path::new(".")
        } else {
            directory
        }
        .canonicalize()?;
        let lock = project_lock(&root)?;
        safe_entry(&root.join("Media"), true)?;
        safe_entry(&root.join("Recovery"), true)?;
        let primary = read_manifest(&root.join(MANIFEST));
        let recovery = read_manifest(&root.join("Recovery").join(AUTOSAVE));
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
                session,
                saved_revision,
                _lock: lock,
            },
            recovered,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_revision != Some(self.session.revision)
    }

    pub fn save(&mut self) -> Result<()> {
        write_manifest(&self.root.join(MANIFEST), &self.session)?;
        self.saved_revision = Some(self.session.revision);
        Ok(())
    }

    /// Validate and durably snapshot before publishing a new revision to the UI.
    pub fn edit<T>(&mut self, apply: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let mut next = self.session.clone();
        let result = apply(&mut next)?;
        next.revision = self
            .session
            .revision
            .checked_add(1)
            .context("Project revision overflow")?;
        write_manifest(&self.root.join("Recovery").join(AUTOSAVE), &next)?;
        self.session = next;
        Ok(result)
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
        let target = self.asset_target(id)?;
        let info = target.inspect()?;
        let name: String = name.chars().filter(|c| !c.is_control()).take(160).collect();
        let name = if name.trim().is_empty() {
            "Audio".to_owned()
        } else {
            name
        };
        let asset = Asset {
            name,
            channels: info.channels,
            frames: info.frames,
        };
        self.edit(|session| session.insert_asset(id, asset, track, start))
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

    pub fn timeline(&self, start: Frame) -> Result<Timeline> {
        let end = self.session.end();
        ensure!(start < end, "There is no audio after the playhead");
        let mut clips = Vec::new();
        for track in &self.session.tracks {
            if track.muted {
                continue;
            }
            let gain = 10_f64.powf(f64::from(track.gain_db) / 20.0);
            for clip in &track.clips {
                let asset = &self.session.assets[&clip.asset];
                if clip.start + asset.frames <= start {
                    continue;
                }
                let path = self.asset_target(clip.asset)?.path;
                safe_entry(&path, false)
                    .with_context(|| format!("Missing or inaccessible media: {}", asset.name))?;
                clips.push(RenderClip {
                    path,
                    start: clip.start,
                    frames: asset.frames,
                    channels: asset.channels,
                    gain,
                });
            }
        }
        Ok(Timeline {
            sample_rate: self.session.sample_rate,
            start,
            end,
            clips,
        })
    }
}

impl AssetTarget {
    pub fn import(&self, source: &Path) -> Result<()> {
        let directory = self.path.parent().context("Media file has no parent")?;
        safe_entry(directory, true)?;
        let mut file = File::open(source).with_context(|| format!("Read {}", source.display()))?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= u64::from(u32::MAX) + 8,
            "Choose a regular WAV file within the RIFF size limit"
        );
        self.check_rate(WavInput::open(source)?.info())?;
        let mut stage = NamedTempFile::new_in(directory)?;
        std::io::copy(&mut file, &mut stage)?;
        stage.flush()?;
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
    let session: Session =
        serde_json::from_slice(&bytes).with_context(|| format!("Read {}", path.display()))?;
    session.validate()?;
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

fn safe_entry(path: &Path, directory: bool) -> Result<()> {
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
