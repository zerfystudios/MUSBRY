use crate::{BORDER, CANVAS, ERROR, MUTED, PURPLE, RECORDING, SURFACE, editors, mark, timeline};
use anyhow::{Context, Result, ensure};
use eframe::egui::{self, RichText, Stroke, Vec2};
use openlab_core::{Frame, MAX_TIMELINE_FRAMES, Track, TrackKind, Uuid};
use openlab_engine::{CaptureOptions, ExportReport, Input, Operation, default_format, export_wav};
use openlab_project::Project;
use rfd::FileDialog;
use std::{
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct Studio {
    project: Option<Project>,
    job: Option<Job>,
    status: String,
    error: bool,
    recovered: Vec<Uuid>,
    cursor: Frame,
    selected_track: Option<Uuid>,
    selected_clip: Option<Uuid>,
    zoom: f32,
    drag: Option<timeline::ClipDrag>,
    editors: editors::Editors,
}

struct Take {
    id: Uuid,
    start: Frame,
    track: Option<Uuid>,
    name: String,
}

enum Job {
    Record(Operation, Take),
    Play(Operation, Frame),
    Import(JoinHandle<Result<()>>, Take),
    Export(JoinHandle<Result<ExportReport>>, PathBuf),
    MidiImport(JoinHandle<Result<Vec<Track>>>),
    MidiExport(JoinHandle<Result<()>>),
    Freeze(JoinHandle<Result<ExportReport>>, Uuid, Uuid),
}

impl Job {
    fn finished(&self) -> bool {
        match self {
            Self::Record(op, _) | Self::Play(op, _) => op.is_finished(),
            Self::Import(job, _) => job.is_finished(),
            Self::Export(job, _) | Self::Freeze(job, _, _) => job.is_finished(),
            Self::MidiImport(job) => job.is_finished(),
            Self::MidiExport(job) => job.is_finished(),
        }
    }
}

enum Action {
    New,
    Open,
    Save,
    Play,
    Stop,
    Record,
    Import,
    Export,
    AddTrack(TrackKind),
    Undo,
    Redo,
    MidiImport,
    MidiExport,
    Freeze(Uuid),
    Thaw(Uuid),
    Recover,
}

impl Studio {
    pub fn new(initial: Option<PathBuf>) -> Self {
        let mut studio = Self {
            project: None,
            job: None,
            status: "Ready".into(),
            error: false,
            recovered: Vec::new(),
            cursor: 0,
            selected_track: None,
            selected_clip: None,
            zoom: 84.0,
            drag: None,
            editors: editors::Editors::default(),
        };
        if let Some(path) = initial
            && let Err(error) = studio.open(&path)
        {
            studio.fail(error);
        }
        studio
    }

    fn set_project(&mut self, project: Project, message: &str) -> Result<()> {
        self.recovered = project.recovery_takes()?;
        self.project = Some(project);
        self.cursor = 0;
        self.selected_track = None;
        self.selected_clip = None;
        self.drag = None;
        self.editors = editors::Editors::default();
        self.set_status(message);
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

    fn execute(&mut self, action: Action, frame: &eframe::Frame) -> Result<()> {
        if matches!(action, Action::Stop) {
            if let Some(Job::Record(op, _) | Job::Play(op, _)) = &self.job {
                op.stop();
            }
            return Ok(());
        }
        if self.job.is_some() {
            return Ok(());
        }
        match action {
            Action::New => {
                if let Some(mut path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Create an OpenLab project")
                    .set_file_name("Untitled.openlab")
                    .add_filter("OpenLab project", &["openlab"])
                    .save_file()
                {
                    if path
                        .extension()
                        .is_none_or(|ext| !ext.eq_ignore_ascii_case("openlab"))
                    {
                        path.set_extension("openlab");
                    }
                    let name = path
                        .file_stem()
                        .context("Project name is missing")?
                        .to_string_lossy()
                        .into_owned();
                    let rate =
                        default_format(Input::OutputLoopback).map_or(48_000, |(_, rate, _)| rate);
                    let project = Project::create(&path, name, rate)?;
                    self.set_project(project, "Project created")?;
                }
            }
            Action::Open => {
                if let Some(path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Open Project.openlab")
                    .add_filter("OpenLab project", &["openlab"])
                    .pick_file()
                {
                    self.open(&path)?;
                }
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
                if let Some(id) = self.selected_track {
                    let exists = project.session().tracks.iter().find(|track| track.id == id);
                    if exists.is_none() {
                        self.selected_track = None;
                    }
                    if self.selected_clip.is_some_and(|clip| {
                        exists.is_none_or(|track| !track.clips.iter().any(|item| item.id == clip))
                    }) {
                        self.selected_clip = None;
                    }
                }
                self.set_status(if undo { "Edit undone" } else { "Edit redone" });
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
                let op =
                    Operation::play_timeline(project.root().to_owned(), project.timeline(start)?)?;
                self.job = Some(Job::Play(op, start));
                self.set_status("Playing");
            }
            Action::Record => {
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
                let op = Operation::record_at_rate(
                    target.path,
                    CaptureOptions {
                        duration,
                        input: Input::Default,
                    },
                    rate,
                )?;
                let name = format!("Take {}", &target.id.simple().to_string()[..6]);
                self.job = Some(Job::Record(
                    op,
                    Take {
                        id: target.id,
                        start: self.cursor,
                        track: self.selected_track.filter(|id| {
                            project.session().tracks.iter().any(|track| {
                                track.id == *id
                                    && track.kind == TrackKind::Audio
                                    && track.frozen.is_none()
                            })
                        }),
                        name,
                    },
                ));
                self.set_status("Recording from the Windows default input");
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
            Action::MidiImport => {
                let project = self
                    .project
                    .as_ref()
                    .context("Create or open a project first")?;
                if let Some(path) = FileDialog::new()
                    .set_parent(frame)
                    .set_title("Import MIDI")
                    .add_filter("Standard MIDI File", &["mid", "midi"])
                    .pick_file()
                {
                    let rate = project.session().sample_rate;
                    let start = self.cursor;
                    self.job = Some(Job::MidiImport(
                        thread::Builder::new()
                            .name("openlab-midi-import".into())
                            .spawn(move || openlab_midi::import(&path, rate, start))?,
                    ));
                    self.set_status("Reading MIDI notes");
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
                    self.export(timeline, path)?;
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
                    let id = track.id;
                    session.tracks.push(track);
                    Ok(id)
                })?;
                self.selected_track = Some(id);
                self.selected_clip = None;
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
        let worker = thread::Builder::new()
            .name("openlab-import".into())
            .spawn(move || target.import(&path))?;
        self.job = Some(Job::Import(
            worker,
            Take {
                id,
                start: self.cursor,
                track: None,
                name,
            },
        ));
        self.set_status("Copying WAV into the project");
        Ok(())
    }

    fn export(&mut self, timeline: openlab_project::Timeline, mut path: PathBuf) -> Result<()> {
        if path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("wav"))
        {
            path.set_extension("wav");
        }
        let destination = path.clone();
        let worker = thread::Builder::new()
            .name("openlab-export".into())
            .spawn(move || export_wav(timeline, &destination))?;
        self.job = Some(Job::Export(worker, path));
        self.set_status("Rendering stereo WAV");
        Ok(())
    }

    fn attach(&mut self, take: Take) -> Result<()> {
        let project = self.project.as_mut().context("Project is closed")?;
        let clip = project.attach(take.id, take.name, take.track, take.start)?;
        self.selected_clip = Some(clip);
        self.selected_track = project
            .session()
            .tracks
            .iter()
            .find(|track| track.clips.iter().any(|item| item.id == clip))
            .map(|track| track.id);
        self.recovered.retain(|id| *id != take.id);
        Ok(())
    }

    fn complete(&mut self, job: Job) -> Result<()> {
        match job {
            Job::Record(op, take) => {
                let report = op.wait()?;
                self.attach(take)?;
                self.set_status(format!(
                    "Recording saved · {:.2} s · peak {:.3}",
                    report.frames as f64 / f64::from(report.sample_rate),
                    report.peak
                ));
            }
            Job::Play(op, start) => {
                let report = op.wait()?;
                self.cursor = start + report.frames;
                self.set_status("Playback ended");
            }
            Job::Import(worker, take) => {
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("Import worker panicked"))??;
                self.attach(take)?;
                self.set_status("WAV imported");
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
                self.selected_clip = None;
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

    fn transport_frame(&self) -> Frame {
        match &self.job {
            Some(Job::Play(op, start)) => *start + op.frames(),
            Some(Job::Record(op, take)) => take.start + op.frames(),
            _ => self.cursor,
        }
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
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
        let busy = self.job.is_some();
        if busy {
            ctx.request_repaint_after(Duration::from_millis(30));
            if ctx.input(|input| input.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.set_status(
                    "Stop playback or recording, or wait for the file operation to finish",
                );
            }
        }
        let cursor = self.transport_frame();
        let mut action = None;
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::S))
            && self.project.is_some()
        {
            action = Some(Action::Save);
        }
        if self.project.is_some() && !ctx.wants_keyboard_input() {
            if ctx.input_mut(|input| {
                input.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Z)
            }) {
                action = Some(Action::Redo);
            } else if ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Z))
            {
                action = Some(Action::Undo);
            }
        }
        if !ctx.wants_keyboard_input()
            && self.project.is_some()
            && ctx.input(|input| input.key_pressed(egui::Key::Space))
        {
            action = Some(if busy { Action::Stop } else { Action::Play });
        }
        egui::TopBottomPanel::top("studio_header")
            .frame(egui::Frame::new().fill(SURFACE).inner_margin(12.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    mark(ui);
                    ui.label(RichText::new("OpenLab").size(21.0).strong());
                    ui.separator();
                    if let Some(project) = &self.project {
                        let suffix = if project.is_dirty() { " *" } else { "" };
                        ui.label(
                            RichText::new(format!("{}{suffix}", project.session().name)).strong(),
                        );
                    } else {
                        ui.label(RichText::new("Music without limits.").color(MUTED));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                            .add_enabled(!busy && self.project.is_some(), egui::Button::new("Save"))
                            .clicked()
                        {
                            action = Some(Action::Save);
                        }
                        if let Some(project) = &self.project {
                            if ui
                                .add_enabled(!busy && project.can_redo(), egui::Button::new("Redo"))
                                .clicked()
                            {
                                action = Some(Action::Redo);
                            }
                            if ui
                                .add_enabled(!busy && project.can_undo(), egui::Button::new("Undo"))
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
            egui::TopBottomPanel::top("transport")
                .frame(egui::Frame::new().fill(CANVAS).inner_margin(12.0))
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(!busy, egui::Button::new("Rewind")).clicked() {
                            self.cursor = 0;
                        }
                        if ui
                            .add_enabled(!busy && has_audio, egui::Button::new("Play"))
                            .clicked()
                        {
                            action = Some(Action::Play);
                        }
                        if ui
                            .add_enabled(
                                matches!(self.job, Some(Job::Record(..) | Job::Play(..))),
                                egui::Button::new("Stop"),
                            )
                            .clicked()
                        {
                            action = Some(Action::Stop);
                        }
                        let record = egui::Button::new(RichText::new("Record").color(CANVAS))
                            .fill(RECORDING)
                            .min_size(Vec2::new(66.0, 24.0));
                        if ui.add_enabled(!busy, record).clicked() {
                            action = Some(Action::Record);
                        }
                        ui.label(
                            RichText::new(timeline::time_label(cursor, rate))
                                .monospace()
                                .size(15.0),
                        );
                        ui.separator();
                        ui.add_enabled_ui(!busy, |ui| {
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
                            ui.menu_button("MIDI", |ui| {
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
        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().fill(SURFACE).inner_margin(10.0))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&self.status).color(if self.error {
                        ERROR
                    } else {
                        MUTED
                    }));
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
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(CANVAS).inner_margin(16.0))
            .show(ctx, |ui| {
                if let Some(project) = &mut self.project {
                    let state = timeline::View {
                        cursor: &mut self.cursor,
                        live_cursor: cursor,
                        zoom: self.zoom,
                        busy,
                        selected_track: &mut self.selected_track,
                        selected_clip: &mut self.selected_clip,
                        drag: &mut self.drag,
                    };
                    if let Err(error) = timeline::arrangement(ui, project, state, &mut self.editors)
                    {
                        self.fail(error);
                    }
                } else {
                    ui.vertical_centered(|ui| {
                        ui.add_space(72.0);
                        mark(ui);
                        ui.label(RichText::new("Start a project").size(28.0).strong());
                        ui.label(
                            RichText::new("Record a take or bring a WAV into your timeline.")
                                .color(MUTED),
                        );
                        ui.add_space(12.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Create project").color(egui::Color32::BLACK),
                                )
                                .fill(PURPLE)
                                .min_size(Vec2::new(144.0, 34.0)),
                            )
                            .clicked()
                        {
                            action = Some(Action::New);
                        }
                    });
                }
                if let Some(files) = ui.input(|input| {
                    (!busy && self.project.is_some()).then(|| input.raw.dropped_files.clone())
                }) && let Some(path) = files.into_iter().find_map(|file| file.path)
                    && let Err(error) = self.import(path)
                {
                    self.fail(error);
                }
            });
        if let Some(project) = &mut self.project
            && let Some(track) = self.selected_track
            && let Err(error) = editors::show(ctx, project, track, cursor, busy, &mut self.editors)
        {
            self.fail(error);
        }
        if let Some(action) = action
            && let Err(error) = self.execute(action, frame)
        {
            self.fail(error);
        }
    }
}

pub(crate) fn panel() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(6)
        .inner_margin(10.0)
}
