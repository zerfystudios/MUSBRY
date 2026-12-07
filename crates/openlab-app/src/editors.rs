use crate::{BLUE, PURPLE, RAISED, timeline::time_label};
use anyhow::{Context, Result};
use eframe::egui::{self, RichText, Vec2};
use openlab_core::{
    Frame, GainPoint, MAX_TIMELINE_FRAMES, Note, Track, TrackKind, Uuid, release_frames,
};
use openlab_project::Project;

pub struct Editors {
    pub rack: bool,
    pub automation: bool,
    pub midi: bool,
    pub paint_repeats: bool,
    automation_db: f32,
    pub(crate) bar: u32,
    pub(crate) drum: crate::drums::Inspector,
    pub(crate) drum_roll: crate::drum_roll::Roll,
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
            paint_repeats: false,
            automation_db: 0.0,
            bar: 1,
            drum: crate::drums::Inspector::default(),
            drum_roll: crate::drum_roll::Roll::default(),
            bpm: 120,
            octave: 4,
            note: None,
        }
    }
}

pub struct View {
    pub cursor: Frame,
    pub busy: bool,
    pub browse_blocked: bool,
}

pub fn show(
    ctx: &egui::Context,
    project: &mut Project,
    id: Uuid,
    view: View,
    state: &mut Editors,
    waves: &mut crate::waveforms::Waveforms,
) -> Result<Option<crate::drums::Command>> {
    let track = track(project, id)?;
    let frozen = track.frozen.is_some();
    let kind = track.kind;
    if state.automation {
        automation(ctx, project, id, view.cursor, view.busy, state)?;
    }
    if state.midi && !frozen {
        if kind == TrackKind::Drums {
            return crate::drums::show(ctx, project, id, state, view, waves);
        }
        midi(ctx, project, id, view.busy, state)?;
    }
    Ok(None)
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
    egui::Window::new("Piano roll")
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
                    ui.add(
                        egui::DragValue::new(&mut state.octave)
                            .range(0..=8)
                            .prefix("Octave "),
                    );
                });
                let step = Frame::from(rate) * 60 / (Frame::from(state.bpm) * 4);
                let begin = Frame::from(state.bar - 1) * step * 16;
                let end = begin + step * 16;
                let low = (state.octave + 1) * 12;
                let keys = (low..low + 12).rev();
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
                            let name = key_name(key);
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
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        !busy,
                                        &label,
                                    )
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
                                                drum_pitch: None,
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
                        key_name(draft.key),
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

fn key_name(key: u8) -> String {
    let pitches = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    format!(
        "{}{}",
        pitches[usize::from(key % 12)],
        i16::from(key / 12) - 1
    )
}
