use crate::{
    ERROR, MUTED,
    design::{self, HomeAction, Theme},
    editors, mark, timeline,
    waveforms::Waveforms,
    workspaces::{self, Master, MasterAction, Page},
};
use anyhow::{Context, Result, ensure};
use eframe::egui::{self, RichText, Stroke};
use openlab_core::{
    ClipBatch, Frame, KeyMode, MAX_TIMELINE_FRAMES, MusicalKey, Track, TrackKind, Uuid,
};
use openlab_dsp::Insert;
use openlab_engine::{
    AudioRouting, CaptureOptions, ExportReport, Input, InputMonitor, LivePlayback, MonitorSettings,
    Operation, export_wav,
};
use openlab_engine::{MixMetrics, analyze_reference, analyze_timeline, export_wav_with_gain};
use openlab_project::Project;
use rfd::FileDialog;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct Studio {
    routing: AudioRouting,
    audio_panel: Option<crate::audio_settings::Panel>,
    project: Option<Project>,
    job: Option<Job>,
    drum_preview: Option<Operation>,
    status: String,
    error: bool,
    recovered: Vec<Uuid>,
    cursor: Frame,
    selected_track: Option<Uuid>,
    rename: Option<TrackName>,
    clips: timeline::ClipSelection,
    zoom: f32,
    bars: bool,
    drag: Option<timeline::Drag>,
    clipboard: Option<ArrangementClipboard>,
    editors: editors::Editors,
    page: Page,
    selected_section: Option<Frame>,
    master: Master,
    waves: Waveforms,
    theme: Theme,
    applied_theme: Option<Theme>,
    meter: [f32; 2],
    backing_meter: [f32; 2],
    record_mutes: HashSet<Uuid>,
    monitor_enabled: bool,
    monitor_fx: bool,
    monitor_db: f32,
    input_monitor: Option<InputMonitor>,
    recent: Vec<PathBuf>,
    dock: Option<Dock>,
    vocal: crate::vocal::Vocal,
    plugins: crate::plugins::Catalog,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Dock {
    Effects,
    Pitch,
    Plugins,
    Clip,
}

enum ClipboardItem {
    Track(Box<Track>),
    Clips(ClipBatch),
}

struct ArrangementClipboard {
    project: Uuid,
    token: Uuid,
    item: ClipboardItem,
}

impl ArrangementClipboard {
    fn marker(&self) -> String {
        let kind = match self.item {
            ClipboardItem::Track(_) => "track",
            ClipboardItem::Clips(_) => "clip",
        };
        format!("MUSBRY {kind} {}", self.token)
    }
}

struct Take {
    id: Uuid,
    start: Frame,
    track: Option<Uuid>,
    name: String,
}

struct TrackName {
    track: Uuid,
    draft: String,
    focus: bool,
}

impl TrackName {
    fn show(&mut self, ctx: &egui::Context) -> Option<bool> {
        let modal = egui::Modal::new(egui::Id::new("rename-track")).show(ctx, |ui| {
            ui.set_min_width(320.);
            ui.heading("Rename track");
            let label = ui.label("Track name");
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut self.draft)
                        .desired_width(320.)
                        .char_limit(160),
                )
                .labelled_by(label.id);
            if self.focus {
                self.focus = false;
                field.request_focus();
                if let Some(mut state) = egui::TextEdit::load_state(ctx, field.id) {
                    let end = egui::text::CCursor::new(self.draft.chars().count());
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::default(),
                            end,
                        )));
                    state.store(ctx, field.id);
                }
            }
            let valid = !self.draft.trim().is_empty() && !self.draft.chars().any(char::is_control);
            ui.horizontal(|ui| {
                if ui.add_enabled(valid, egui::Button::new("Rename")).clicked()
                    || (valid
                        && field.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                {
                    Some(true)
                } else {
                    ui.button("Cancel").clicked().then_some(false)
                }
            })
            .inner
        });
        modal
            .inner
            .or_else(|| modal.should_close().then_some(false))
    }
}

struct DenoiseRender {
    clip: Uuid,
    dry: openlab_project::AssetTarget,
    processed: Option<openlab_project::AssetTarget>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct UnattachedRenders(Vec<PathBuf>);

impl UnattachedRenders {
    fn attach(mut self) {
        self.0.clear();
    }
}

impl Drop for UnattachedRenders {
    fn drop(&mut self) {
        for file in &self.0 {
            let _ = std::fs::remove_file(file);
        }
    }
}

struct DrumImport {
    track: Uuid,
    replace: Option<u8>,
    asset: Uuid,
    media_path: PathBuf,
    name: String,
}

enum ImportAnalysis {
    Skipped,
    Estimated(openlab_engine::AudioIdentity),
    Unavailable(String),
}

enum Measurement {
    Mix(u64),
    Reference(workspaces::ReferenceFile),
}

enum Job {
    PitchScan(
        JoinHandle<Result<openlab_engine::PitchAnalysis>>,
        crate::vocal::ClipKey,
    ),
    Processed(
        JoinHandle<Result<()>>,
        Uuid,
        openlab_project::AssetTarget,
        String,
    ),
    Denoise(JoinHandle<Result<UnattachedRenders>>, DenoiseRender),
    PluginScan(JoinHandle<Result<String>>, PathBuf),
    Melody(JoinHandle<Result<Vec<openlab_core::Note>>>, Arc<AtomicBool>),
    Audition(Operation),
    Analysis(JoinHandle<Result<MixMetrics>>, Measurement, Arc<AtomicBool>),
    Record(Operation, Take, Option<LivePlayback>),
    Play(LivePlayback),
    Import(JoinHandle<Result<ImportAnalysis>>, Take),
    DrumImport(JoinHandle<Result<()>>, DrumImport),
    Export(JoinHandle<Result<ExportReport>>, PathBuf),
    MidiImport(JoinHandle<Result<Vec<Track>>>),
    MidiExport(JoinHandle<Result<()>>),
    Freeze(JoinHandle<Result<ExportReport>>, Uuid, Uuid),
}

impl Job {
    fn finished(&self) -> bool {
        match self {
            Self::Audition(op) | Self::Record(op, ..) => op.is_finished(),
            Self::Play(op) => op.is_finished(),
            Self::Import(job, _) => job.is_finished(),
            Self::DrumImport(job, _) => job.is_finished(),
            Self::Export(job, _) | Self::Freeze(job, _, _) => job.is_finished(),
            Self::Analysis(job, _, _) => job.is_finished(),
            Self::PitchScan(job, _) => job.is_finished(),
            Self::Processed(job, ..) => job.is_finished(),
            Self::Denoise(job, _) => job.is_finished(),
            Self::PluginScan(job, _) => job.is_finished(),
            Self::Melody(job, _) => job.is_finished(),
            Self::MidiImport(job) => job.is_finished(),
            Self::MidiExport(job) => job.is_finished(),
        }
    }
}

enum Action {
    Drum(crate::drums::Command),
    Vocal(crate::vocal::Command),
    Plugin(crate::plugins::Request),
    Melody,
    CancelMelody,
    Denoise(Uuid),
    CancelDenoise,
    New,
    Starter,
    Recent(PathBuf),
    ClearRecent,
    Sheet,
    Master(MasterAction),
    Open,
    Save,
    Play,
    Stop,
    Record,
    Import,
    Export,
    AddTrack(TrackKind),
    BeginRename(Uuid),
    FinishRename,
    ProjectKey(Option<MusicalKey>),
    DeleteTrack(Uuid),
    DeleteClips,
    CopyTrack(Uuid),
    CopyClips,
    Paste { track: Option<Uuid>, at: Frame },
    DuplicateTrack(Uuid),
    ReorderTrack(Uuid, usize),
    Undo,
    Redo,
    MidiImport,
    Dropped(PathBuf),
    MidiExport,
    Freeze(Uuid),
    Thaw(Uuid),
    Recover,
}

impl Studio {
    pub fn new(initial: Option<PathBuf>) -> Self {
        let mut studio = Self {
            routing: AudioRouting::default(),
            audio_panel: None,
            project: None,
            job: None,
            drum_preview: None,
            status: "Ready".into(),
            error: false,
            recovered: Vec::new(),
            cursor: 0,
            selected_track: None,
            rename: None,
            clips: timeline::ClipSelection::default(),
            zoom: 48.0,
            bars: true,
            drag: None,
            clipboard: None,
            editors: editors::Editors::default(),
            page: Page::Arrange,
            selected_section: None,
            master: Master::default(),
            waves: Waveforms::default(),
            theme: Theme::load(),
            applied_theme: None,
            meter: [0.; 2],
            backing_meter: [0.; 2],
            record_mutes: HashSet::new(),
            monitor_enabled: false,
            monitor_fx: true,
            monitor_db: -12.,
            input_monitor: None,
            recent: crate::preferences::recent(),
            dock: None,
            vocal: crate::vocal::Vocal::default(),
            plugins: crate::plugins::Catalog::load(),
        };
        if let Some(path) = initial
            && let Err(error) = studio.open(&path)
        {
            studio.fail(error);
        }
        match crate::audio_settings::load() {
            Ok(routing) => studio.routing = routing,
            Err(error) => {
                studio.fail(error.context("Could not load audio settings. Using Windows defaults"))
            }
        }
        studio
    }

    fn set_project(&mut self, project: Project, message: &str) -> Result<()> {
        self.recovered = project.recovery_takes()?;
        self.selected_track = project.session().tracks.first().map(|t| t.id);
        self.rename = None;
        crate::preferences::remember(&mut self.recent, &project.manifest_path());
        self.project = Some(project);
        self.drum_preview = None;
        self.page = Page::Arrange;
        self.dock = None;
        self.vocal = crate::vocal::Vocal::default();
        self.monitor_enabled = false;
        self.monitor_db = -12.;
        self.input_monitor = None;
        self.master = Master::default();
        self.waves = Waveforms::default();
        self.selected_section = None;
        self.cursor = 0;
        self.clips.clear();
        self.drag = None;
        self.editors = editors::Editors::default();
        self.set_status(message);
        if let Err(e) = crate::preferences::store_recent(&self.recent) {
            self.fail(e.context("Project opened but the recent list could not be saved"));
        }
        Ok(())
    }

    fn open(&mut self, path: &Path) -> Result<()> {
        let opened = Project::open(path)?;
        let message = if opened.recovered {
            "Recovered autosave. Review it before saving."
        } else {
            "Project opened"
        };
        self.set_project(opened.project, message)
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.error = false;
    }

    fn fail(&mut self, error: anyhow::Error) {
        self.status = format!("{error:#}");
        self.error = true;
    }

    fn execute(
        &mut self,
        action: Action,
        frame: &eframe::Frame,
        ctx: &egui::Context,
    ) -> Result<()> {
        if matches!(action, Action::Stop) {
            self.drum_preview = None;
            match &self.job {
                Some(Job::Audition(op)) => op.stop(),
                Some(Job::Play(op)) => op.stop(),
                Some(Job::Record(op, _, backing)) => {
                    op.stop();
                    if let Some(backing) = backing {
                        backing.stop();
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        if matches!(action, Action::Master(MasterAction::Cancel)) {
            if let Some(Job::Analysis(_, _, cancel)) = &self.job {
                cancel.store(true, Ordering::Relaxed);
            }
            return Ok(());
        }
        if matches!(action, Action::CancelMelody) {
            if let Some(Job::Melody(_, cancel)) = &self.job {
                cancel.store(true, Ordering::Relaxed);
            }
            return Ok(());
        }
        if matches!(action, Action::CancelDenoise) {
            if let Some(Job::Denoise(_, render)) = &self.job {
                render.cancel.store(true, Ordering::Relaxed);
            }
            return Ok(());
        }
        let permitted = match &self.job {
            None => true,
            Some(Job::Play(_)) => matches!(
                action,
                Action::Save
                    | Action::Undo
                    | Action::Redo
                    | Action::AddTrack(_)
                    | Action::BeginRename(_)
                    | Action::FinishRename
                    | Action::ProjectKey(_)
                    | Action::DeleteTrack(_)
                    | Action::DeleteClips
                    | Action::CopyTrack(_)
                    | Action::CopyClips
                    | Action::Paste { .. }
                    | Action::DuplicateTrack(_)
                    | Action::ReorderTrack(..)
                    | Action::Drum(
                        crate::drums::Command::Preview { .. } | crate::drums::Command::Seek(_)
                    )
            ),
            Some(Job::Record(..)) => matches!(action, Action::Save),
            _ => false,
        };
        if !permitted {
            return Ok(());
        }
        match action {
            Action::Drum(command) => {
                use crate::drums::Command;
                let project = self.project.as_ref().context("Project is closed")?;
                match command {
                    Command::Seek(frame) => {
                        self.cursor = frame;
                        if let Some(Job::Play(op)) = &self.job {
                            op.seek(frame);
                        }
                    }
                    Command::Preview { track, key, pitch } => {
                        let timeline = if pitch.is_some() {
                            project.drum_note_preview(track, key, pitch)?
                        } else {
                            project.drum_preview(track, key)?
                        };
                        self.drum_preview = None;
                        self.drum_preview = Some(self.routing.audition_mix(
                            project.root().to_owned(),
                            timeline,
                            0.8,
                        )?);
                    }
                    Command::Import { track, replace } => {
                        if let Some(path) = FileDialog::new()
                            .set_parent(frame)
                            .set_title("Load drum WAV")
                            .add_filter("WAV audio", &["wav"])
                            .pick_file()
                        {
                            let target = project.next_asset()?;
                            let asset = target.id;
                            let media_path = target.path.clone();
                            let name = path.file_stem().map_or_else(
                                || "Sample".into(),
                                |name| name.to_string_lossy().into_owned(),
                            );
                            let worker = thread::Builder::new()
                                .name("openlab-drum-import".into())
                                .spawn(move || target.import_drum(&path))?;
                            self.job = Some(Job::DrumImport(
                                worker,
                                DrumImport {
                                    track,
                                    replace,
                                    asset,
                                    media_path,
                                    name,
                                },
                            ));
                            self.set_status("Preparing drum sample");
                        }
                    }
                }
            }
            Action::Vocal(which) => {
                use crate::vocal::Command;
                let id = self.clips.primary().context("Select an audio clip")?;
                let project = self.project.as_mut().context("Project is closed")?;
                if matches!(which, Command::Bypass) {
                    project.edit(|song| {
                        let clip = song
                            .tracks
                            .iter_mut()
                            .filter(|t| t.frozen.is_none())
                            .flat_map(|t| &mut t.clips)
                            .find(|c| c.id == id)
                            .context("Select a clip on an unfrozen track")?;
                        let render = clip.processed.as_mut().context("This clip has no render")?;
                        render.bypass = !render.bypass;
                        Ok(())
                    })?;
                } else {
                    let source = project.source_clip(id)?;
                    let key = crate::vocal::ClipKey::new(project.audio_clip(id)?, source.frames);
                    let rate = project.session().sample_rate;
                    let worker = thread::Builder::new().name("openlab-pitch".into());
                    match which {
                        Command::Analyze => {
                            self.job = Some(Job::PitchScan(
                                worker.spawn(move || {
                                    openlab_engine::analyze_vocal_pitch(&source, rate, || false)
                                })?,
                                key,
                            ));
                            self.set_status("Analyzing clip pitch");
                        }
                        Command::Tune(settings) => {
                            let target = project.next_asset()?;
                            let output = target.path.clone();
                            self.job = Some(Job::Processed(
                                worker.spawn(move || {
                                    openlab_engine::render_tune(
                                        &source,
                                        rate,
                                        settings,
                                        &output,
                                        || false,
                                    )
                                })?,
                                id,
                                target,
                                "OpenTune".into(),
                            ));
                            self.set_status("Rendering OpenTune");
                        }
                        Command::Render(edits, settings) => {
                            ensure!(
                                self.vocal.clip == Some(key),
                                "Analyze the current clip first"
                            );
                            ensure!(
                                edits.iter().any(|e| e.shift.abs() >= 0.01),
                                "Choose a pitch change before rendering"
                            );
                            let target = project.next_asset()?;
                            let output = target.path.clone();
                            self.job = Some(Job::Processed(
                                worker.spawn(move || {
                                    openlab_engine::render_pitch(
                                        &source,
                                        rate,
                                        &edits,
                                        settings,
                                        &output,
                                        || false,
                                    )
                                })?,
                                id,
                                target,
                                "OpenPitch".into(),
                            ));
                            self.set_status("Rendering OpenPitch");
                        }
                        Command::Bypass => unreachable!(),
                    }
                }
            }
            Action::Denoise(id) => {
                let project = self.project.as_ref().context("Project is closed")?;
                let (dry_source, processed_source) = project.denoise_sources(id)?;
                let render = DenoiseRender {
                    clip: id,
                    dry: project.next_asset()?,
                    processed: processed_source
                        .as_ref()
                        .map(|_| project.next_asset())
                        .transpose()?,
                    cancel: Arc::new(AtomicBool::new(false)),
                };
                let dry = render.dry.path.clone();
                let processed = render.processed.as_ref().map(|target| target.path.clone());
                let rate = project.session().sample_rate;
                let cancel = Arc::clone(&render.cancel);
                let worker = thread::Builder::new()
                    .name("openlab-denoise".into())
                    .spawn(move || {
                        let cancelled = || cancel.load(Ordering::Relaxed);
                        let mut files = UnattachedRenders::default();
                        openlab_engine::render_denoise(&dry_source, rate, &dry, cancelled)?;
                        files.0.push(dry);
                        if let Some((source, path)) = processed_source.zip(processed) {
                            openlab_engine::render_denoise(&source, rate, &path, cancelled)?;
                            files.0.push(path);
                        }
                        Ok(files)
                    })?;
                self.job = Some(Job::Denoise(worker, render));
                self.set_status("Denoising clip");
            }
            Action::Plugin(which) => {
                use crate::plugins::Request;
                let worker = thread::Builder::new().name("openlab-plugin".into());
                match which {
                    Request::ImportFile | Request::ImportBundle => {
                        let dialog = FileDialog::new().set_parent(frame);
                        let path = if matches!(which, Request::ImportFile) {
                            dialog
                                .set_title("Import VST3 or CLAP")
                                .add_filter("Audio plugins", &["vst3", "clap"])
                                .pick_file()
                        } else {
                            dialog.set_title("Select VST3 bundle folder").pick_folder()
                        };
                        if let Some(path) = path {
                            let path = path.canonicalize()?;
                            crate::plugins::module_format(&path)
                                .context("Choose a .vst3 or .clap module")?;
                            let module = path.clone();
                            self.job = Some(Job::PluginScan(
                                worker.spawn(move || crate::plugins::probe(&module))?,
                                path,
                            ));
                            self.set_status("Scanning plugin in a separate process");
                        }
                    }
                    Request::Render(path) => {
                        let project = self.project.as_ref().context("Project is closed")?;
                        let id = self.clips.primary().context("Select an audio clip")?;
                        let source = project.audible_clip_source(id)?;
                        let rate = project.session().sample_rate;
                        let target = project.next_asset()?;
                        let output = target.path.clone();
                        let name = path
                            .file_stem()
                            .context("Invalid plugin name")?
                            .to_string_lossy()
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(120)
                            .collect();
                        self.job = Some(Job::Processed(
                            worker.spawn(move || {
                                crate::plugins::render(&path, &source, &output, rate)
                            })?,
                            id,
                            target,
                            name,
                        ));
                        self.set_status("Rendering third-party plugin");
                    }
                    Request::Remove(index) => {
                        if index < self.plugins.list.len() {
                            self.plugins.list.remove(index);
                            self.plugins.store()?;
                        }
                    }
                }
            }
            Action::New | Action::Starter => {
                let starter = matches!(action, Action::Starter);
                if let Some(mut path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Create a MUSBRY project")
                    .set_file_name(if starter {
                        "Night Drive.musbry"
                    } else {
                        "Untitled.musbry"
                    })
                    .add_filter("MUSBRY project", &[Project::EXTENSION])
                    .save_file()
                {
                    if path
                        .extension()
                        .is_none_or(|ext| !ext.eq_ignore_ascii_case(Project::EXTENSION))
                    {
                        path.set_extension(Project::EXTENSION);
                    }
                    let name = path
                        .file_stem()
                        .context("Project name is missing")?
                        .to_string_lossy()
                        .into_owned();
                    let rate = self
                        .routing
                        .format(Input::OutputLoopback)
                        .map_or(48_000, |(_, rate, _)| rate);
                    let mut project = Project::create(&path, name, rate)?;
                    if starter {
                        project.edit(|session| {
                            (session.tracks, session.sections) = openlab_core::night_drive(rate);
                            Ok(())
                        })?;
                        project.save()?;
                    }
                    self.set_project(
                        project,
                        if starter {
                            "Night Drive session created"
                        } else {
                            "Project created"
                        },
                    )?;
                }
            }
            Action::Recent(path) => self.open(&path)?,
            Action::ClearRecent => {
                crate::preferences::store_recent(&[])?;
                self.recent.clear();
            }
            Action::Melody => {
                let project = self.project.as_ref().context("Open a project first")?;
                let clip =
                    project.source_clip(self.clips.primary().context("Select an audio clip")?)?;
                let rate = project.session().sample_rate;
                let cancel = Arc::new(AtomicBool::new(false));
                let signal = cancel.clone();
                self.job = Some(Job::Melody(
                    thread::Builder::new()
                        .name("openlab-melody".into())
                        .spawn(move || {
                            openlab_engine::extract_melody(clip, rate, || {
                                signal.load(Ordering::Relaxed)
                            })
                        })?,
                    cancel,
                ));
                self.set_status("Extracting monophonic melody");
            }
            Action::CancelMelody | Action::CancelDenoise => {}
            Action::Sheet => {
                let project = self.project.as_ref().context("Project is closed")?;
                if let Some(path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Export song sheet")
                    .set_file_name(format!("{} Lyrics.txt", project.session().name))
                    .add_filter("Text", &["txt"])
                    .save_file()
                {
                    use std::io::Write;
                    let directory = path.parent().context("Choose a song sheet folder")?;
                    let mut stage = tempfile::NamedTempFile::new_in(directory)?;
                    let song = project.session();
                    stage.write_all(
                        openlab_core::song_sheet(&song.name, &song.sections, song.sample_rate)
                            .as_bytes(),
                    )?;
                    stage
                        .persist_noclobber(&path)
                        .context("Choose a new song sheet filename")?;
                    self.set_status("Song sheet exported");
                }
            }
            Action::Master(which) => {
                let project = self.project.as_ref().context("Project is closed")?;
                let cancel = Arc::new(AtomicBool::new(false));
                let stop = cancel.clone();
                let worker = thread::Builder::new().name("openlab-analysis".into());
                match which {
                    MasterAction::Analyze => {
                        let timeline = project.timeline(0)?;
                        self.job = Some(Job::Analysis(
                            worker.spawn(move || {
                                analyze_timeline(timeline, || stop.load(Ordering::Relaxed))
                            })?,
                            Measurement::Mix(project.session().revision),
                            cancel,
                        ));
                        self.set_status("Measuring project mix");
                    }
                    MasterAction::Reference => {
                        if let Some(path) = FileDialog::new()
                            .set_parent(frame)
                            .set_title("Measure reference WAV")
                            .add_filter("WAV", &["wav"])
                            .pick_file()
                        {
                            let name = workspaces::ReferenceFile::inspect(path.clone())?;
                            self.job = Some(Job::Analysis(
                                worker.spawn(move || {
                                    analyze_reference(&path, || stop.load(Ordering::Relaxed))
                                })?,
                                Measurement::Reference(name),
                                cancel,
                            ));
                            self.set_status("Measuring reference WAV");
                        }
                    }
                    MasterAction::ListenMix | MasterAction::ListenReference => {
                        let [mix_gain, ref_gain] = self
                            .master
                            .matched_gains(project.session().revision)
                            .context("Measure both the current project and reference first")?;
                        let (reference, _) = self.master.reference.as_ref().unwrap();
                        reference.check()?;
                        ensure!(
                            self.routing.format(Input::OutputLoopback)?.2 >= 2,
                            "Matched monitoring requires a stereo output"
                        );
                        self.job =
                            Some(Job::Audition(if matches!(which, MasterAction::ListenMix) {
                                self.routing.audition_mix(
                                    project.root().to_owned(),
                                    project.timeline(0)?,
                                    mix_gain,
                                )?
                            } else {
                                self.routing
                                    .audition_file(reference.path.clone(), ref_gain)?
                            }));
                        self.set_status("Playing level-matched audition");
                    }
                    MasterAction::Export => {
                        let gain = self
                            .master
                            .gain(project.session().revision)
                            .context("Analyze the current mix first")?;
                        if let Some(path) = FileDialog::new()
                            .set_parent(frame)
                            .set_title("Export leveled WAV")
                            .set_file_name(format!("{} Leveled.wav", project.session().name))
                            .add_filter("WAV", &["wav"])
                            .save_file()
                        {
                            self.export(project.timeline(0)?, path, gain)?;
                        }
                    }
                    MasterAction::Cancel => {}
                }
            }
            Action::Open => {
                if let Some(path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Open MUSBRY project")
                    .add_filter(
                        "MUSBRY and OpenLab projects",
                        &[Project::EXTENSION, Project::LEGACY_EXTENSION],
                    )
                    .pick_file()
                {
                    self.open(&path)?;
                }
            }
            Action::ProjectKey(key) => {
                let project = self.project.as_mut().context("Project is closed")?;
                project.edit(|song| {
                    song.key = key;
                    Ok(())
                })?;
                self.set_status(key.map_or_else(
                    || "Project key cleared".into(),
                    |key| format!("Project key · {}", key.label()),
                ));
            }
            Action::Save => {
                self.project
                    .as_mut()
                    .context("Create or open a project first")?
                    .save()?;
                self.set_status("Project saved");
            }
            Action::Undo | Action::Redo => {
                let project = self
                    .project
                    .as_mut()
                    .context("Create or open a project first")?;
                let undo = matches!(action, Action::Undo);
                project.step_history(undo)?;
                let tracks = &project.session().tracks;
                self.clips.retain(|id| {
                    tracks
                        .iter()
                        .any(|track| track.clips.iter().any(|clip| clip.id == *id))
                });
                if let Some(clip) = self.clips.primary()
                    && let Some(track) = tracks
                        .iter()
                        .find(|track| track.clips.iter().any(|item| item.id == clip))
                {
                    self.selected_track = Some(track.id);
                }
                self.selected_track = self
                    .selected_track
                    .filter(|id| tracks.iter().any(|track| track.id == *id));
                self.drag = None;
                self.set_status(if undo { "Edit undone" } else { "Edit redone" });
            }
            Action::CopyTrack(_) | Action::CopyClips => {
                let project = self.project.as_ref().context("Project is closed")?;
                let tracks = &project.session().tracks;
                let (item, message) = if let Action::CopyTrack(id) = action {
                    let track = tracks
                        .iter()
                        .find(|track| track.id == id)
                        .context("Track is missing")?;
                    (
                        ClipboardItem::Track(Box::new(track.clone())),
                        "Track copied",
                    )
                } else {
                    let batch = project.session().copy_clips(self.clips.ids())?;
                    let message = if batch.count() == 1 {
                        "Clip copied"
                    } else {
                        "Clips copied"
                    };
                    (ClipboardItem::Clips(batch), message)
                };
                let copy = ArrangementClipboard {
                    project: project.session().id,
                    token: Uuid::new_v4(),
                    item,
                };
                ctx.copy_text(copy.marker());
                self.clipboard = Some(copy);
                self.set_status(message);
            }
            Action::Paste { track, at } => {
                let project = self.project.as_mut().context("Project is closed")?;
                let stored = self
                    .clipboard
                    .as_ref()
                    .filter(|copy| copy.project == project.session().id)
                    .context("Copy a clip or track in this project first")?;
                let message = match &stored.item {
                    ClipboardItem::Track(source) => {
                        let id = project.edit(|session| {
                            Ok(session.paste_track(source.as_ref().clone(), track))
                        })?;
                        self.selected_track = Some(id);
                        self.clips.clear();
                        "Track pasted"
                    }
                    ClipboardItem::Clips(batch) => {
                        let track = track.context("Select a destination audio track")?;
                        let ids = project.edit(|session| session.paste_clips(batch, track, at))?;
                        self.selected_track = Some(track);
                        self.clips.replace_pasted(ids);
                        if batch.count() == 1 {
                            "Clip pasted"
                        } else {
                            "Clips pasted"
                        }
                    }
                };
                self.drag = None;
                self.set_status(message);
            }
            Action::DuplicateTrack(id) => {
                let project = self.project.as_mut().context("Project is closed")?;
                let new_id = project.edit(|session| session.duplicate_track(id))?;
                self.selected_track = Some(new_id);
                self.clips.clear();
                self.drag = None;
                self.set_status("Track duplicated");
            }
            Action::BeginRename(id) => {
                let track = self
                    .project
                    .as_ref()
                    .context("Project is closed")?
                    .session()
                    .tracks
                    .iter()
                    .find(|track| track.id == id)
                    .context("Track is missing")?;
                self.rename = Some(TrackName {
                    track: id,
                    draft: track.name.clone(),
                    focus: true,
                });
            }
            Action::FinishRename => {
                let name = self.rename.as_ref().context("Choose a track to rename")?;
                self.project
                    .as_mut()
                    .context("Project is closed")?
                    .edit(|song| song.rename_track(name.track, &name.draft))?;
                self.rename = None;
                self.set_status("Track renamed");
            }
            Action::ReorderTrack(id, slot) => {
                let project = self.project.as_mut().context("Project is closed")?;
                project.edit(|session| session.reorder_track(id, slot))?;
                self.set_status("Track moved");
            }
            Action::DeleteTrack(id) => {
                let project = self.project.as_mut().context("Project is closed")?;
                project.edit(|session| session.remove_track(id))?;
                self.selected_track = None;
                self.clips.clear();
                self.drag = None;
                self.set_status("Track deleted");
            }
            Action::DeleteClips => {
                let project = self.project.as_mut().context("Project is closed")?;
                let ids = self.clips.ids();
                project.edit(|session| {
                    for &id in ids {
                        let track = session
                            .tracks
                            .iter()
                            .find(|track| track.clips.iter().any(|clip| clip.id == id))
                            .context("A selected clip is missing")?;
                        ensure!(
                            track.accepts_audio(),
                            "Unfreeze selected tracks to delete their clips"
                        );
                        session.remove_clip(id)?;
                    }
                    Ok(())
                })?;
                let message = if ids.len() == 1 {
                    "Clip deleted"
                } else {
                    "Clips deleted"
                };
                self.clips.clear();
                self.selected_track = None;
                self.drag = None;
                self.set_status(message);
            }
            Action::Play => {
                let project = self
                    .project
                    .as_ref()
                    .context("Create or open a project first")?;
                let start = if self.cursor < project.session().end() {
                    self.cursor
                } else {
                    0
                };
                ensure!(project.session().end() > 0, "Add audio or notes to play");
                let mix = project.live_timeline(&self.record_mutes)?;
                let op = self
                    .routing
                    .play_live(project.root().to_owned(), mix, start, false)?;
                self.job = Some(Job::Play(op));
                self.set_status("Playing");
            }
            Action::Record => {
                self.drum_preview = None;
                let project = self
                    .project
                    .as_ref()
                    .context("Create or open a project first")?;
                let target = project.next_asset()?;
                let rate = project.session().sample_rate;
                let remaining = MAX_TIMELINE_FRAMES - self.cursor;
                ensure!(
                    remaining > 0,
                    "Move the playhead earlier to start a recording"
                );
                let duration =
                    Duration::from_nanos((remaining * 1_000_000_000).div_ceil(u64::from(rate)));
                let options = CaptureOptions {
                    duration,
                    input: Input::Default,
                };
                // Release preview streams before the recording owns the mic and output.
                self.input_monitor = None;
                let mix = project.live_timeline(&self.record_mutes)?;
                let track = recording_track(project, self.selected_track);
                let settings = MonitorSettings {
                    tuning: self.vocal.tune_settings(project.session().key),
                    gain: monitor_gain(self.monitor_db, self.monitor_enabled),
                    inserts: monitored_inserts(track, self.monitor_enabled && self.monitor_fx),
                };
                let mut backing = self.routing.record_with_rack(
                    project.root().to_owned(),
                    mix,
                    self.cursor,
                    settings,
                    self.cursor < project.session().end(),
                )?;
                let op = backing.record(target.path, options, rate)?;
                let name = format!("Take {}", &target.id.simple().to_string()[..6]);
                self.job = Some(Job::Record(
                    op,
                    Take {
                        id: target.id,
                        start: self.cursor,
                        track: track.map(|track| track.id),
                        name,
                    },
                    Some(backing),
                ));
                self.set_status(if self.routing.input_id.is_some() {
                    "Recording from the selected audio input"
                } else {
                    "Recording from the Windows default input"
                });
            }
            Action::Import => {
                if let Some(path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Import WAV")
                    .add_filter("WAV audio", &["wav"])
                    .pick_file()
                {
                    self.import(path)?;
                }
            }
            Action::Dropped(path) => {
                let extension = path
                    .extension()
                    .and_then(|x| x.to_str())
                    .unwrap_or_default();
                if extension.eq_ignore_ascii_case("wav") {
                    self.import(path)?;
                } else if extension.eq_ignore_ascii_case("mid")
                    || extension.eq_ignore_ascii_case("midi")
                {
                    self.import_midi(path)?;
                } else {
                    anyhow::bail!("Choose a WAV or Standard MIDI File");
                }
            }
            Action::MidiImport => {
                if let Some(path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Import MIDI")
                    .add_filter("Standard MIDI File", &["mid", "midi"])
                    .pick_file()
                {
                    self.import_midi(path)?;
                }
            }
            Action::MidiExport => {
                let project = self
                    .project
                    .as_ref()
                    .context("Create or open a project first")?;
                if let Some(mut path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Export MIDI")
                    .set_file_name(format!("{}.mid", project.session().name))
                    .add_filter("Standard MIDI File", &["mid", "midi"])
                    .save_file()
                {
                    if path.extension().is_none_or(|ext| {
                        !ext.eq_ignore_ascii_case("mid") && !ext.eq_ignore_ascii_case("midi")
                    }) {
                        path.set_extension("mid");
                    }
                    let session = project.session().clone();
                    self.job = Some(Job::MidiExport(
                        thread::Builder::new()
                            .name("openlab-midi-export".into())
                            .spawn(move || openlab_midi::export(&session, &path))?,
                    ));
                    self.set_status("Writing MIDI file");
                }
            }
            Action::Export => {
                let project = self
                    .project
                    .as_ref()
                    .context("Create or open a project first")?;
                let timeline = project.timeline(0)?;
                if let Some(path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Export stereo WAV")
                    .set_file_name(format!("{} Mix.wav", project.session().name))
                    .add_filter("WAV audio", &["wav"])
                    .save_file()
                {
                    self.export(timeline, path, 0.0)?;
                }
            }
            Action::Freeze(track) => {
                let project = self.project.as_ref().context("Project is closed")?;
                let timeline = project.freeze_timeline(track)?;
                let target = project.next_asset()?;
                let id = target.id;
                self.job = Some(Job::Freeze(
                    thread::Builder::new()
                        .name("openlab-freeze".into())
                        .spawn(move || export_wav(timeline, &target.path))?,
                    track,
                    id,
                ));
                self.set_status("Rendering track freeze");
            }
            Action::Thaw(id) => {
                self.project
                    .as_mut()
                    .context("Project is closed")?
                    .edit(|session| {
                        session
                            .tracks
                            .iter_mut()
                            .find(|track| track.id == id)
                            .context("Track is missing")?
                            .frozen = None;
                        Ok(())
                    })?;
                self.set_status("Original sources and inserts restored");
            }
            Action::AddTrack(kind) => {
                let project = self
                    .project
                    .as_mut()
                    .context("Create or open a project first")?;
                let id = project.edit(|session| {
                    let name = match kind {
                        TrackKind::Audio => "Audio",
                        TrackKind::Bus => "Bus",
                        TrackKind::Synth => "Synth",
                        TrackKind::Drums => "Drums",
                    };
                    let mut track = Track::new(format!("{name} {}", session.tracks.len() + 1));
                    track.kind = kind;
                    if kind == TrackKind::Drums {
                        track.drum_channels = Some(openlab_core::DrumChannel::defaults(&[]));
                    }
                    let id = track.id;
                    session.tracks.push(track);
                    Ok(id)
                })?;
                self.selected_track = Some(id);
                self.clips.clear();
                self.editors.midi = kind.has_notes();
                self.set_status("Track added");
            }
            Action::Recover => {
                let id = *self.recovered.first().context("No readable recovery WAV")?;
                self.attach(Take {
                    id,
                    start: self.cursor,
                    track: None,
                    name: "Recovered take".into(),
                })?;
                self.set_status("Recovered take added");
            }
            Action::Stop => unreachable!(),
        }
        Ok(())
    }

    fn import_midi(&mut self, path: PathBuf) -> Result<()> {
        let rate = self
            .project
            .as_ref()
            .context("Create or open a project first")?
            .session()
            .sample_rate;
        let start = self.cursor;
        self.job = Some(Job::MidiImport(
            thread::Builder::new()
                .name("openlab-midi-import".into())
                .spawn(move || openlab_midi::import(&path, rate, start))?,
        ));
        self.set_status("Reading MIDI notes");
        Ok(())
    }

    fn import(&mut self, path: PathBuf) -> Result<()> {
        let project = self
            .project
            .as_ref()
            .context("Create or open a project first")?;
        let target = project.next_asset()?;
        let id = target.id;
        let name = path.file_stem().map_or_else(
            || "Audio".into(),
            |name| name.to_string_lossy().into_owned(),
        );
        let analyze = !project.session().first_wav_import_done;
        let worker = thread::Builder::new()
            .name("openlab-import".into())
            .spawn(move || {
                target.import(&path)?;
                if !analyze {
                    return Ok(ImportAnalysis::Skipped);
                }
                Ok(match openlab_engine::analyze_audio_identity(&target.path) {
                    Ok(estimate) => ImportAnalysis::Estimated(estimate),
                    Err(error) => ImportAnalysis::Unavailable(format!("{error:#}")),
                })
            })?;
        self.job = Some(Job::Import(
            worker,
            Take {
                id,
                start: self.cursor,
                track: None,
                name,
            },
        ));
        self.set_status(if analyze {
            "Importing WAV and estimating tempo and key"
        } else {
            "Preparing WAV for the project"
        });
        Ok(())
    }

    fn export(
        &mut self,
        timeline: openlab_project::Timeline,
        mut path: PathBuf,
        gain: f64,
    ) -> Result<()> {
        if path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("wav"))
        {
            path.set_extension("wav");
        }
        let destination = path.clone();
        let worker = thread::Builder::new()
            .name("openlab-export".into())
            .spawn(move || export_wav_with_gain(timeline, &destination, gain))?;
        self.job = Some(Job::Export(worker, path));
        self.set_status("Rendering stereo WAV");
        Ok(())
    }

    fn attach(&mut self, take: Take) -> Result<()> {
        let project = self.project.as_mut().context("Project is closed")?;
        let clip = project.attach(take.id, take.name, take.track, take.start)?;
        self.select_attached(take.id, clip);
        Ok(())
    }

    fn select_attached(&mut self, asset: Uuid, clip: Uuid) {
        self.clips.select(clip);
        self.selected_track = self
            .project
            .as_ref()
            .expect("A clip can only have been attached to an open project")
            .session()
            .tracks
            .iter()
            .find(|track| track.clips.iter().any(|item| item.id == clip))
            .map(|track| track.id);
        self.recovered.retain(|id| *id != asset);
    }

    fn complete(&mut self, job: Job) -> Result<()> {
        match job {
            Job::PitchScan(job, id) => {
                let analysis = job
                    .join()
                    .map_err(|_| anyhow::anyhow!("Pitch analysis worker stopped"))??;
                let count = analysis.regions.len();
                let project_key = self
                    .project
                    .as_ref()
                    .and_then(|project| project.session().key);
                let result = self.vocal.loaded(id, analysis, project_key);
                self.set_status(format!(
                    "Pitch analysis complete · {count} regions · {result}"
                ));
            }
            Job::Processed(job, id, target, name) => {
                job.join()
                    .map_err(|_| anyhow::anyhow!("Audio render worker stopped"))??;
                self.project
                    .as_mut()
                    .context("Project closed")?
                    .attach_processed(id, target.id, name.clone())?;
                self.set_status(format!("{name} rendered to clip"));
            }
            Job::Denoise(job, render) => {
                let result = job
                    .join()
                    .map_err(|_| anyhow::anyhow!("Denoise worker stopped"))?;
                if render.cancel.load(Ordering::Relaxed) {
                    self.set_status("Denoise cancelled");
                } else {
                    let files = result?;
                    self.project
                        .as_mut()
                        .context("Project closed")?
                        .attach_denoised(
                            render.clip,
                            render.dry.id,
                            render.processed.as_ref().map(|target| target.id),
                        )?;
                    files.attach();
                    self.set_status("Denoise applied");
                }
            }
            Job::PluginScan(job, path) => {
                let details = job
                    .join()
                    .map_err(|_| anyhow::anyhow!("Plugin scanner stopped"))??;
                self.plugins.add(crate::plugins::Plugin { path, details })?;
                self.set_status("Plugin imported");
            }
            Job::Analysis(handle, source, cancel) => {
                let result = handle
                    .join()
                    .map_err(|_| anyhow::anyhow!("Analysis worker stopped"))?;
                if cancel.load(Ordering::Relaxed) {
                    self.set_status("Analysis cancelled");
                } else {
                    let m = result?;
                    match source {
                        Measurement::Mix(rev) => self.master.mix = Some((rev, m)),
                        Measurement::Reference(name) => self.master.reference = Some((name, m)),
                    };
                    self.set_status("Measurement complete");
                }
            }
            Job::Melody(job, cancel) => {
                let result = job
                    .join()
                    .map_err(|_| anyhow::anyhow!("Melody worker stopped"))?;
                if cancel.load(Ordering::Relaxed) {
                    self.set_status("Melody extraction cancelled");
                } else {
                    let notes = result?;
                    let count = notes.len();
                    if count == 0 {
                        self.set_status("No sustained pitched notes found in this clip");
                    } else {
                        let mut track = Track::new("Extracted melody".into());
                        track.kind = TrackKind::Synth;
                        track.notes = notes;
                        let id = track.id;
                        self.project
                            .as_mut()
                            .context("Project is closed")?
                            .edit(|s| {
                                s.tracks.push(track);
                                Ok(())
                            })?;
                        self.selected_track = Some(id);
                        self.clips.clear();
                        self.editors.midi = true;
                        self.page = Page::Arrange;
                        self.set_status(format!("Melody extracted · {count} notes"));
                    }
                }
            }
            Job::Audition(op) => {
                op.wait()?;
                self.set_status("Audition ended");
            }
            Job::Record(op, take, backing) => {
                if let Some(backing) = backing {
                    backing.stop();
                }
                self.record_mutes.clear();
                let report = op.wait()?;
                self.attach(take)?;
                self.set_status(format!(
                    "Recording saved · {:.2} s · peak {:.3}",
                    report.frames as f64 / f64::from(report.sample_rate),
                    report.peak
                ));
            }
            Job::Play(op) => {
                self.cursor = op.position();
                op.wait()?;
                self.set_status("Playback ended");
            }
            Job::DrumImport(worker, sample) => {
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("Drum sample import worker stopped"))??;
                let attached = self
                    .project
                    .as_mut()
                    .context("Project closed")?
                    .attach_drum_sample(sample.track, sample.replace, sample.asset, sample.name);
                let key = match attached {
                    Ok(key) => key,
                    Err(error) => {
                        std::fs::remove_file(sample.media_path).with_context(|| {
                            format!("{error:#}. Could not remove the rejected drum import")
                        })?;
                        return Err(error);
                    }
                };
                self.editors.drum.selected = Some((sample.track, key));
                self.set_status("Drum sample loaded");
            }
            Job::Import(worker, take) => {
                let measured = worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("Import worker panicked"))??;
                let (tempo, key, message) = match measured {
                    ImportAnalysis::Skipped => (None, None, "WAV imported".into()),
                    ImportAnalysis::Unavailable(error) => (
                        None,
                        None,
                        format!("WAV imported · Analysis unavailable · {error}"),
                    ),
                    ImportAnalysis::Estimated(estimate) => {
                        let mut result = vec!["WAV imported".to_owned()];
                        if let Some(tempo) = estimate.tempo {
                            result.push(format!(
                                "{} BPM{}",
                                tempo.bpm,
                                if tempo.tentative { " (guess)" } else { "" }
                            ));
                        } else {
                            result.push("Tempo unclear".into());
                        }
                        if let Some(key) = estimate.key {
                            result.push(format!(
                                "{}{}",
                                key.key.label(),
                                if key.tentative { " (guess)" } else { "" }
                            ));
                        } else {
                            result.push("Key unclear".into());
                        }
                        (
                            estimate.tempo.map(|tempo| tempo.bpm),
                            estimate.key.map(|key| key.key),
                            result.join(" · "),
                        )
                    }
                };
                let clip = self
                    .project
                    .as_mut()
                    .context("Project closed")?
                    .attach_import(take.id, take.name, take.start, tempo, key)?;
                self.select_attached(take.id, clip);
                self.set_status(message);
            }
            Job::Export(worker, path) => {
                let report = worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("Export worker panicked"))??;
                let warning = if report.peak > 1.0 {
                    " · peaks exceed 0 dBFS"
                } else {
                    ""
                };
                self.set_status(format!(
                    "WAV exported · {:.2} s{warning} · {}",
                    report.frames as f64 / f64::from(report.sample_rate),
                    path.display()
                ));
            }
            Job::MidiImport(worker) => {
                let tracks = worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("MIDI import worker panicked"))??;
                let count = tracks.len();
                self.selected_track = tracks.first().map(|track| track.id);
                self.clips.clear();
                self.project
                    .as_mut()
                    .context("Project is closed")?
                    .edit(|session| {
                        session.tracks.extend(tracks);
                        Ok(())
                    })?;
                self.set_status(format!("MIDI imported · {count} track(s)"));
            }
            Job::MidiExport(worker) => {
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("MIDI export worker panicked"))??;
                self.set_status("MIDI exported");
            }
            Job::Freeze(worker, track, id) => {
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("Freeze worker panicked"))??;
                self.project
                    .as_mut()
                    .context("Project is closed")?
                    .complete_freeze(track, id)?;
                self.set_status("Track frozen");
            }
        }
        Ok(())
    }

    fn sync_monitor(&mut self) -> Result<()> {
        let Some(project) = &self.project else {
            return Ok(());
        };
        let target = match &self.job {
            Some(Job::Record(_, take, _)) => take.track,
            _ => self.selected_track,
        };
        let settings = MonitorSettings {
            tuning: self.vocal.tune_settings(project.session().key),
            gain: monitor_gain(self.monitor_db, self.monitor_enabled),
            inserts: monitored_inserts(
                recording_track(project, target),
                self.monitor_enabled && self.monitor_fx,
            ),
        };
        if let Some(Job::Record(_, _, backing)) = &self.job {
            if let Some(playback) = backing {
                playback.update_monitor(settings.tuning, settings.gain);
                playback.update_monitor_rack(settings.inserts);
            }
        } else if self.monitor_enabled {
            if let Some(preview) = &self.input_monitor {
                preview.update(settings.tuning, settings.gain);
                preview.update_rack(settings.inserts);
            } else {
                self.input_monitor = Some(self.routing.monitor_with_rack(settings)?);
            }
        } else {
            self.input_monitor = None;
        }
        Ok(())
    }

    fn transport_frame(&self) -> Frame {
        match &self.job {
            Some(Job::Play(op)) => op.position(),
            Some(Job::Record(op, take, _)) => take.start + op.frames(),
            _ => self.cursor,
        }
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.applied_theme != Some(self.theme) {
            crate::apply_theme(ctx, self.theme);
            self.applied_theme = Some(self.theme);
        }
        let colors = self.theme.colors();
        let chrome = colors.chrome();
        if self
            .drum_preview
            .as_ref()
            .is_some_and(Operation::is_finished)
            && let Err(error) = self.drum_preview.take().unwrap().wait()
        {
            self.fail(error);
        }
        if self.drum_preview.is_some() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if self.job.as_ref().is_some_and(Job::finished) {
            let job = self.job.take().unwrap();
            if let Err(error) = self.complete(job) {
                if let Some(project) = &self.project
                    && let Ok(takes) = project.recovery_takes()
                {
                    self.recovered = takes;
                }
                self.fail(error);
            }
        }
        if let Some(Job::Record(_, take, backing)) = &mut self.job
            && backing.as_ref().is_some_and(LivePlayback::is_finished)
            && let Err(error) = backing.take().unwrap().wait()
            && (self.monitor_enabled
                || self
                    .project
                    .as_ref()
                    .is_some_and(|p| take.start < p.session().end()))
        {
            self.fail(error.context("Recording output stopped. The input is still recording"));
        }
        if self
            .input_monitor
            .as_ref()
            .is_some_and(InputMonitor::is_finished)
        {
            self.monitor_enabled = false;
            if let Err(error) = self.input_monitor.take().unwrap().wait() {
                self.fail(error.context("Live OpenTune could not monitor the microphone"));
            }
        }
        if self.monitor_enabled {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        let busy = self.job.is_some();
        let playing = matches!(self.job, Some(Job::Play(_)));
        let recording = matches!(self.job, Some(Job::Record(..)));
        let editing_blocked = busy && !playing;
        let mix_blocked = editing_blocked && !recording;
        let live_monitor = match &self.job {
            Some(Job::Record(_, _, playback)) => {
                playback.as_ref().and_then(LivePlayback::monitor_status)
            }
            _ => self.input_monitor.as_ref().map(InputMonitor::status),
        };
        let starting_bpm = self
            .project
            .as_ref()
            .map(|project| project.session().tempo_bpm);
        if let Some(bpm) = starting_bpm {
            self.editors.bpm = bpm;
        }
        let previous_revision = self
            .project
            .as_ref()
            .map(|project| project.session().revision);
        let previous_mutes = recording.then(|| self.record_mutes.clone());
        if busy {
            ctx.request_repaint_after(Duration::from_millis(30));
            if ctx.input(|input| input.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.set_status(
                    "Stop playback or recording, or wait for the file operation to finish",
                );
            }
        }
        let release = 10.0_f32.powf(-24.0 * ctx.input(|i| i.stable_dt) / 20.0);
        let meter = |old: [f32; 2], fresh: [f32; 2]| {
            [
                fresh[0].max(old[0] * release),
                fresh[1].max(old[1] * release),
            ]
        };
        self.meter = match &self.job {
            Some(Job::Audition(op) | Job::Record(op, ..)) => meter(self.meter, op.take_levels()),
            Some(Job::Play(op)) => meter(self.meter, op.take_levels()),
            _ => self
                .drum_preview
                .as_ref()
                .map_or([0.; 2], |op| meter(self.meter, op.take_levels())),
        };
        self.backing_meter = match &self.job {
            Some(Job::Record(_, _, Some(op))) => meter(self.backing_meter, op.take_levels()),
            _ => [0.; 2],
        };
        let cursor = self.transport_frame();
        let mut seek_to = cursor;
        let mut action = None;
        let settings_open = self.audio_panel.is_some() || self.rename.is_some();
        if !settings_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::S))
            && self.project.is_some()
        {
            action = Some(Action::Save);
        }
        let editing_text = ctx
            .memory(|memory| memory.focused())
            .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some());
        if !settings_open && self.project.is_some() && !editing_text && !editing_blocked {
            if ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Z)
            }) {
                action = Some(Action::Redo);
            } else if ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Z))
            {
                action = Some(Action::Undo);
            } else if matches!(self.page, Page::Arrange | Page::Console)
                && self.drag.is_none()
                && let Some(track) = self.selected_track
                && !self.editors.drum_roll.is_open_for(track)
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
            {
                action = Some(if self.clips.ids().is_empty() {
                    Action::DeleteTrack(track)
                } else {
                    Action::DeleteClips
                });
            } else if matches!(self.page, Page::Arrange | Page::Console)
                && let Some(track) = self.selected_track
                && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F2))
            {
                action = Some(Action::BeginRename(track));
            }
        }
        if !settings_open
            && action.is_none()
            && !editing_text
            && !editing_blocked
            && self.drag.is_none()
            && matches!(self.page, Page::Arrange | Page::Console)
            && self
                .selected_track
                .is_none_or(|track| !self.editors.drum_roll.is_open_for(track))
            && let Some(project) = &self.project
        {
            let copy = if self.clips.ids().is_empty() {
                self.selected_track.map(Action::CopyTrack)
            } else {
                Some(Action::CopyClips)
            };
            let stored = self
                .clipboard
                .as_ref()
                .filter(|copy| copy.project == project.session().id);
            let marker = stored.map(ArrangementClipboard::marker);
            action = ctx.input_mut(|input| {
                let event = input.events.iter().position(|event| match event {
                    egui::Event::Copy => copy.is_some(),
                    egui::Event::Paste(text) => marker.as_ref() == Some(text),
                    _ => false,
                })?;
                match input.events.remove(event) {
                    egui::Event::Copy => copy,
                    egui::Event::Paste(_) => {
                        let mut track = self.selected_track;
                        if self.clips.ids().len() > 1
                            && matches!(
                                stored.map(|copy| &copy.item),
                                Some(ClipboardItem::Clips(batch)) if batch.count() > 1
                            )
                        {
                            // With a group still selected, paste back into its top lane by default.
                            track = project
                                .session()
                                .tracks
                                .iter()
                                .find(|lane| {
                                    lane.clips
                                        .iter()
                                        .any(|clip| self.clips.ids().contains(&clip.id))
                                })
                                .map(|lane| lane.id)
                                .or(track);
                        }
                        Some(Action::Paste { track, at: cursor })
                    }
                    _ => None,
                }
            });
        }
        if !settings_open
            && !ctx.wants_keyboard_input()
            && self.project.is_some()
            && ctx.input(|input| input.key_pressed(egui::Key::Space))
        {
            action = Some(if busy { Action::Stop } else { Action::Play });
        }
        egui::TopBottomPanel::top("studio_header")
            .frame(
                egui::Frame::new()
                    .fill(chrome.map_or(colors.surface, |c| c.fill))
                    .inner_margin(egui::Margin::symmetric(10, 3)),
            )
            .show(ctx, |ui| {
                if let Some(chrome) = chrome {
                    chrome.apply(ui);
                }
                let (bar, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 37.),
                    egui::Sense::hover(),
                );
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(bar)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        mark(ui);
                        ui.label(RichText::new(crate::APP_NAME).size(19.0).strong());
                    },
                );
                if let Some(project) = &self.project {
                    let title = if project.is_dirty() {
                        format!("{} *", project.session().name)
                    } else {
                        project.session().name.clone()
                    };
                    let title_area = egui::Rect::from_x_y_ranges(
                        bar.left() + 112. ..=bar.right() - 442.,
                        bar.y_range(),
                    );
                    let width = title_area.width().clamp(0., 290.);
                    let center = bar
                        .center()
                        .x
                        .min(title_area.right() - width / 2.)
                        .max(title_area.left() + width / 2.);
                    ui.put(
                        egui::Rect::from_center_size(
                            egui::pos2(center, bar.center().y),
                            egui::vec2(width, bar.height()),
                        ),
                        egui::Label::new(RichText::new(title).strong()).truncate(),
                    )
                    .on_hover_text(&project.session().name);
                }
                ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("Theme", |ui| {
                            for (theme, name) in design::THEMES {
                                let choice = ui
                                    .horizontal(|ui| {
                                        let (swatch, _) = ui.allocate_exact_size(
                                            egui::vec2(10., 14.),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            swatch.center(),
                                            4.,
                                            theme.colors().accent,
                                        );
                                        ui.selectable_label(self.theme == theme, name).clicked()
                                    })
                                    .inner;
                                if choice {
                                    self.theme = theme;
                                    match theme.save() {
                                        Ok(()) => self.set_status(format!("{name} theme applied")),
                                        Err(e) => self.fail(e),
                                    }
                                    ui.close();
                                }
                            }
                        });
                        if ui
                            .add_enabled(!busy, egui::Button::new("Audio settings"))
                            .on_disabled_hover_text("Stop the transport to change audio devices")
                            .clicked()
                        {
                            self.audio_panel =
                                Some(crate::audio_settings::Panel::new(&self.routing));
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new("Open project"))
                            .clicked()
                        {
                            action = Some(Action::Open);
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new("New project"))
                            .clicked()
                        {
                            action = Some(Action::New);
                        }
                        if ui
                            .add_enabled(
                                (!editing_blocked || recording) && self.project.is_some(),
                                egui::Button::new("Save"),
                            )
                            .clicked()
                        {
                            action = Some(Action::Save);
                        }
                        if let Some(project) = &self.project {
                            if ui
                                .add_enabled(
                                    !editing_blocked && project.can_redo(),
                                    egui::Button::new("Redo"),
                                )
                                .clicked()
                            {
                                action = Some(Action::Redo);
                            }
                            if ui
                                .add_enabled(
                                    !editing_blocked && project.can_undo(),
                                    egui::Button::new("Undo"),
                                )
                                .clicked()
                            {
                                action = Some(Action::Undo);
                            }
                        }
                    });
                });
            });
        if let Some(project) = &mut self.project {
            let has_audio = project.session().end() > 0;
            let rate = project.session().sample_rate;
            egui::TopBottomPanel::top("transport_center")
                .frame(egui::Frame::new().fill(chrome.map_or(colors.canvas, |c| c.fill)).inner_margin(egui::Margin::symmetric(10, 5)))
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (bar, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 36.0), egui::Sense::hover(),
                    );
                    let middle = egui::Rect::from_center_size(bar.center(), egui::vec2(259.0, bar.height()));
                    let left = egui::Rect::from_min_max(bar.min, egui::pos2(middle.left() - 8.0, bar.bottom()));
                    let right = egui::Rect::from_min_max(egui::pos2(middle.right() + 8.0, bar.top()), bar.max);
                    let row = |rect| egui::UiBuilder::new().max_rect(rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center));
                    ui.scope_builder(row(left), |ui| {
                        if let Some(chrome) = chrome {
                            chrome.apply(ui);
                        }
                        if ui.selectable_label(self.bars, "Bars").clicked() {
                            self.bars = !self.bars;
                        }
                        ui.add_enabled_ui(!editing_blocked, |ui| {
                            let tempo = ui.add(egui::DragValue::new(&mut self.editors.bpm).range(40..=240).suffix(" BPM"))
                                .on_hover_text("Project tempo. Audio and existing notes keep their timeline positions.");
                            ui.ctx().accesskit_node_builder(tempo.id, |node| node.set_label("Project tempo"));
                            let key = project.session().key;
                            let key_menu = egui::ComboBox::from_id_salt("project_key")
                                .width(76.).height(355.)
                                .selected_text(key.map_or_else(|| "Key".into(), MusicalKey::label))
                                .show_ui(ui, |ui| {
                                    if ui.selectable_label(key.is_none(), "No project key").clicked() {
                                        action = Some(Action::ProjectKey(None));
                                        ui.close();
                                    }
                                    for mode in [KeyMode::Major, KeyMode::Minor] {
                                        for root in 0..12 {
                                            let choice = MusicalKey { root, mode };
                                            if ui.selectable_label(key == Some(choice), choice.label()).clicked() {
                                                action = Some(Action::ProjectKey(Some(choice)));
                                                ui.close();
                                            }
                                        }
                                    }
                                }).response.on_hover_text("Project key");
                            ui.ctx().accesskit_node_builder(key_menu.id, |node| node.set_label("Project key"));
                        });
                        if self.bars && left.width() > 235. {
                            ui.label(RichText::new("4 / 4").monospace().color(chrome.map_or(MUTED, |c| c.muted)));
                        }
                    });
                    ui.scope_builder(row(middle), |ui| {
                        use crate::design::TransportIcon::*;
                        let output_active = playing || matches!(self.job, Some(Job::Audition(..)));
                        egui::Frame::new().fill(colors.transport()).corner_radius(10)
                            .inner_margin(egui::Margin::symmetric(5, 4)).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if design::transport(ui, Rewind, !editing_blocked, false) { seek_to = 0; }
                                    if design::transport(ui, Play, !busy && has_audio, output_active) { action = Some(Action::Play); }
                                    if design::transport(ui, Stop, recording || output_active || self.drum_preview.is_some(), false) { action = Some(Action::Stop); }
                                    if design::transport(ui, Record, !busy, recording) { action = Some(Action::Record); }
                                    ui.label(RichText::new(timeline::time_label(cursor, rate))
                                        .monospace().color(colors.accent).size(17.0));
                                });
                            });
                    });
                    ui.scope_builder(
                        egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)),
                        |ui| {
                            if let Some(chrome) = chrome {
                                chrome.apply(ui);
                            }
                            if ui.selectable_label(self.page == Page::Master, "Mastering").clicked() {
                                self.page = Page::Master;
                            }
                            if right.width() > 160.0 {
                                ui.label(RichText::new(format!("{:.1} kHz", f64::from(rate) / 1000.0))
                                    .monospace().color(chrome.map_or(MUTED, |c| c.muted)));
                            }
                        }
                    );
                });
            let edit_chrome = chrome.filter(|_| self.theme != Theme::Logistical);
            egui::TopBottomPanel::top("transport")
                .frame(egui::Frame::new().fill(edit_chrome.map_or(colors.surface, |c| c.fill)).inner_margin(egui::Margin::symmetric(10,4)))
                .show(ctx, |ui| {
                    if let Some(chrome) = edit_chrome {
                        chrome.apply(ui);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.add_enabled_ui(!editing_blocked, |ui| {
                            ui.menu_button("Add track", |ui| {
                                for (label, kind) in [
                                    ("Audio track", TrackKind::Audio),
                                    ("Bus", TrackKind::Bus),
                                    ("Synth track", TrackKind::Synth),
                                    ("Drum track", TrackKind::Drums),
                                ] {
                                    if ui.button(label).clicked() {
                                        action = Some(Action::AddTrack(kind));
                                        ui.close();
                                    }
                                }
                            });
                        });
                        ui.add_enabled_ui(!editing_blocked, |ui| {
                            ui.menu_button("Track", |ui| {
                                let tracks = &project.session().tracks;
                                if let Some((index, track)) = tracks.iter().enumerate().find(|(_, track)| Some(track.id) == self.selected_track) {
                                    if ui.button("Rename track").clicked() {
                                        action = Some(Action::BeginRename(track.id));
                                        ui.close();
                                    }
                                    if ui.button("Copy track").clicked() {
                                        action = Some(Action::CopyTrack(track.id));
                                        ui.close();
                                    }
                                    if ui.button("Duplicate track").clicked() {
                                        action = Some(Action::DuplicateTrack(track.id));
                                        ui.close();
                                    }
                                    if ui.add_enabled(index > 0, egui::Button::new("Move track up")).clicked() {
                                        action = Some(Action::ReorderTrack(track.id, index - 1));
                                        ui.close();
                                    }
                                    if ui.add_enabled(index + 1 < tracks.len(), egui::Button::new("Move track down")).clicked() {
                                        action = Some(Action::ReorderTrack(track.id, index + 2));
                                        ui.close();
                                    }
                                }
                                let has_copy = self.clipboard.as_ref().is_some_and(|copy| copy.project == project.session().id && matches!(copy.item, ClipboardItem::Track(_)));
                                if ui.add_enabled(has_copy, egui::Button::new("Paste track")).clicked() {
                                    action = Some(Action::Paste { track: self.selected_track, at: cursor });
                                    ui.close();
                                }
                            });
                        });
                        ui.add_enabled_ui(!busy, |ui| {
                            ui.menu_button("MIDI", |ui| {
                                if ui.add_enabled(self.clips.primary().is_some(),egui::Button::new("Extract melody from clip")).on_hover_text("A single pitched line, up to five minutes. Creates an editable synth track from the dry WAV.").clicked(){action=Some(Action::Melody);ui.close();}
                                if ui.button("Import MIDI").clicked() {
                                    action = Some(Action::MidiImport);
                                    ui.close();
                                }
                                if ui
                                    .add_enabled(
                                        project
                                            .session()
                                            .tracks
                                            .iter()
                                            .any(|track| !track.notes.is_empty()),
                                        egui::Button::new("Export MIDI"),
                                    )
                                    .clicked()
                                {
                                    action = Some(Action::MidiExport);
                                    ui.close();
                                }
                            });
                        });
                        if ui
                            .add_enabled(!busy, egui::Button::new("Import WAV"))
                            .clicked()
                        {
                            action = Some(Action::Import);
                        }
                        if ui
                            .add_enabled(!busy && has_audio, egui::Button::new("Export WAV"))
                            .clicked()
                        {
                            action = Some(Action::Export);
                        }
                        let monitor = ui.add_enabled(
                            !recording || live_monitor.is_some(),
                            egui::Checkbox::new(&mut self.monitor_enabled, "Live OpenTune"),
                        ).on_hover_text("Hear the input chosen in Audio settings through OpenTune before and during recording. Use headphones. The take stays dry.");
                        if monitor.changed() && self.monitor_enabled {
                            self.vocal.show_tune();
                            self.dock = Some(Dock::Pitch);
                        }
                        if self.monitor_enabled {
                            let level = ui.add_enabled(
                                !recording || live_monitor.is_some(),
                                egui::DragValue::new(&mut self.monitor_db)
                                    .range(-48.0..=0.)
                                    .fixed_decimals(0)
                                    .suffix(" dB monitor"),
                            );
                            ui.ctx().accesskit_node_builder(level.id, |node| node.set_label("Monitor level"));
                            if let Some(live) = live_monitor.filter(|status| status.ready) {
                                ui.label(RichText::new("Live OpenTune active").color(edit_chrome.map_or(colors.accent, |c| c.muted)));
                                ui.label(format!("{:.0}% live correction", live.amount * 100.));
                            }
                        }
                        let zoom = ui.label("Zoom");
                        ui.add(
                            egui::DragValue::new(&mut self.zoom)
                                .range(12.0..=240.0)
                                .suffix(" px/s"),
                        )
                        .labelled_by(zoom.id);
                        if let Some(track) = project
                            .session()
                            .tracks
                            .iter()
                            .find(|track| Some(track.id) == self.selected_track)
                            && track.kind != TrackKind::Bus
                        {
                            let frozen = track.frozen.is_some();
                            if ui
                                .add_enabled(
                                    !busy && project.session().track_end(track) > 0,
                                    egui::Button::new(if frozen {
                                        "Unfreeze"
                                    } else {
                                        "Freeze track"
                                    }),
                                )
                                .clicked()
                            {
                                action = Some(if frozen {
                                    Action::Thaw(track.id)
                                } else {
                                    Action::Freeze(track.id)
                                });
                            }
                        }
                    });
                });
        }
        let mut dock_error = None;
        if self.editors.rack {
            self.dock = Some(Dock::Effects);
            self.editors.rack = false;
        }
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(colors.surface)
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.project.is_some() {
                        for (tool, label) in [
                            (Dock::Effects, "FX rack"),
                            (Dock::Pitch, "Vocal pitch"),
                            (Dock::Plugins, "Plugins"),
                            (Dock::Clip, "Clip controls"),
                        ] {
                            if ui
                                .selectable_label(self.dock == Some(tool), label)
                                .clicked()
                            {
                                self.dock = if self.dock == Some(tool) {
                                    None
                                } else {
                                    Some(tool)
                                };
                            }
                        }
                        ui.separator();
                        for (target, name) in [
                            (Page::Arrange, "Arrangement"),
                            (Page::Console, "Mix console"),
                            (Page::Songbook, "Songbook"),
                        ] {
                            if ui.selectable_label(self.page == target, name).clicked() {
                                self.page = target;
                            }
                        }
                        ui.separator();
                    }

                    if self.project.is_some() {
                        ui.label(
                            RichText::new(if matches!(self.job, Some(Job::Record(..))) {
                                "INPUT"
                            } else {
                                "OUTPUT"
                            })
                            .monospace()
                            .size(11.)
                            .color(MUTED),
                        );
                        crate::console::meter(
                            ui,
                            self.meter,
                            102.,
                            if recording { "Input" } else { "Stereo" },
                            colors.meter_green(),
                        );
                        if matches!(self.job, Some(Job::Record(_, _, Some(_)))) {
                            ui.label(RichText::new("OUTPUT").monospace().size(11.).color(MUTED));
                            crate::console::meter(ui, self.backing_meter, 102., "Backing", colors.meter_green());
                        }
                        ui.separator();
                    }
                    if self.clips.ids().len() > 1 {
                        ui.label(format!("{} clips selected", self.clips.ids().len()));
                        ui.separator();
                    }
                    ui.add(
                        egui::Label::new(RichText::new(&self.status).color(if self.error {
                            ERROR
                        } else {
                            MUTED
                        }))
                        .truncate(),
                    )
                    .on_hover_text(&self.status);
                    if matches!(self.job, Some(Job::Melody(..)))
                        && ui.button("Cancel extraction").clicked()
                    {
                        action = Some(Action::CancelMelody);
                    }
                    if matches!(self.job, Some(Job::Denoise(..)))
                        && ui.button("Cancel denoise").clicked()
                    {
                        action = Some(Action::CancelDenoise);
                    }
                    if !self.recovered.is_empty()
                        && ui
                            .add_enabled(
                                !busy,
                                egui::Button::new(format!(
                                    "Recover take ({})",
                                    self.recovered.len()
                                )),
                            )
                            .clicked()
                    {
                        action = Some(Action::Recover);
                    }
                });
                if self.monitor_enabled {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.monitor_fx, "Monitor track FX")
                            .on_hover_text("Hear the selected audio track’s stock rack while previewing, or the take’s track while recording.");
                        if let Some(live) = live_monitor.filter(|status| status.ready) {
                            ui.small(format!("Live FX · {} active", live.active_inserts));
                            ui.separator();
                            ui.small(crate::audio_settings::live_buffers(live))
                                .on_hover_text("Device periods. Live OpenTune processing and hardware add their own delay.");
                        }
                    });
                }
            });
        if let Some(project) = &mut self.project
            && let Some(dock) = self.dock
        {
            let target_height: f32 = match dock {
                Dock::Effects => 308.,
                Dock::Pitch => 267.,
                Dock::Plugins => 185.,
                Dock::Clip => 170.,
            };
            egui::TopBottomPanel::bottom("clip_workbench")
                .exact_height(target_height.min(
                    ctx.content_rect().height() * if dock == Dock::Effects { 0.45 } else { 0.37 },
                ))
                .frame(
                    egui::Frame::new()
                        .fill(colors.surface)
                        .inner_margin(egui::Margin::symmetric(12, 6)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let title = match dock {
                            Dock::Effects => "Effects",
                            Dock::Pitch => "Vocal tools",
                            Dock::Plugins => "External plugins",
                            Dock::Clip => "Clip and track",
                        };
                        ui.label(RichText::new(title).strong());
                        if ui.button("Close panel").clicked() {
                            self.dock = None;
                        }
                        if let Some(track) = project
                            .session()
                            .tracks
                            .iter()
                            .find(|t| Some(t.id) == self.selected_track)
                        {
                            ui.separator();
                            ui.label(RichText::new(&track.name).color(MUTED));
                        }
                    });
                    let clip = project
                        .session()
                        .tracks
                        .iter()
                        .filter(|t| t.frozen.is_none())
                        .flat_map(|t| &t.clips)
                        .find(|c| Some(c.id) == self.clips.primary())
                        .map(|c| {
                            (
                                crate::vocal::ClipKey::new(
                                    c,
                                    c.frames(&project.session().assets[&c.asset]),
                                ),
                                c.processed.map(|p| p.bypass),
                                c.denoised.is_some(),
                            )
                        });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt(("dock_body", dock))
                        .auto_shrink([false, false])
                        .show(ui, |ui| match dock {
                            Dock::Effects => {
                                if let Some(track) = project.session().tracks.iter().find(|t| {
                                    Some(t.id) == self.selected_track && t.frozen.is_none()
                                }) {
                                    if let Err(e) =
                                        crate::rack::show(ui, project, track.id, editing_blocked)
                                    {
                                        dock_error = Some(e);
                                    }
                                } else {
                                    ui.label("Select an unfrozen track to edit its rack.");
                                }
                            }
                            Dock::Pitch => {
                                if let Some(c) = self.vocal.ui(
                                    ui,
                                    clip,
                                    busy,
                                    self.monitor_enabled,
                                    project.session().key,
                                ) {
                                    action = Some(Action::Vocal(c));
                                }
                            }
                            Dock::Clip => {
                                let state = timeline::Selection {
                                    cursor,
                                    busy: editing_blocked,
                                    track: self.selected_track,
                                    clips: &mut self.clips,
                                };
                                if let Err(e) =
                                    timeline::inspector(ui, project, state, &mut self.editors)
                                {
                                    dock_error = Some(e);
                                }
                            }
                            Dock::Plugins => {
                                if let Some(c) = self.plugins.ui(ui, clip.is_some(), busy) {
                                    action = Some(Action::Plugin(c));
                                }
                            }
                        });
                });
        }
        if let Some(error) = dock_error {
            self.fail(error);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(colors.workspace()).inner_margin(
                if self.project.is_some() && self.page == Page::Arrange {
                    0.0
                } else {
                    18.0
                },
            ))
            .show(ctx, |ui| {
                if let Some(project) = &mut self.project {
                    match self.page {
                        Page::Console => {
                            if let Err(e) = crate::console::show(
                                ui,
                                project,
                                &mut self.selected_track,
                                &mut self.clips,
                                &mut self.editors,
                                crate::console::View {
                                    busy: mix_blocked,
                                    colors,
                                    output_levels: if recording {
                                        self.backing_meter
                                    } else {
                                        self.meter
                                    },
                                    record_mutes: recording.then_some(&mut self.record_mutes),
                                },
                            ) {
                                self.fail(e);
                            }
                        }
                        Page::Songbook => match workspaces::songbook(
                            ui,
                            project,
                            &mut seek_to,
                            cursor,
                            editing_blocked,
                            &mut self.selected_section,
                        ) {
                            Ok(true) => action = Some(Action::Sheet),
                            Ok(false) => {}
                            Err(e) => self.fail(e),
                        },
                        Page::Master => {
                            if let Some(a) = self.master.show(
                                ui,
                                project,
                                busy,
                                matches!(self.job, Some(Job::Analysis(..))),
                            ) {
                                action = Some(Action::Master(a));
                            }
                        }
                        Page::Arrange => {
                            let state = timeline::View {
                                cursor: &mut seek_to,
                                zoom: self.zoom,
                                grid_bpm: self.bars.then_some(self.editors.bpm),
                                busy: editing_blocked,
                                importing_blocked: busy,
                                copied_clips: self
                                    .clipboard
                                    .as_ref()
                                    .filter(|copy| copy.project == project.session().id)
                                    .map_or(0, |copy| match &copy.item {
                                        ClipboardItem::Clips(batch) => batch.count(),
                                        ClipboardItem::Track(_) => 0,
                                    }),
                                record_mutes: recording.then_some(&mut self.record_mutes),
                                selected_track: &mut self.selected_track,
                                clips: &mut self.clips,
                                drag: &mut self.drag,
                                waveforms: &mut self.waves,
                                colors,
                            };
                            match timeline::arrangement(ui, project, state, &mut self.editors) {
                                Ok(Some(command)) => {
                                    action = Some(match command {
                                        timeline::Command::Import => Action::Import,
                                        timeline::Command::CopyClips => Action::CopyClips,
                                        timeline::Command::PasteClip { track, at } => {
                                            Action::Paste {
                                                track: Some(track),
                                                at,
                                            }
                                        }
                                        timeline::Command::DuplicateTrack(id) => {
                                            Action::DuplicateTrack(id)
                                        }
                                        timeline::Command::Denoise(id) => Action::Denoise(id),
                                        timeline::Command::RenameTrack(id) => {
                                            Action::BeginRename(id)
                                        }
                                    })
                                }
                                Ok(None) => {}
                                Err(e) => self.fail(e),
                            }
                        }
                    }
                } else if let Some(choice) = design::home(ui, &self.recent) {
                    action = Some(match choice {
                        HomeAction::Recent(path) => Action::Recent(path),
                        HomeAction::ClearRecent => Action::ClearRecent,
                        HomeAction::Blank => Action::New,
                        HomeAction::Open => Action::Open,
                        HomeAction::Starter => Action::Starter,
                    });
                }
                if let Some(files) = ui.input(|input| {
                    (!settings_open && !busy && self.project.is_some())
                        .then(|| input.raw.dropped_files.clone())
                }) && let Some(path) = files.into_iter().find_map(|file| file.path)
                {
                    action = Some(Action::Dropped(path));
                }
            });
        if let Some(project) = &mut self.project
            && matches!(self.page, Page::Arrange | Page::Console)
            && let Some(track) = self.selected_track
        {
            let view = editors::View {
                cursor,
                busy: editing_blocked || settings_open,
                browse_blocked: busy || settings_open,
            };
            match editors::show(
                ctx,
                project,
                track,
                view,
                &mut self.editors,
                &mut self.waves,
            ) {
                Ok(Some(command)) => action = Some(Action::Drum(command)),
                Ok(None) => {}
                Err(error) => self.fail(error),
            }
        }
        if seek_to != cursor {
            self.cursor = seek_to;
            if let Some(Job::Play(op)) = &self.job {
                op.seek(seek_to);
            }
        }
        if let Some(original) = starting_bpm
            && self.editors.bpm != original
            && let Some(project) = &mut self.project
            && let Err(error) = project.edit(|song| {
                song.tempo_bpm = self.editors.bpm;
                Ok(())
            })
        {
            self.fail(error);
        }
        if let Some(rename) = &mut self.rename
            && let Some(submit) = rename.show(ctx)
        {
            if submit {
                action = Some(Action::FinishRename);
            } else {
                self.rename = None;
            }
        }
        if let Some(action) = action
            && let Err(error) = self.execute(action, frame, ctx)
        {
            self.fail(error);
        }
        if let Some(decision) = self
            .audio_panel
            .as_mut()
            .and_then(|panel| panel.show(ctx, live_monitor))
        {
            self.audio_panel = None;
            if let crate::audio_settings::Decision::Apply(routing) = decision {
                if routing != self.routing {
                    self.drum_preview = None;
                    self.input_monitor = None;
                    self.routing = routing;
                }
                self.set_status("Audio settings saved");
            }
        }
        if let Err(error) = self.sync_monitor() {
            self.monitor_enabled = false;
            self.fail(error);
        }
        if let Some(project) = &self.project
            && (Some(project.session().revision) != previous_revision
                || previous_mutes.is_some_and(|mutes| mutes != self.record_mutes))
            && let Some(Job::Play(op) | Job::Record(_, _, Some(op))) = &self.job
        {
            match project.live_timeline(&self.record_mutes) {
                Ok(mix) => op.update(mix),
                Err(error) => self.fail(error.context("Could not update the running mix")),
            }
        }
    }
}

fn monitor_gain(db: f32, enabled: bool) -> f32 {
    if enabled { 10.0_f32.powf(db / 20.) } else { 0. }
}

fn recording_track(project: &Project, target: Option<Uuid>) -> Option<&Track> {
    project
        .session()
        .tracks
        .iter()
        .find(|track| Some(track.id) == target && track.accepts_audio())
}

fn monitored_inserts(track: Option<&Track>, enabled: bool) -> &[Insert] {
    track
        .filter(|_| enabled)
        .map_or(&[], |track| track.inserts.as_slice())
}

pub(crate) fn panel(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::new()
        .fill(ui.visuals().window_fill)
        .stroke(Stroke::new(
            1.0_f32,
            ui.visuals().widgets.inactive.bg_stroke.color,
        ))
        .corner_radius(6)
        .inner_margin(10.0)
}
