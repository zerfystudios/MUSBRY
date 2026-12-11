use crate::{BLUE, MUTED, RECORDING, editors::Editors, studio::panel};
use anyhow::{Context, Result};
use eframe::egui::{self, Color32, FontId, Rect, RichText, Stroke};
use openlab_core::{Frame, MAX_TIMELINE_FRAMES, TrackKind, Uuid};
use openlab_project::Project;
use std::collections::HashSet;

const HEAD: f32 = 220.0;
const RULER: f32 = 34.0;
const DROP_HEIGHT: f32 = 70.;
const ROW: f32 = 75.0;

pub struct View<'a> {
    pub cursor: &'a mut Frame,
    pub zoom: f32,
    pub grid_bpm: Option<u32>,
    pub busy: bool,
    pub importing_blocked: bool,
    pub copied_clips: usize,
    pub record_mutes: Option<&'a mut HashSet<Uuid>>,
    pub selected_track: &'a mut Option<Uuid>,
    pub clips: &'a mut ClipSelection,
    pub drag: &'a mut Option<Drag>,
    pub waveforms: &'a mut crate::waveforms::Waveforms,
    pub colors: crate::design::Colors,
}

pub enum Command {
    Import,
    CopyClips,
    PasteClip { track: Uuid, at: Frame },
    Denoise(Uuid),
    RenameTrack(Uuid),
    DuplicateTrack(Uuid),
}

#[derive(Default)]
pub struct ClipSelection(Vec<Uuid>);

impl ClipSelection {
    pub fn ids(&self) -> &[Uuid] {
        &self.0
    }

    pub fn primary(&self) -> Option<Uuid> {
        self.0.last().copied()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn select(&mut self, id: Uuid) {
        self.clear();
        self.0.push(id);
    }

    pub fn toggle(&mut self, id: Uuid) {
        if let Some(index) = self.0.iter().position(|item| *item == id) {
            self.0.remove(index);
        } else {
            self.0.push(id);
        }
    }

    pub fn focus(&mut self, id: Uuid) {
        if let Some(index) = self.0.iter().position(|item| *item == id) {
            self.0.remove(index);
            self.0.push(id);
        } else {
            self.select(id);
        }
    }

    pub fn retain(&mut self, keep: impl FnMut(&Uuid) -> bool) {
        self.0.retain(keep);
    }

    pub fn replace_pasted(&mut self, mut ids: Vec<Uuid>) {
        // Keep the first destination row focused for the inspector and next paste.
        if ids.len() > 1 {
            ids.rotate_left(1);
        }
        self.0 = ids;
    }
}

#[derive(Clone, Copy)]
pub enum Drag {
    MoveClip { id: Uuid, origin_x: f32 },
    Paint { id: Uuid },
    ReorderTrack(Uuid),
}

impl Drag {
    fn clip(self) -> Option<Uuid> {
        match self {
            Self::MoveClip { id, .. } | Self::Paint { id } => Some(id),
            Self::ReorderTrack(_) => None,
        }
    }
}

enum Edit {
    Mute(Uuid),
    Move(Uuid, Uuid, Frame),
    Gain(Uuid, f32),
    Pan(Uuid, f32),
    Solo(Uuid),
    Output(Uuid, Option<Uuid>),
    Split(Uuid, Frame),
    Trim(Uuid, Frame, bool),
    Fade(Uuid, Frame, bool),
    Duplicate(Uuid),
    Paint(Uuid, Frame),
    ReorderTrack(Uuid, usize),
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
) -> Result<Option<Command>> {
    let mut edit = None;
    let mut command = None;
    ui.push_id(project.session().id, |ui| {
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                (edit, command) = draw_grid(ui, project, &mut state, editors);
            });
    });
    match (edit, state.record_mutes) {
        (Some(Edit::Mute(id)), Some(mutes)) => toggle_record_mute(mutes, id),
        (Some(edit), _) => {
            let destination = match edit {
                Edit::Move(_, destination, _) => Some(destination),
                _ => None,
            };
            apply(project, edit, state.clips)?;
            if let Some(destination) = destination {
                *state.selected_track = Some(destination);
            }
        }
        _ => {}
    }
    Ok(command)
}

pub fn toggle_record_mute(mutes: &mut HashSet<Uuid>, id: Uuid) {
    if !mutes.remove(&id) {
        mutes.insert(id);
    }
}

pub struct Selection<'a> {
    pub cursor: Frame,
    pub busy: bool,
    pub track: Option<Uuid>,
    pub clips: &'a mut ClipSelection,
}

pub fn inspector(
    ui: &mut egui::Ui,
    project: &mut Project,
    state: Selection<'_>,
    editors: &mut Editors,
) -> Result<()> {
    let session = project.session();
    let rate = session.sample_rate;
    let mut edit = None;
    panel(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(track) = session
            .tracks
            .iter()
            .find(|track| Some(track.id) == state.track)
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
                .find(|clip| Some(clip.id) == state.clips.primary())
            {
                let asset = &session.assets[&clip.asset];
                let length = clip.frames(asset);
                if clip.denoised.is_some() {
                    ui.label("Denoised");
                }
                if let Some(p) = clip.processed {
                    ui.label(
                        RichText::new(if p.bypass {
                            "Original source".to_owned()
                        } else {
                            format!("Processed · {}", session.assets[&p.asset].name)
                        })
                        .color(BLUE),
                    );
                }
                let inside = state.cursor > clip.start && state.cursor < clip.start + length;
                let editable = !state.busy && track.frozen.is_none();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            editable && clip.audible(),
                            egui::Button::new("Paint repeats").selected(editors.paint_repeats),
                        )
                        .on_hover_text(
                            "Right-drag a clip to place consecutive copies at its exact length",
                        )
                        .clicked()
                    {
                        editors.paint_repeats = !editors.paint_repeats;
                    }
                    ui.label(format!(
                        "{} · starts {}",
                        asset.name,
                        time_label(clip.start, rate)
                    ));
                    if ui
                        .add_enabled(
                            editable && state.cursor <= MAX_TIMELINE_FRAMES - length,
                            egui::Button::new("Move to playhead"),
                        )
                        .clicked()
                    {
                        edit = Some(Edit::Move(clip.id, track.id, state.cursor));
                    }
                    if ui
                        .add_enabled(
                            editable && inside && clip.take.is_none(),
                            egui::Button::new("Split at playhead"),
                        )
                        .clicked()
                    {
                        edit = Some(Edit::Split(clip.id, state.cursor));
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
                                edit = Some(Edit::Trim(clip.id, state.cursor, true));
                                ui.close();
                            }
                            if ui
                                .add_enabled(inside, egui::Button::new("Trim end to playhead"))
                                .clicked()
                            {
                                edit = Some(Edit::Trim(clip.id, state.cursor, false));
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
        apply(project, edit, state.clips)?;
    }
    Ok(())
}

fn draw_grid(
    ui: &mut egui::Ui,
    project: &Project,
    state: &mut View<'_>,
    editors: &mut Editors,
) -> (Option<Edit>, Option<Command>) {
    let session = project.session();
    let rate = f64::from(session.sample_rate);
    let points_per_frame = f64::from(state.zoom) / rate;
    let content_frames = session.end().max(*state.cursor);
    let width = ui
        .available_width()
        .max(HEAD + 18.0 * state.zoom)
        .max(HEAD + state.zoom * 3. + (content_frames as f64 * points_per_frame) as f32);
    let rows = session.tracks.len() as f32;
    let height = ui.available_height().max(RULER + ROW * rows + DROP_HEIGHT);
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let colors = state.colors;
    let start = area.left() + HEAD;
    let whole = ui.painter_at(area);
    let viewport = whole.clip_rect();
    let pinned_left = viewport.left().max(area.left());
    let header_x = pinned_left + HEAD;
    let visible = Rect::from_min_max(egui::pos2(header_x, viewport.top()), viewport.max);
    let painter = whole.with_clip_rect(visible);
    let x_of = |frame: Frame| start + (frame as f64 * points_per_frame) as f32;
    let frame_of = |x: f32| {
        (((x - start).max(0.0) as f64 / points_per_frame).round() as Frame).min(MAX_TIMELINE_FRAMES)
    };
    let ruler = Rect::from_min_max(
        egui::pos2(start, area.top()),
        egui::pos2(area.right(), area.top() + RULER),
    );
    let response = ui.interact(
        ruler.intersect(visible),
        ui.id().with("ruler"),
        if state.busy {
            egui::Sense::hover()
        } else {
            egui::Sense::click_and_drag()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, !state.busy, "Seek on timeline")
    });
    if (response.clicked()
        || response.drag_started()
        || response.dragged()
        || response.drag_stopped())
        && let Some(pos) = response.interact_pointer_pos()
    {
        *state.cursor = frame_of(pos.x);
    }
    let mut edit = None;
    let mut command = None;
    whole.rect_filled(area, 0, colors.canvas);
    whole.rect_filled(
        Rect::from_min_max(egui::pos2(pinned_left, area.top()), ruler.right_bottom()),
        0,
        colors.ruler(),
    );
    let left_panel = Rect::from_min_max(
        egui::pos2(pinned_left, area.top() + RULER),
        egui::pos2(header_x, area.bottom()),
    );
    whole.rect_filled(left_panel, 0, colors.surface.gamma_multiply(0.70));
    ui.put(
        Rect::from_min_size(
            egui::pos2(pinned_left + 12., area.top()),
            egui::vec2(110., RULER),
        ),
        egui::Label::new(RichText::new("Timeline").size(13.).strong()),
    );
    whole.text(
        egui::pos2(header_x - 13., ruler.center().y),
        egui::Align2::RIGHT_CENTER,
        if session.tracks.len() == 1 {
            "1 TRACK".to_owned()
        } else {
            format!("{} TRACKS", session.tracks.len())
        },
        FontId::monospace(10.),
        MUTED,
    );
    for (index, track) in session.tracks.iter().enumerate() {
        let top = area.top() + RULER + ROW * index as f32;
        let tint = colors.lane_background(
            index,
            Some(track.id) == *state.selected_track,
            colors.lane(index, track.kind),
        );
        painter.rect_filled(
            Rect::from_min_max(egui::pos2(start, top), egui::pos2(area.right(), top + ROW)),
            0,
            tint,
        );
    }
    let (interval, minor_div) = match state.grid_bpm {
        Some(bpm) => (240.0 / f64::from(bpm), 4),
        None => (if state.zoom < 30. { 5.0 } else { 1.0 }, 2),
    };
    let spacing = interval * f64::from(state.zoom);
    let step = if spacing < 46. {
        (46. / spacing).ceil() as u64
    } else {
        1
    };
    let first = (frame_of(visible.left()) as f64 / (rate * interval)).floor() as u64;
    let last = (frame_of(visible.right()) as f64 / (rate * interval)).ceil() as u64;
    let shown_first = first / step * step;
    let lane_top = area.top() + RULER;
    let grid_bottom = (lane_top + ROW * rows).min(area.bottom());
    let lanes = Rect::from_min_max(
        egui::pos2(start, lane_top),
        egui::pos2(area.right(), grid_bottom),
    )
    .intersect(visible);
    let clip_rect = |at: Frame, length: Frame, top: f32| {
        let left = x_of(at);
        Rect::from_min_max(
            egui::pos2(left, top + 7.),
            egui::pos2(x_of(at + length).max(left + 3.), top + ROW - 7.),
        )
    };
    for tick in (shown_first..=last).step_by(step as usize) {
        let seconds = tick as f64 * interval;
        let sample = (seconds * rate).round() as Frame;
        let x = x_of(sample);
        painter.vline(
            x,
            area.top()..=grid_bottom,
            Stroke::new(1.0_f32, colors.border.gamma_multiply(0.80)),
        );
        let label = if state.grid_bpm.is_some() {
            (tick + 1).to_string()
        } else {
            format!("{:02}:{:02}", seconds as u64 / 60, seconds as u64 % 60)
        };
        painter.text(
            egui::pos2(x + 7., ruler.top() + 10.),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::monospace(11.),
            MUTED,
        );
        if step == 1 && spacing >= 60. {
            for division in 1..minor_div {
                let minor = x_of(
                    ((seconds + interval * f64::from(division) / f64::from(minor_div)) * rate)
                        .round() as Frame,
                );
                painter.vline(
                    minor,
                    ruler.bottom() - 9. ..=grid_bottom,
                    Stroke::new(1.0_f32, colors.border.gamma_multiply(0.37)),
                );
            }
        }
    }
    if state.busy || ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        *state.drag = None;
    }
    let mut clip_previews = Vec::new();
    let mut track_preview = None;
    for (index, track) in session.tracks.iter().enumerate() {
        let y = lane_top + ROW * index as f32;
        let row = Rect::from_min_size(egui::pos2(area.left(), y), egui::vec2(area.width(), ROW));
        let active_drag = state.drag.and_then(Drag::clip);
        if !row.intersects(visible)
            && !track.clips.iter().any(|clip| Some(clip.id) == active_drag)
            && !matches!(state.drag, Some(Drag::ReorderTrack(id)) if *id == track.id)
        {
            continue;
        }
        painter.hline(
            area.x_range(),
            row.top(),
            Stroke::new(1.0_f32, colors.lane_divider()),
        );
        let lane = colors.lane(index, track.kind);
        let ink = lane.accent;
        let header = Rect::from_min_size(egui::pos2(pinned_left, y), egui::vec2(HEAD, ROW));
        whole.rect_filled(
            header.shrink(1.0),
            2,
            if Some(track.id) == *state.selected_track {
                colors.raised
            } else {
                lane.header
            },
        );
        whole.rect_filled(
            Rect::from_min_size(header.min + egui::vec2(0., 4.), egui::vec2(3., ROW - 8.)),
            2,
            ink,
        );
        let kind = match track.kind {
            TrackKind::Audio => "Audio",
            TrackKind::Drums => "Drums",
            TrackKind::Synth => "Synth",
            TrackKind::Bus => "Bus",
        };
        whole.text(
            header.min + egui::vec2(12., 18.),
            egui::Align2::LEFT_CENTER,
            format!("{:02}", index + 1),
            FontId::monospace(11.),
            ink,
        );
        let header_select = ui.interact(
            header.intersect(viewport),
            ui.id().with((track.id, "select_header")),
            egui::Sense::click(),
        );
        let lane_select = ui.interact(
            row.intersect(visible),
            ui.id().with((track.id, "select_lane")),
            egui::Sense::click(),
        );
        let title = Rect::from_min_size(header.min + egui::vec2(33., 5.), egui::vec2(123., 26.));
        let title = ui
            .add_enabled_ui(!state.busy, |ui| {
                ui.put(
                    title,
                    egui::Button::new(RichText::new(&track.name).strong())
                        .truncate()
                        .frame(false)
                        .sense(egui::Sense::click_and_drag()),
                )
            })
            .inner
            .on_hover_text(format!(
                "{} · {kind} · Double-click to rename · Drag to reorder",
                track.name
            ));
        let dragging = title.drag_started_by(egui::PointerButton::Primary);
        if !state.busy
            && (title.clicked()
                || header_select.clicked()
                || lane_select.clicked()
                || title.secondary_clicked()
                || header_select.secondary_clicked()
                || lane_select.secondary_clicked()
                || dragging)
        {
            *state.selected_track = Some(track.id);
            state.clips.clear();
        }
        if !state.busy {
            if title.double_clicked() {
                command = Some(Command::RenameTrack(track.id));
            }
            command = command
                .or_else(|| track_menu(&title, track.id))
                .or_else(|| track_menu(&header_select, track.id));
            if track.accepts_audio() {
                command = command.or_else(|| {
                    clip_menu(
                        &lane_select,
                        0,
                        track.id,
                        state.copied_clips,
                        None,
                        frame_of,
                    )
                });
            }
        }
        if dragging && !state.busy {
            *state.drag = Some(Drag::ReorderTrack(track.id));
        }
        if matches!(state.drag, Some(Drag::ReorderTrack(id)) if *id == track.id) {
            let slot = title
                .interact_pointer_pos()
                .or_else(|| ui.input(|input| input.pointer.interact_pos()))
                .filter(|pos| viewport.contains(*pos))
                .map(|pos| ((pos.y - lane_top) / ROW).round().clamp(0., rows) as usize);
            if title.drag_stopped_by(egui::PointerButton::Primary) {
                *state.drag = None;
                if let Some(slot) = slot {
                    edit = Some(Edit::ReorderTrack(track.id, slot));
                }
            } else if let Some(slot) = slot {
                track_preview = Some(lane_top + ROW * slot as f32);
            }
        }
        let record_muted = state
            .record_mutes
            .as_ref()
            .is_some_and(|mutes| mutes.contains(&track.id));
        let muted = track.muted ^ record_muted;
        for (i, (label, hint, engaged, enabled, request)) in [
            (
                "M",
                "Mute",
                muted,
                !state.busy || state.record_mutes.is_some(),
                Edit::Mute(track.id),
            ),
            ("S", "Solo", track.solo, !state.busy, Edit::Solo(track.id)),
        ]
        .into_iter()
        .enumerate()
        {
            let control = Rect::from_min_size(
                header.min + egui::vec2(160. + i as f32 * 26., 7.),
                egui::vec2(24., 23.),
            );
            let response = ui
                .add_enabled_ui(enabled, |ui| {
                    ui.put(control, egui::Button::new(label).selected(engaged))
                })
                .inner;
            let name = format!("{hint} {}", track.name);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, engaged, &name)
            });
            let tooltip = if label == "M" && state.record_mutes.is_some() {
                format!("{name} for this recording")
            } else {
                name
            };
            if response.on_hover_text(tooltip).clicked() {
                edit = Some(request);
            }
        }
        if let Some(name) = track.rack_name.as_deref() {
            let label: String = name.chars().take(25).collect();
            whole.text(
                header.min + egui::vec2(12., 68.),
                egui::Align2::LEFT_CENTER,
                label,
                FontId::monospace(9.),
                ink,
            );
        }
        let fx = Rect::from_min_size(header.min + egui::vec2(11., 41.), egui::vec2(32., 22.));
        let response = ui
            .add_enabled_ui(!state.busy && track.frozen.is_none(), |ui| {
                ui.put(fx, egui::Button::new("FX"))
            })
            .inner;
        if response
            .on_hover_text(format!(
                "Effects rack · {}",
                track.rack_name.as_deref().unwrap_or(&track.name)
            ))
            .clicked()
        {
            if *state.selected_track != Some(track.id) {
                state.clips.clear();
            }
            *state.selected_track = Some(track.id);
            editors.rack = true;
        }
        let fader = Rect::from_min_size(header.min + egui::vec2(51., 42.), egui::vec2(100., 21.));
        if let Some(value) = track_value(
            ui,
            fader,
            track.id,
            "Gain",
            track.gain_db,
            -60.0..=12.0,
            !state.busy && track.gain_points.is_empty(),
        ) {
            edit = Some(Edit::Gain(track.id, value));
        }
        let pan = Rect::from_min_size(header.min + egui::vec2(162., 42.), egui::vec2(43., 21.));
        if let Some(value) =
            track_value(ui, pan, track.id, "Pan", track.pan, -1.0..=1.0, !state.busy)
        {
            edit = Some(Edit::Pan(track.id, value));
        }
        for clip in &track.clips {
            let asset = &session.assets[&clip.asset];
            let length = clip.frames(asset);
            let rect = clip_rect(clip.start, length, y);
            if !rect.intersects(visible) && Some(clip.id) != active_drag {
                continue;
            }
            let response = ui.interact(
                rect.intersect(visible),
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
            let started = response.drag_started_by(egui::PointerButton::Primary);
            if response.clicked() {
                if ui.input(|input| input.modifiers.command) {
                    state.clips.toggle(clip.id);
                    *state.selected_track = state
                        .clips
                        .primary()
                        .and_then(|id| {
                            session
                                .tracks
                                .iter()
                                .find(|track| track.clips.iter().any(|clip| clip.id == id))
                                .map(|track| track.id)
                        })
                        .or(Some(track.id));
                } else {
                    state.clips.select(clip.id);
                    *state.selected_track = Some(track.id);
                }
            }
            if response.secondary_clicked() || started {
                state.clips.focus(clip.id);
                *state.selected_track = Some(track.id);
            }
            if !state.busy {
                command = command.or_else(|| {
                    clip_menu(
                        &response,
                        if state.clips.ids().contains(&clip.id) {
                            state.clips.ids().len()
                        } else {
                            1
                        },
                        track.id,
                        if track.accepts_audio() {
                            state.copied_clips
                        } else {
                            0
                        },
                        Some((
                            clip.id,
                            !state.importing_blocked
                                && track.accepts_audio()
                                && clip.denoised.is_none(),
                        )),
                        frame_of,
                    )
                });
            }
            if started && let Some(press) = ui.input(|input| input.pointer.press_origin()) {
                *state.drag = Some(Drag::MoveClip {
                    id: clip.id,
                    origin_x: press.x - start,
                });
            }
            if editors.paint_repeats
                && !state.busy
                && track.accepts_audio()
                && clip.audible()
                && response.drag_started_by(egui::PointerButton::Secondary)
            {
                *state.drag = Some(Drag::Paint { id: clip.id });
                state.clips.select(clip.id);
                *state.selected_track = Some(track.id);
            }
            if matches!(state.drag, Some(Drag::Paint { id }) if *id == clip.id) {
                let through = response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|input| input.pointer.interact_pos()))
                    .filter(|pos| visible.contains(*pos) && (y..y + ROW).contains(&pos.y))
                    .map(|pos| frame_of(pos.x));
                if response.drag_stopped_by(egui::PointerButton::Secondary) {
                    *state.drag = None;
                    if let Some(frame) = through {
                        edit = Some(Edit::Paint(clip.id, frame));
                    }
                } else if let Some(frame) = through {
                    for at in session.repeat_positions(track, clip, frame) {
                        let rect = clip_rect(at, length, y);
                        if rect.intersects(visible) {
                            clip_previews.push((rect, lane, asset.name.as_str()));
                        }
                    }
                }
            }
            if let Some(Drag::MoveClip { id, origin_x }) = *state.drag
                && id == clip.id
            {
                let dropped = response.drag_stopped_by(egui::PointerButton::Primary);
                let target = response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|input| input.pointer.interact_pos()))
                    .filter(|pos| lanes.contains(*pos))
                    .and_then(|pos| {
                        let row = ((pos.y - lane_top) / ROW).floor() as usize;
                        let target = session
                            .tracks
                            .get(row)
                            .filter(|track| track.accepts_audio())?;
                        let dx = f64::from(pos.x - start - origin_x) / points_per_frame;
                        let at = (clip.start as f64 + dx)
                            .round()
                            .clamp(0., MAX_TIMELINE_FRAMES as f64)
                            as Frame;
                        let plan = session
                            .clip_move_plan(state.clips.ids(), clip.id, target.id, at)
                            .ok()?;
                        Some((target.id, at, plan))
                    });
                if dropped {
                    *state.drag = None;
                    if let Some((target, at, plan)) = target
                        && plan.iter().any(|item| {
                            item.target_row != item.source_row
                                || item.start
                                    != session.tracks[item.source_row].clips[item.source_clip].start
                        })
                    {
                        edit = Some(Edit::Move(clip.id, target, at));
                    }
                } else if let Some((_, _, plan)) = target {
                    for item in plan {
                        let member = &session.tracks[item.source_row].clips[item.source_clip];
                        let media = &session.assets[&member.asset];
                        let preview = clip_rect(
                            item.start,
                            member.frames(media),
                            lane_top + ROW * item.target_row as f32,
                        );
                        clip_previews.push((
                            preview,
                            colors.lane(item.target_row, TrackKind::Audio),
                            media.name.as_str(),
                        ));
                    }
                }
            }
            let selected = state.clips.ids().contains(&clip.id);
            let live = !muted && clip.audible();
            let color = if live {
                colors.region_body(lane, selected, false)
            } else {
                colors.raised
            };
            painter.rect_filled(rect, 4, color);
            painter.rect_stroke(
                rect,
                4,
                Stroke::new(1.0_f32, if selected { Color32::WHITE } else { lane.edge }),
                egui::StrokeKind::Inside,
            );
            let view = rect.shrink(1.0).intersect(visible);
            if view.is_positive() {
                match state
                    .waveforms
                    .get(clip.playback_source().0, project, ui.ctx())
                {
                    Some(Ok(peaks)) => {
                        let wave = painter.with_clip_rect(view);
                        let mid = rect.center().y + 6.0;
                        let height = (rect.height() - 17.0) * 0.5;
                        for x in (view.left().ceil() as i32..view.right().ceil() as i32).step_by(2)
                        {
                            let sample = |px: f32| {
                                clip.playback_source().1
                                    + (((px - rect.left()).max(0.0) as f64 / points_per_frame)
                                        as u64)
                                        .min(length)
                            };
                            let from = sample(x as f32);
                            let until = sample(x as f32 + 2.0)
                                .max(from + 1)
                                .min(clip.playback_source().1 + length);
                            let [lo, hi] = peaks.range(from, until);
                            wave.vline(
                                x as f32,
                                mid - hi * height..=mid - lo * height + 0.7,
                                Stroke::new(1.3_f32, if live { lane.ink } else { MUTED }),
                            );
                        }
                    }
                    Some(Err(reason)) => {
                        response.clone().on_hover_text(reason);
                        painter.with_clip_rect(view).text(
                            rect.left_bottom() + egui::vec2(4., -3.),
                            egui::Align2::LEFT_BOTTOM,
                            "Waveform unavailable",
                            FontId::proportional(10.),
                            if live { lane.text } else { MUTED },
                        );
                    }
                    None => {}
                }
            }
            if rect.width() > 18.0 {
                let clip_painter = painter.with_clip_rect(rect.intersect(visible));
                let (title_fill, title_text) = colors.clip_title(lane, selected && live);
                if let Some(fill) = title_fill {
                    let inset = rect.shrink(1.);
                    clip_painter.rect_filled(
                        Rect::from_min_size(inset.min, egui::vec2(inset.width(), 15.)),
                        2,
                        fill,
                    );
                }
                clip_painter.text(
                    rect.left_top() + egui::vec2(6.0, 8.0),
                    egui::Align2::LEFT_CENTER,
                    &asset.name,
                    FontId::proportional(13.0),
                    if live { title_text } else { Color32::WHITE },
                );
            }
        }
        if let (Some(first), Some(last)) = (
            track.notes.iter().map(|n| n.start).min(),
            track.notes.iter().map(|n| n.start + n.frames).max(),
        ) {
            let base = Rect::from_min_max(
                egui::pos2(x_of(first), y + 6.),
                egui::pos2(x_of(last), y + ROW - 6.),
            );
            let (body, outline) = if track.muted {
                (MUTED.gamma_multiply(0.20), MUTED.gamma_multiply(0.55))
            } else {
                (
                    colors.region_body(lane, false, true),
                    colors.midi_edge(lane),
                )
            };
            painter.rect_filled(base, 4, body);
            painter.rect_stroke(
                base,
                4,
                Stroke::new(1.0_f32, outline),
                egui::StrokeKind::Inside,
            );
        }
        let pitches = track
            .notes
            .iter()
            .fold((127, 0), |(lo, hi), n| (lo.min(n.key), hi.max(n.key)));
        for note in &track.notes {
            let x = x_of(note.start);
            let right = x_of(note.start + note.frames);
            let offset = f32::from(pitches.1 - note.key + 1)
                / f32::from((pitches.1 - pitches.0).saturating_add(2))
                * (ROW - 20.);
            let rect = Rect::from_min_max(
                egui::pos2(x, y + 6.0 + offset),
                egui::pos2(right.max(x + 2.0), y + 9.0 + offset),
            );
            if rect.intersects(visible) {
                painter.rect_filled(rect, 1, if track.muted { MUTED } else { lane.ink });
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
    for (rect, lane, name) in clip_previews {
        painter.rect_filled(rect, 4, colors.drag_body(lane));
        painter.rect_stroke(
            rect,
            4,
            Stroke::new(1_f32, lane.ink),
            egui::StrokeKind::Inside,
        );
        if rect.width() > 18. {
            painter.with_clip_rect(rect.intersect(visible)).text(
                rect.left_top() + egui::vec2(6., 8.),
                egui::Align2::LEFT_CENTER,
                name,
                FontId::proportional(13.),
                lane.text,
            );
        }
    }
    if let Some(y) = track_preview {
        whole.hline(
            pinned_left..=visible.right(),
            y,
            Stroke::new(2_f32, colors.accent),
        );
    }
    if !ui.input(|input| input.pointer.any_down()) {
        *state.drag = None;
    }
    let cursor = *state.cursor;
    for section in &session.sections {
        let x = x_of(section.frame);
        if x >= visible.left() && x < visible.right() {
            painter.rect_filled(
                Rect::from_min_size(egui::pos2(x, ruler.bottom() - 4.), egui::vec2(18., 3.)),
                1,
                colors.accent,
            );
        }
    }
    painter.vline(
        x_of(cursor),
        area.y_range(),
        Stroke::new(
            1.5_f32,
            if state.record_mutes.is_some() {
                RECORDING
            } else {
                colors.playhead()
            },
        ),
    );
    let x = visible.left() + 10.;
    let top = area.top() + RULER + ROW * rows + 9.;
    let target = Rect::from_min_max(
        egui::pos2(x, top),
        egui::pos2(visible.right() - 10., top + 50.),
    );
    if target.is_positive() && target.intersects(visible) {
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let outline = if hovering {
            colors.accent
        } else {
            colors.border
        };
        let corners = [
            target.left_top(),
            target.right_top(),
            target.right_bottom(),
            target.left_bottom(),
            target.left_top(),
        ];
        for line in egui::Shape::dashed_line(&corners, Stroke::new(1.0_f32, outline), 5., 4.) {
            painter.add(line);
        }
        let result = ui
            .add_enabled_ui(!state.importing_blocked, |ui| {
                ui.put(
                    target,
                    egui::Button::new(
                        RichText::new("Drop a WAV or MIDI file here").color(colors.canvas_text()),
                    )
                    .frame(false),
                )
            })
            .inner;
        if result
            .on_hover_text(
                "Click to browse for a WAV. Drop a WAV or MIDI file to import at the playhead.",
            )
            .clicked()
        {
            command = Some(Command::Import);
        }
    }
    whole.vline(
        header_x,
        area.y_range(),
        Stroke::new(1.0_f32, colors.border),
    );
    let head = x_of(cursor);
    if visible.x_range().contains(head) {
        painter.circle_filled(
            egui::pos2(head, area.top() + RULER - 4.),
            3.5,
            if colors.chrome().is_some() {
                colors.playhead()
            } else {
                colors.accent
            },
        );
    }
    (edit, command)
}

fn track_menu(response: &egui::Response, id: Uuid) -> Option<Command> {
    egui::Popup::context_menu(response)
        .show(|ui| {
            for (label, command) in [
                ("Rename track", Command::RenameTrack(id)),
                ("Duplicate track", Command::DuplicateTrack(id)),
            ] {
                if ui.button(label).clicked() {
                    ui.close();
                    return Some(command);
                }
            }
            None
        })
        .and_then(|menu| menu.inner)
}

fn clip_menu(
    response: &egui::Response,
    copy_count: usize,
    track: Uuid,
    paste_count: usize,
    denoise: Option<(Uuid, bool)>,
    frame_of: impl Fn(f32) -> Frame,
) -> Option<Command> {
    let anchor = response.id.with("paste_frame");
    if response.secondary_clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        response
            .ctx
            .data_mut(|data| data.insert_temp(anchor, frame_of(pos.x)));
    }
    egui::Popup::context_menu(response)
        .show(|ui| {
            if copy_count > 0
                && ui
                    .button(if copy_count > 1 {
                        "Copy selected clips"
                    } else {
                        "Copy clip"
                    })
                    .clicked()
            {
                ui.close();
                return Some(Command::CopyClips);
            }
            let at = ui.data(|data| data.get_temp::<Frame>(anchor));
            let paste = ui.add_enabled(
                paste_count > 0 && at.is_some(),
                egui::Button::new(if paste_count > 1 {
                    "Paste clips here"
                } else {
                    "Paste clip here"
                }),
            );
            if paste.clicked()
                && let Some(at) = at
            {
                ui.close();
                return Some(Command::PasteClip { track, at });
            }
            if let Some((id, available)) = denoise
                && ui.add_enabled(available, egui::Button::new("Denoise"))
                    .on_hover_text("Reduce background noise in this clip. Available for undenoised clips on unfrozen tracks when stopped.")
                    .clicked()
            {
                ui.close();
                return Some(Command::Denoise(id));
            }
            None
        })
        .and_then(|menu| menu.inner)
}

fn track_value(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Uuid,
    label: &str,
    original: f32,
    range: std::ops::RangeInclusive<f32>,
    enabled: bool,
) -> Option<f32> {
    let key = ui.id().with((id, label));
    let mut value = ui.data(|d| d.get_temp(key)).unwrap_or(original);
    let response = ui
        .push_id(key, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                if label == "Gain" {
                    ui.spacing_mut().slider_width = 92.0;
                    ui.put(
                        rect,
                        egui::Slider::new(&mut value, range)
                            .show_value(false)
                            .step_by(0.1),
                    )
                } else {
                    ui.put(
                        rect,
                        egui::DragValue::new(&mut value)
                            .range(range)
                            .speed(0.02)
                            .fixed_decimals(2),
                    )
                }
            })
            .inner
        })
        .inner;
    let access = format!("{label} {value:+.2}");
    let widget = if label == "Gain" {
        egui::WidgetType::Slider
    } else {
        egui::WidgetType::DragValue
    };
    response.widget_info(|| egui::WidgetInfo::labeled(widget, enabled, &access));
    let response = response.on_hover_text(if label == "Gain" {
        "Track gain · drag to adjust"
    } else {
        "Track pan · drag to adjust"
    });
    if response.dragged() {
        ui.data_mut(|d| d.insert_temp(key, value));
        return None;
    }
    if response.drag_stopped() || response.changed() {
        ui.data_mut(|d| d.remove::<f32>(key));
        return (enabled && original != value).then_some(value);
    }
    None
}

fn apply(project: &mut Project, edit: Edit, selected_clips: &mut ClipSelection) -> Result<()> {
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
            Edit::Move(id, destination, start) => {
                session.move_clips(selected_clips.ids(), id, destination, start)?;
            }
            Edit::Fade(id, frames, fade_in) => {
                let clip = session
                    .tracks
                    .iter_mut()
                    .flat_map(|track| &mut track.clips)
                    .find(|clip| clip.id == id)
                    .context("Clip no longer exists")?;
                if fade_in {
                    clip.fade_in = frames;
                } else {
                    clip.fade_out = frames;
                }
            }
            Edit::Remove(id) => session.remove_clip(id)?,
            Edit::Paint(id, through) => session.paint_repeats(id, through)?,
            Edit::ReorderTrack(id, slot) => session.reorder_track(id, slot)?,
            Edit::Take(track, clip) => {
                session.select_take(track, clip)?;
                return Ok(Some(clip));
            }
            Edit::KeepTake(track, clip) => session.keep_take(track, clip)?,
            Edit::Trim(id, at, start) => session.trim(id, at, start)?,
            Edit::Split(id, at) => return Ok(Some(session.split(id, at)?)),
            Edit::Duplicate(id) => {
                let (track, source) = session
                    .tracks
                    .iter()
                    .find_map(|track| {
                        track
                            .clips
                            .iter()
                            .find(|clip| clip.id == id)
                            .map(|clip| (track.id, clip))
                    })
                    .context("Clip no longer exists")?;
                let at = source.start + source.frames(&session.assets[&source.asset]);
                return Ok(Some(session.paste_clip(&source.clone(), track, at)?));
            }
        }
        Ok(None)
    })?;
    if let Some(id) = selected {
        selected_clips.select(id);
    } else if matches!(edit, Edit::Remove(_)) {
        selected_clips.clear();
    }
    Ok(())
}
