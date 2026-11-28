use crate::{
    BLUE, BORDER, CANVAS, MUTED, PURPLE, RAISED, RECORDING, SURFACE, editors::Editors,
    studio::panel,
};
use anyhow::{Context, Result};
use eframe::egui::{self, Color32, FontId, Rect, RichText, Stroke};
use openlab_core::{Frame, MAX_TIMELINE_FRAMES, Session, TrackKind, Uuid};
use openlab_project::Project;

const HEAD: f32 = 190.0;
const RULER: f32 = 32.0;
const ROW: f32 = 58.0;

pub struct View<'a> {
    pub cursor: &'a mut Frame,
    pub live_cursor: Frame,
    pub zoom: f32,
    pub busy: bool,
    pub selected_track: &'a mut Option<Uuid>,
    pub selected_clip: &'a mut Option<Uuid>,
    pub drag: &'a mut Option<ClipDrag>,
}

pub struct ClipDrag {
    id: Uuid,
    position: Frame,
}

enum Edit {
    Mute(Uuid),
    Move(Uuid, Frame),
    Gain(Uuid, f32),
    Pan(Uuid, f32),
    Solo(Uuid),
    Output(Uuid, Option<Uuid>),
    Split(Uuid, Frame),
    Trim(Uuid, Frame, bool),
    Fade(Uuid, Frame, bool),
    Duplicate(Uuid),
    Take(Uuid, Uuid),
    KeepTake(Uuid, Uuid),
    Remove(Uuid),
}

pub fn time_label(frame: Frame, rate: u32) -> String {
    let ms = frame * 1000 / u64::from(rate);
    format!("{:02}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

pub fn arrangement(
    ui: &mut egui::Ui,
    project: &mut Project,
    mut state: View<'_>,
    editors: &mut Editors,
) -> Result<()> {
    let session = project.session();
    let mut edit = None;
    let rate = session.sample_rate;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Timeline").size(18.0).strong());
        ui.label(RichText::new(format!("{} Hz", rate)).color(MUTED));
    });
    ui.add_space(6.0);
    if session.tracks.is_empty() {
        ui.label(RichText::new("Record or import a WAV to add your first clip.").color(MUTED));
        return Ok(());
    }

    let height = (ui.available_height() - 135.0).max(125.0);
    ui.push_id(session.id, |ui| {
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                edit = draw_grid(ui, session, &mut state);
            });
    });
    ui.add_space(6.0);
    panel().show(ui, |ui| {
        if let Some(track) = session
            .tracks
            .iter()
            .find(|track| Some(track.id) == *state.selected_track)
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&track.name).strong());
                ui.label(format!("Gain {:+.1} dB", track.gain_db));
                if ui
                    .add_enabled(
                        !state.busy && track.gain_db > -60.0,
                        egui::Button::new("−3 dB"),
                    )
                    .clicked()
                {
                    edit = Some(Edit::Gain(track.id, (track.gain_db - 3.0).max(-60.0)));
                }
                if ui
                    .add_enabled(
                        !state.busy && track.gain_db < 12.0,
                        egui::Button::new("+3 dB"),
                    )
                    .clicked()
                {
                    edit = Some(Edit::Gain(track.id, (track.gain_db + 3.0).min(12.0)));
                }
                ui.label(format!("Pan {:+.0}%", track.pan * 100.0));
                if ui
                    .add_enabled(
                        !state.busy && track.pan > -1.0,
                        egui::Button::new("Pan left"),
                    )
                    .clicked()
                {
                    edit = Some(Edit::Pan(track.id, (track.pan - 0.25).max(-1.0)));
                }
                if ui
                    .add_enabled(
                        !state.busy && track.pan < 1.0,
                        egui::Button::new("Pan right"),
                    )
                    .clicked()
                {
                    edit = Some(Edit::Pan(track.id, (track.pan + 0.25).min(1.0)));
                }
                if ui
                    .add_enabled(
                        !state.busy,
                        egui::Button::new(if track.solo { "Soloed" } else { "Solo" })
                            .selected(track.solo),
                    )
                    .clicked()
                {
                    edit = Some(Edit::Solo(track.id));
                }
            });
            ui.horizontal_wrapped(|ui| {
                let destination = track
                    .output
                    .and_then(|id| session.tracks.iter().find(|output| output.id == id))
                    .map_or("Master", |output| &output.name);
                ui.label("Output");
                ui.add_enabled_ui(!state.busy, |ui| {
                    egui::ComboBox::from_id_salt("track_output")
                        .selected_text(destination)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(track.output.is_none(), "Master")
                                .clicked()
                            {
                                edit = Some(Edit::Output(track.id, None));
                            }
                            for bus in session
                                .tracks
                                .iter()
                                .filter(|bus| bus.kind == TrackKind::Bus && bus.id != track.id)
                            {
                                if ui
                                    .selectable_label(track.output == Some(bus.id), &bus.name)
                                    .clicked()
                                {
                                    edit = Some(Edit::Output(track.id, Some(bus.id)));
                                }
                            }
                        });
                });
                if ui
                    .add_enabled(track.frozen.is_none(), egui::Button::new("Effects rack"))
                    .clicked()
                {
                    editors.rack = true;
                }
                if ui.button("Gain automation").clicked() {
                    editors.automation = true;
                }
                if track.kind.has_notes()
                    && track.frozen.is_none()
                    && ui
                        .button(if track.kind == TrackKind::Drums {
                            "Drum sequencer"
                        } else {
                            "Piano roll"
                        })
                        .clicked()
                {
                    editors.midi = true;
                }
                if track.frozen.is_some() {
                    ui.label(RichText::new("Frozen").color(BLUE));
                } else if track.clips.iter().any(|clip| clip.take.is_some()) {
                    ui.add_enabled_ui(!state.busy, |ui| {
                        ui.menu_button("Takes", |ui| {
                            for clip in track.clips.iter().filter(|clip| clip.take.is_some()) {
                                let asset = &session.assets[&clip.asset];
                                if ui
                                    .selectable_label(
                                        clip.audible(),
                                        format!(
                                            "{} · {}",
                                            asset.name,
                                            time_label(clip.start, rate)
                                        ),
                                    )
                                    .clicked()
                                {
                                    edit = Some(Edit::Take(track.id, clip.id));
                                    ui.close();
                                }
                            }
                        });
                    });
                }
            });
            if let Some(clip) = track
                .clips
                .iter()
                .find(|clip| Some(clip.id) == *state.selected_clip)
            {
                let asset = &session.assets[&clip.asset];
                let length = clip.frames(asset);
                let inside = *state.cursor > clip.start && *state.cursor < clip.start + length;
                let editable = !state.busy && track.frozen.is_none();
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} · starts {}",
                        asset.name,
                        time_label(clip.start, rate)
                    ));
                    if ui
                        .add_enabled(
                            editable && *state.cursor <= MAX_TIMELINE_FRAMES - length,
                            egui::Button::new("Move to playhead"),
                        )
                        .clicked()
                    {
                        edit = Some(Edit::Move(clip.id, *state.cursor));
                    }
                    if ui
                        .add_enabled(
                            editable && inside && clip.take.is_none(),
                            egui::Button::new("Split at playhead"),
                        )
                        .clicked()
                    {
                        edit = Some(Edit::Split(clip.id, *state.cursor));
                    }
                    if clip.take.is_some()
                        && clip.audible()
                        && ui
                            .add_enabled(editable, egui::Button::new("Keep active take"))
                            .clicked()
                    {
                        edit = Some(Edit::KeepTake(track.id, clip.id));
                    }
                    ui.add_enabled_ui(editable, |ui| {
                        ui.menu_button("Clip edit", |ui| {
                            if ui
                                .add_enabled(inside, egui::Button::new("Trim start to playhead"))
                                .clicked()
                            {
                                edit = Some(Edit::Trim(clip.id, *state.cursor, true));
                                ui.close();
                            }
                            if ui
                                .add_enabled(inside, egui::Button::new("Trim end to playhead"))
                                .clicked()
                            {
                                edit = Some(Edit::Trim(clip.id, *state.cursor, false));
                                ui.close();
                            }
                            let fade = (Frame::from(rate) / 50).min(length);
                            if ui
                                .button(if clip.fade_in == 0 {
                                    "Add 20 ms fade in"
                                } else {
                                    "Clear fade in"
                                })
                                .clicked()
                            {
                                edit = Some(Edit::Fade(
                                    clip.id,
                                    if clip.fade_in == 0 { fade } else { 0 },
                                    true,
                                ));
                                ui.close();
                            }
                            if ui
                                .button(if clip.fade_out == 0 {
                                    "Add 20 ms fade out"
                                } else {
                                    "Clear fade out"
                                })
                                .clicked()
                            {
                                edit = Some(Edit::Fade(
                                    clip.id,
                                    if clip.fade_out == 0 { fade } else { 0 },
                                    false,
                                ));
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    clip.start + length <= MAX_TIMELINE_FRAMES - length,
                                    egui::Button::new("Duplicate after clip"),
                                )
                                .clicked()
                            {
                                edit = Some(Edit::Duplicate(clip.id));
                                ui.close();
                            }
                        });
                    });
                    if ui
                        .add_enabled(editable, egui::Button::new("Remove clip"))
                        .clicked()
                    {
                        edit = Some(Edit::Remove(clip.id));
                    }
                });
            }
        } else {
            ui.label(RichText::new("Select a track or clip to edit it.").color(MUTED));
        }
    });
    if let Some(edit) = edit {
        apply(project, edit, &mut state)?;
    }
    Ok(())
}

fn draw_grid(ui: &mut egui::Ui, session: &Session, state: &mut View<'_>) -> Option<Edit> {
    let rate = f64::from(session.sample_rate);
    let points_per_frame = f64::from(state.zoom) / rate;
    let right_margin = state.zoom * 3.0;
    let content_frames = session.end().max(state.live_cursor);
    let width = ui
        .available_width()
        .max(HEAD + right_margin + (content_frames as f64 * points_per_frame) as f32);
    let rows = session.tracks.len() as f32;
    let (area, _) =
        ui.allocate_exact_size(egui::vec2(width, RULER + ROW * rows), egui::Sense::hover());
    let start = area.left() + HEAD;
    let painter = ui.painter_at(area);
    let x_of = |frame: Frame| start + (frame as f64 * points_per_frame) as f32;
    let frame_of = |x: f32| {
        (((x - start).max(0.0) as f64 / points_per_frame).round() as Frame).min(MAX_TIMELINE_FRAMES)
    };
    let ruler = Rect::from_min_max(
        egui::pos2(start, area.top()),
        egui::pos2(area.right(), area.top() + RULER),
    );
    let response = ui.interact(
        ruler,
        ui.id().with("ruler"),
        if state.busy {
            egui::Sense::hover()
        } else {
            egui::Sense::click()
        },
    );
    if response.clicked()
        && let Some(position) = response.interact_pointer_pos()
    {
        *state.cursor = frame_of(position.x);
    }
    let mut edit = None;
    let visible = painter.clip_rect();
    painter.rect_filled(area, 0, SURFACE);
    let tick_step: u64 = if state.zoom < 30.0 { 5 } else { 1 };
    let tick_first =
        frame_of(visible.left()) / u64::from(session.sample_rate) / tick_step * tick_step;
    let tick_last = frame_of(visible.right()) / u64::from(session.sample_rate) + 1;
    for tick in (tick_first..=tick_last).step_by(tick_step as usize) {
        let x = x_of(tick * u64::from(session.sample_rate));
        painter.vline(x, area.y_range(), Stroke::new(1.0_f32, BORDER));
        painter.text(
            egui::pos2(x + 5.0, ruler.center().y),
            egui::Align2::LEFT_CENTER,
            format!("{:02}:{:02}", tick / 60, tick % 60),
            FontId::monospace(11.0),
            MUTED,
        );
    }
    for (index, track) in session.tracks.iter().enumerate() {
        let y = area.top() + RULER + ROW * index as f32;
        let row = Rect::from_min_size(egui::pos2(area.left(), y), egui::vec2(area.width(), ROW));
        let active_drag = state.drag.as_ref().map(|drag| drag.id);
        if !row.intersects(visible) && !track.clips.iter().any(|clip| Some(clip.id) == active_drag)
        {
            continue;
        }
        painter.hline(area.x_range(), row.top(), Stroke::new(1.0_f32, BORDER));
        let header = Rect::from_min_size(row.min, egui::vec2(HEAD, ROW));
        painter.rect_filled(
            header.shrink(1.0),
            2,
            if Some(track.id) == *state.selected_track {
                RAISED
            } else {
                SURFACE
            },
        );
        let track_button = egui::Button::new(&track.name).truncate().frame(false);
        let title = Rect::from_min_size(
            header.min + egui::vec2(6.0, 8.0),
            egui::vec2(HEAD - 66.0, 34.0),
        );
        if ui.put(title, track_button).clicked() && !state.busy {
            *state.selected_track = Some(track.id);
            *state.selected_clip = None;
        }
        let mute = Rect::from_min_size(
            egui::pos2(header.right() - 56.0, y + 15.0),
            egui::vec2(50.0, 24.0),
        );
        if ui
            .put(
                mute,
                egui::Button::new(if track.muted { "Muted" } else { "Mute" }).selected(track.muted),
            )
            .clicked()
            && !state.busy
        {
            edit = Some(Edit::Mute(track.id));
        }
        for clip in &track.clips {
            let asset = &session.assets[&clip.asset];
            let start = state
                .drag
                .as_ref()
                .filter(|drag| drag.id == clip.id)
                .map_or(clip.start, |drag| drag.position);
            let length = clip.frames(asset);
            let rect = Rect::from_min_max(
                egui::pos2(x_of(start), y + 7.0),
                egui::pos2(x_of(start + length).max(x_of(start) + 3.0), y + ROW - 7.0),
            );
            if !rect.intersects(visible) && Some(clip.id) != active_drag {
                continue;
            }
            let response = ui.interact(
                rect,
                ui.id().with(clip.id),
                if state.busy {
                    egui::Sense::hover()
                } else if track.frozen.is_some() {
                    egui::Sense::click()
                } else {
                    egui::Sense::click_and_drag()
                },
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, !state.busy, &asset.name)
            });
            if response.clicked() || response.drag_started() {
                *state.selected_clip = Some(clip.id);
                *state.selected_track = Some(track.id);
            }
            if let Some(delta) = response.total_drag_delta() {
                let shift = f64::from(delta.x) / points_per_frame;
                let position = (clip.start as f64 + shift).round().max(0.0) as Frame;
                *state.drag = Some(ClipDrag {
                    id: clip.id,
                    position: position.min(MAX_TIMELINE_FRAMES - length),
                });
            }
            if response.drag_stopped()
                && let Some(drag) = state.drag.take()
                && drag.position != clip.start
            {
                edit = Some(Edit::Move(clip.id, drag.position));
            }
            let selected = Some(clip.id) == *state.selected_clip;
            let color = if track.muted || !clip.audible() {
                RAISED
            } else if selected {
                PURPLE
            } else {
                Color32::from_rgb(58, 45, 95)
            };
            painter.rect_filled(rect, 4, color);
            painter.rect_stroke(
                rect,
                4,
                Stroke::new(1.0_f32, if selected { BLUE } else { BORDER }),
                egui::StrokeKind::Inside,
            );
            if rect.width() > 18.0 {
                painter.with_clip_rect(rect.intersect(visible)).text(
                    rect.left_center() + egui::vec2(8.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &asset.name,
                    FontId::proportional(13.0),
                    if selected && !track.muted {
                        CANVAS
                    } else {
                        Color32::WHITE
                    },
                );
            }
        }
        for note in &track.notes {
            let x = x_of(note.start);
            let right = x_of(note.start + note.frames);
            let offset = f32::from(127 - note.key) / 127.0 * (ROW - 15.0);
            let rect = Rect::from_min_max(
                egui::pos2(x, y + 6.0 + offset),
                egui::pos2(right.max(x + 2.0), y + 9.0 + offset),
            );
            if rect.intersects(visible) {
                painter.rect_filled(rect, 1, if track.muted { MUTED } else { BLUE });
            }
        }
        for point in &track.gain_points {
            let x = x_of(point.frame);
            let level = (point.db + 60.0) / 72.0;
            if visible.x_range().contains(x) {
                painter.circle_filled(
                    egui::pos2(x, y + (1.0 - level) * (ROW - 12.0) + 6.0),
                    3.0,
                    RECORDING,
                );
            }
        }
    }
    let cursor = if state.busy {
        state.live_cursor
    } else {
        *state.cursor
    };
    painter.vline(
        x_of(cursor),
        area.y_range(),
        Stroke::new(1.5_f32, if state.busy { RECORDING } else { BLUE }),
    );
    edit
}

fn apply(project: &mut Project, edit: Edit, state: &mut View<'_>) -> Result<()> {
    let selected = project.edit(|session| {
        match edit {
            Edit::Mute(id)
            | Edit::Gain(id, _)
            | Edit::Pan(id, _)
            | Edit::Solo(id)
            | Edit::Output(id, _) => {
                let track = session
                    .tracks
                    .iter_mut()
                    .find(|track| track.id == id)
                    .context("Track no longer exists")?;
                match edit {
                    Edit::Mute(_) => track.muted = !track.muted,
                    Edit::Gain(_, gain) => track.gain_db = gain,
                    Edit::Pan(_, pan) => track.pan = pan,
                    Edit::Solo(_) => track.solo = !track.solo,
                    Edit::Output(_, output) => track.output = output,
                    _ => unreachable!(),
                }
            }
            Edit::Move(id, _) | Edit::Fade(id, _, _) => {
                let clip = session
                    .tracks
                    .iter_mut()
                    .flat_map(|track| &mut track.clips)
                    .find(|clip| clip.id == id)
                    .context("Clip no longer exists")?;
                match edit {
                    Edit::Move(_, start) => clip.start = start,
                    Edit::Fade(_, frames, true) => clip.fade_in = frames,
                    Edit::Fade(_, frames, false) => clip.fade_out = frames,
                    _ => unreachable!(),
                }
            }
            Edit::Remove(id) => session.remove_clip(id)?,
            Edit::Take(track, clip) => {
                session.select_take(track, clip)?;
                return Ok(Some(clip));
            }
            Edit::KeepTake(track, clip) => session.keep_take(track, clip)?,
            Edit::Trim(id, at, start) => session.trim(id, at, start)?,
            Edit::Split(id, at) => return Ok(Some(session.split(id, at)?)),
            Edit::Duplicate(id) => {
                let track = session
                    .tracks
                    .iter_mut()
                    .find(|track| track.clips.iter().any(|clip| clip.id == id))
                    .context("Clip no longer exists")?;
                let mut copy = track
                    .clips
                    .iter()
                    .find(|clip| clip.id == id)
                    .unwrap()
                    .clone();
                copy.start += copy.frames(&session.assets[&copy.asset]);
                copy.id = Uuid::new_v4();
                copy.take = None;
                let id = copy.id;
                track.clips.push(copy);
                return Ok(Some(id));
            }
        }
        Ok(None)
    })?;
    if let Some(id) = selected {
        *state.selected_clip = Some(id);
    } else if matches!(edit, Edit::Remove(_)) {
        *state.selected_clip = None;
    }
    Ok(())
}
