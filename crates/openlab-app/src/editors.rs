use crate::{BLUE, MUTED, PURPLE, RAISED, timeline::time_label};
use anyhow::{Context, Result};
use eframe::egui::{self, RichText, Vec2};
use openlab_core::{
    Frame, GainPoint, MAX_TIMELINE_FRAMES, Note, Track, TrackKind, Uuid, release_frames,
};
use openlab_dsp::{Effect, FACTORY_CHAINS, Insert, PRESETS};
use openlab_project::Project;

pub struct Editors {
    pub rack: bool,
    pub automation: bool,
    pub midi: bool,
    slot: usize,
    effect: Option<(Uuid, usize, Effect, Effect)>,
    automation_db: f32,
    bar: u32,
    pub bpm: u32,
    octave: u8,
    note: Option<(Uuid, usize, Note, Note)>,
}

impl Default for Editors {
    fn default() -> Self {
        Self {
            rack: false,
            automation: false,
            midi: false,
            slot: 0,
            effect: None,
            automation_db: 0.0,
            bar: 1,
            bpm: 120,
            octave: 4,
            note: None,
        }
    }
}

pub fn show(
    ctx: &egui::Context,
    project: &mut Project,
    id: Uuid,
    cursor: Frame,
    busy: bool,
    state: &mut Editors,
) -> Result<()> {
    let frozen = track(project, id)?.frozen.is_some();
    if state.automation {
        automation(ctx, project, id, cursor, busy, state)?;
    }
    if state.midi && !frozen {
        midi(ctx, project, id, busy, state)?;
    }
    Ok(())
}

fn track(project: &Project, id: Uuid) -> Result<&Track> {
    project
        .session()
        .tracks
        .iter()
        .find(|track| track.id == id)
        .context("Track is missing")
}

fn edit(project: &mut Project, id: Uuid, apply: impl FnOnce(&mut Track)) -> Result<()> {
    project.edit(|session| {
        let track = session
            .tracks
            .iter_mut()
            .find(|track| track.id == id)
            .context("Track is missing")?;
        apply(track);
        Ok(())
    })
}

enum RackEdit {
    Factory(&'static [Effect]),
    Add(Effect),
    Toggle(usize),
    Swap(usize, usize),
    Remove(usize),
    Apply(usize, Effect),
}

pub fn rack(
    ui: &mut egui::Ui,
    project: &mut Project,
    id: Uuid,
    busy: bool,
    state: &mut Editors,
) -> Result<()> {
    let track = track(project, id)?;
    let mut import = false;
    let mut export = false;
    let mut action = None;
    ui.push_id(("docked_rack", id), |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.menu_button("Factory chains", |ui| {
                    for &(name, effects) in FACTORY_CHAINS {
                        if ui
                            .button(name)
                            .on_hover_text(
                                "Replace this track's stock rack. Undo restores the previous rack.",
                            )
                            .clicked()
                        {
                            action = Some(RackEdit::Factory(effects));
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Add stock effect", |ui| {
                    for (name, effect) in PRESETS {
                        if ui.button(name).on_hover_text(effect.name()).clicked() {
                            action = Some(RackEdit::Add(effect));
                            ui.close();
                        }
                    }
                });
                import = ui.button("Load rack preset").clicked();
                export = ui
                    .add_enabled(
                        !track.inserts.is_empty(),
                        egui::Button::new("Save rack preset"),
                    )
                    .clicked();
            });
            if track.inserts.is_empty() {
                ui.label(RichText::new("Add an effect to process this track.").color(MUTED));
                return;
            }
            state.slot = state.slot.min(track.inserts.len() - 1);
            egui::ScrollArea::horizontal()
                .id_salt("processor_slots")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (index, insert) in track.inserts.iter().enumerate() {
                            let label = if insert.enabled {
                                insert.settings.name().to_owned()
                            } else {
                                format!("{} · Bypassed", insert.settings.name())
                            };
                            if ui
                                .add(
                                    egui::Button::new(label)
                                        .selected(state.slot == index)
                                        .min_size(Vec2::new(110., 27.)),
                                )
                                .clicked()
                            {
                                state.slot = index;
                            }
                        }
                    });
                });
            let index = state.slot;
            let insert = &track.inserts[index];
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button(if insert.enabled { "Bypass" } else { "Enable" })
                    .clicked()
                {
                    action = Some(RackEdit::Toggle(index));
                }
                if ui
                    .add_enabled(index > 0, egui::Button::new("Move earlier"))
                    .clicked()
                {
                    action = Some(RackEdit::Swap(index, index - 1));
                }
                if ui
                    .add_enabled(
                        index + 1 < track.inserts.len(),
                        egui::Button::new("Move later"),
                    )
                    .clicked()
                {
                    action = Some(RackEdit::Swap(index, index + 1));
                }
            });
            let original = track.inserts[state.slot].settings;
            if state.effect.is_none_or(|(track, slot, was, _)| {
                (track, slot, was) != (id, state.slot, original)
            }) {
                state.effect = Some((id, state.slot, original, original));
            }
            let (_, _, _, settings) = state.effect.as_mut().unwrap();
            ui.separator();
            effect_controls(ui, settings);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(*settings != original, egui::Button::new("Apply settings"))
                    .clicked()
                {
                    action = Some(RackEdit::Apply(state.slot, *settings));
                }
                if ui.button("Remove effect").clicked() {
                    action = Some(RackEdit::Remove(state.slot));
                }
            });
        });
    });
    if export
        && let Some(path) = rfd::FileDialog::new()
            .set_title("Save rack preset")
            .add_filter("OpenLab preset", &["olpreset"])
            .set_file_name("My rack.olpreset")
            .save_file()
    {
        openlab_project::write_preset(&path, &track.inserts)?;
    }
    if import
        && let Some(path) = rfd::FileDialog::new()
            .set_title("Load rack preset")
            .add_filter("OpenLab preset", &["olpreset"])
            .pick_file()
    {
        let inserts = openlab_project::read_preset(&path)?;
        edit(project, id, |t| t.inserts = inserts)?;
        state.slot = 0;
        state.effect = None;
        return Ok(());
    }
    if let Some(action) = action {
        match action {
            RackEdit::Add(_) => state.slot = track.inserts.len(),
            RackEdit::Factory(_) => state.slot = 0,
            _ => {}
        }
        edit(project, id, |track| match action {
            RackEdit::Factory(effects) => {
                track.inserts = effects
                    .iter()
                    .map(|&settings| Insert {
                        enabled: true,
                        settings,
                    })
                    .collect()
            }
            RackEdit::Add(settings) => track.inserts.push(Insert {
                enabled: true,
                settings,
            }),
            RackEdit::Toggle(i) => track.inserts[i].enabled = !track.inserts[i].enabled,
            RackEdit::Swap(i, j) => track.inserts.swap(i, j),
            RackEdit::Remove(i) => {
                track.inserts.remove(i);
            }
            RackEdit::Apply(i, settings) => track.inserts[i].settings = settings,
        })?;
        state.effect = None;
    }
    Ok(())
}

fn effect_controls(ui: &mut egui::Ui, settings: &mut Effect) {
    let mut value = |field: &mut f32, range, label| {
        ui.add(egui::Slider::new(field, range).text(label).max_decimals(2));
    };
    match settings {
        Effect::HighPass { hz, q } | Effect::LowPass { hz, q } => {
            value(hz, 30.0..=16_000.0, "Frequency (Hz)");
            value(q, 0.35..=10.0, "Q");
        }
        Effect::PeakEq { hz, q, db } => {
            value(hz, 30.0..=16_000.0, "Frequency (Hz)");
            value(q, 0.35..=10.0, "Q");
            value(db, -18.0..=18.0, "Gain (dB)");
        }
        Effect::Compressor {
            threshold,
            ratio,
            attack_ms,
            release_ms,
            makeup,
        } => {
            value(threshold, -60.0..=0.0, "Threshold (dBFS)");
            value(ratio, 1.0..=20.0, "Ratio");
            value(attack_ms, 0.1..=100.0, "Attack (ms)");
            value(release_ms, 5.0..=1000.0, "Release (ms)");
            value(makeup, 0.0..=18.0, "Makeup (dB)");
        }
        Effect::SoftClip { drive_db, mix } => {
            value(drive_db, 0.0..=24.0, "Drive (dB)");
            value(mix, 0.0..=1.0, "Wet mix");
        }
        Effect::Delay { ms, feedback, mix } => {
            value(ms, 1.0..=1200.0, "Time (ms)");
            value(feedback, 0.0..=0.8, "Feedback");
            value(mix, 0.0..=1.0, "Wet mix");
        }
    }
}

fn automation(
    ctx: &egui::Context,
    project: &mut Project,
    id: Uuid,
    cursor: Frame,
    busy: bool,
    state: &mut Editors,
) -> Result<()> {
    let track = track(project, id)?;
    let rate = project.session().sample_rate;
    let mut open = state.automation;
    let mut set_point = false;
    let mut remove = None;
    egui::Window::new("Gain automation")
        .open(&mut open)
        .default_width(280.0)
        .vscroll(true)
        .show(ctx, |ui| {
            ui.label(RichText::new(&track.name).strong());
            ui.add_enabled_ui(!busy, |ui| {
                ui.label(format!("Playhead {}", time_label(cursor, rate)));
                ui.add(egui::Slider::new(&mut state.automation_db, -60.0..=12.0).text("Gain (dB)"));
                set_point = ui.button("Set point at playhead").clicked();
                ui.separator();
                for (index, point) in track.gain_points.iter().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            ui.monospace(time_label(point.frame, rate));
                            ui.label(format!("{:+.1} dB", point.db));
                            if ui.small_button("Remove point").clicked() {
                                remove = Some(index);
                            }
                        });
                    });
                }
            });
        });
    state.automation = open;
    if set_point || remove.is_some() {
        edit(project, id, |track| {
            if let Some(i) = remove {
                track.gain_points.remove(i);
            } else {
                let point = GainPoint {
                    frame: cursor,
                    db: state.automation_db,
                };
                match track
                    .gain_points
                    .binary_search_by_key(&cursor, |point| point.frame)
                {
                    Ok(i) => track.gain_points[i] = point,
                    Err(i) => track.gain_points.insert(i, point),
                }
            }
        })?;
    }
    Ok(())
}

enum NoteEdit {
    Add(Note),
    Remove(usize),
    Apply(usize, Note),
}

fn midi(
    ctx: &egui::Context,
    project: &mut Project,
    id: Uuid,
    busy: bool,
    state: &mut Editors,
) -> Result<()> {
    let track = track(project, id)?;
    if !track.kind.has_notes() {
        return Ok(());
    }
    let rate = project.session().sample_rate;
    let mut open = state.midi;
    let mut action = None;
    let drums = track.kind == TrackKind::Drums;
    egui::Window::new(if drums {
        "Drum sequencer"
    } else {
        "Piano roll"
    })
    .id(egui::Id::new("note_editor"))
    .open(&mut open)
    .default_width(630.0)
    .vscroll(true)
    .show(ctx, |ui| {
        ui.label(RichText::new(&track.name).strong());
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal(|ui| {
                ui.label("Grid");
                ui.add(
                    egui::DragValue::new(&mut state.bpm)
                        .range(40..=240)
                        .suffix(" BPM"),
                );
                let step = Frame::from(rate) * 60 / (Frame::from(state.bpm) * 4);
                let bar = step * 16;
                let max_bar = (MAX_TIMELINE_FRAMES / bar) as u32;
                state.bar = state.bar.min(max_bar);
                ui.add(
                    egui::DragValue::new(&mut state.bar)
                        .range(1..=max_bar)
                        .prefix("Bar "),
                );
                if !drums {
                    ui.add(
                        egui::DragValue::new(&mut state.octave)
                            .range(0..=8)
                            .prefix("Octave "),
                    );
                }
            });
            let step = Frame::from(rate) * 60 / (Frame::from(state.bpm) * 4);
            let begin = Frame::from(state.bar - 1) * step * 16;
            let end = begin + step * 16;
            let keys: Vec<u8> = if drums {
                vec![36, 38, 42, 39]
            } else {
                let low = (state.octave + 1) * 12;
                (low..low + 12).rev().collect()
            };
            let mut cells = [[None; 16]; 128];
            for (index, note) in track.notes.iter().enumerate() {
                if note.start >= end || note.start + note.frames <= begin {
                    continue;
                }
                let from = ((note.start.max(begin) - begin) / step) as usize;
                let to = ((note.start + note.frames - begin).div_ceil(step) as usize).min(16);
                for cell in &mut cells[usize::from(note.key)][from..to] {
                    cell.get_or_insert(index);
                }
            }
            egui::Grid::new("note_cells")
                .spacing(Vec2::new(3.0, 3.0))
                .show(ui, |ui| {
                    ui.label("Step");
                    for step in 1..=16 {
                        ui.monospace(format!("{step:02}"));
                    }
                    ui.end_row();
                    for key in keys {
                        let name = key_name(key, drums);
                        ui.monospace(&name);
                        for (column, &cell) in cells[usize::from(key)].iter().enumerate() {
                            let color = if cell.is_some() {
                                PURPLE
                            } else if column % 4 == 0 {
                                BLUE.gamma_multiply(0.42)
                            } else {
                                RAISED
                            };
                            let label = format!("{name} step {}", column + 1);
                            let response = ui.add(
                                egui::Button::new(if cell.is_some() { "•" } else { "" })
                                    .fill(color)
                                    .min_size(Vec2::splat(23.0)),
                            );
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, !busy, &label)
                            });
                            if response.on_hover_text(&label).clicked() {
                                if let Some(index) = cell {
                                    let note = track.notes[index];
                                    state.note = Some((id, index, note, note));
                                } else {
                                    let start = begin + column as Frame * step;
                                    let frames = step.min(
                                        MAX_TIMELINE_FRAMES
                                            .saturating_sub(start + release_frames(rate)),
                                    );
                                    if frames > 0 {
                                        action = Some(NoteEdit::Add(Note {
                                            start,
                                            frames,
                                            key,
                                            velocity: 100,
                                        }));
                                    }
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
            if let Some((owner, index, original, draft)) = state.note.as_mut()
                && *owner == id
                && track.notes.get(*index) == Some(original)
            {
                ui.separator();
                ui.label(format!(
                    "{} · {}",
                    key_name(draft.key, drums),
                    time_label(draft.start, rate)
                ));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut draft.velocity)
                            .range(1..=127)
                            .prefix("Velocity "),
                    );
                    let limit = MAX_TIMELINE_FRAMES - release_frames(rate) - draft.start;
                    ui.add(
                        egui::DragValue::new(&mut draft.frames)
                            .range(1..=limit)
                            .prefix("Length ")
                            .suffix(" frames"),
                    );
                    if ui
                        .add_enabled(draft != original, egui::Button::new("Apply note"))
                        .clicked()
                    {
                        action = Some(NoteEdit::Apply(*index, *draft));
                    }
                    if ui.button("Remove note").clicked() {
                        action = Some(NoteEdit::Remove(*index));
                    }
                });
            }
        });
    });
    state.midi = open;
    if let Some(action) = action {
        let index = track.notes.len();
        edit(project, id, |track| match action {
            NoteEdit::Add(note) => track.notes.push(note),
            NoteEdit::Remove(i) => {
                track.notes.remove(i);
            }
            NoteEdit::Apply(i, note) => track.notes[i] = note,
        })?;
        state.note = match action {
            NoteEdit::Add(note) => Some((id, index, note, note)),
            NoteEdit::Apply(i, note) => Some((id, i, note, note)),
            NoteEdit::Remove(_) => None,
        };
    }
    Ok(())
}

fn key_name(key: u8, drums: bool) -> String {
    if drums {
        return match key {
            36 => "Kick",
            38 => "Snare",
            42 => "Closed hat",
            39 => "Clap",
            _ => "Drum",
        }
        .into();
    }
    let pitches = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    format!(
        "{}{}",
        pitches[usize::from(key % 12)],
        i16::from(key / 12) - 1
    )
}
