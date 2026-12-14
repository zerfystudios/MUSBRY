use crate::{BLUE, MUTED, PURPLE, drums::Command, editors::View};
use anyhow::{Context, Result};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use openlab_core::{DRUM_ROOT, Frame, MAX_TIMELINE_FRAMES, Note, Track, Uuid, release_frames};
use openlab_project::Project;

const KEYS: u8 = 25;
const KEY_WIDTH: f32 = 58.;
const ROW: f32 = 15.;
const RULER: f32 = 26.;
const VELOCITY: f32 = 96.;

#[derive(Clone, Copy, Default, PartialEq)]
enum Tool {
    #[default]
    Draw,
    Select,
    Erase,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Snap {
    Off,
    Beat,
    Eighth,
    #[default]
    Sixteenth,
    ThirtySecond,
    Triplet,
}

impl Snap {
    const VALUES: [Self; 6] = [
        Self::Off,
        Self::Beat,
        Self::Eighth,
        Self::Sixteenth,
        Self::ThirtySecond,
        Self::Triplet,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Beat => "Beat",
            Self::Eighth => "1/8",
            Self::Sixteenth => "1/16",
            Self::ThirtySecond => "1/32",
            Self::Triplet => "1/8 triplet",
        }
    }

    fn frames(self, beat: Frame) -> Frame {
        match self {
            Self::Off => 1,
            Self::Beat => beat,
            Self::Eighth => beat / 2,
            Self::Sixteenth => beat / 4,
            Self::ThirtySecond => beat / 8,
            Self::Triplet => beat / 3,
        }
    }
}

enum Gesture {
    Draw { start: Frame, pitch: u8 },
    Move { origin: Pos2, reference: usize },
    Resize { origin: Pos2, reference: usize },
    Select(Pos2),
    Velocity(usize),
}

enum Edit {
    Insert(Vec<Note>),
    Replace(Vec<(usize, Note)>),
    Remove(Vec<usize>),
}

#[derive(Default)]
pub struct Roll {
    target: Option<(Uuid, u8)>,
    revision: Option<u64>,
    selection: Vec<usize>,
    clipboard: Vec<Note>,
    gesture: Option<Gesture>,
    tool: Tool,
    snap: Snap,
    bar: u32,
    bars: u8,
    low: u8,
    anchor: Option<Frame>,
    ghosts: bool,
}

impl Roll {
    pub fn open(&mut self, track: Uuid, key: u8, bar: u32) {
        if self.target == Some((track, key)) {
            return;
        }
        self.target = Some((track, key));
        self.revision = None;
        self.gesture = None;
        self.selection.clear();
        self.anchor = None;
        self.bar = bar.max(1);
        self.bars = 2;
        self.low = DRUM_ROOT - 12;
    }

    pub fn is_open_for(&self, track: Uuid) -> bool {
        self.target.is_some_and(|(owner, _)| owner == track)
    }

    pub fn close(&mut self) {
        self.target = None;
        self.gesture = None;
    }
}

pub fn show(
    ctx: &egui::Context,
    project: &mut Project,
    id: Uuid,
    view: &View,
    bpm: u32,
    state: &mut Roll,
) -> Result<Option<Command>> {
    let Some((owner, key)) = state.target else {
        return Ok(None);
    };
    if owner != id {
        return Ok(None);
    }
    let song = project.session();
    let track = song
        .tracks
        .iter()
        .find(|track| track.id == owner)
        .context("Drum track is missing")?;
    let channels = track.drum_channels();
    let Some(channel) = channels.iter().find(|channel| channel.key == key) else {
        state.close();
        return Ok(None);
    };
    if state.revision != Some(song.revision) {
        state.selection.clear();
        state.gesture = None;
        state.revision = Some(song.revision);
    }
    // Use the same sixteenth-note frame clock as the step rack.
    let beat = Frame::from(song.sample_rate) * 60 / (Frame::from(bpm.max(1)) * 4) * 4;
    let limit = MAX_TIMELINE_FRAMES - release_frames(song.sample_rate);
    let max_bar = (limit / (4 * beat)) as u32;
    let mut visible = true;
    let mut close = false;
    let mut edit = None;
    let mut command = None;
    egui::Window::new("Drum piano roll")
        .id(egui::Id::new("openlab_drum_piano_roll"))
        .open(&mut visible)
        .order(egui::Order::Foreground)
        .default_width(940.)
        .default_pos(egui::pos2(160., 112.))
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&channel.name).strong().size(16.));
                if ui.button("Back to drum rack").clicked() {
                    close = true;
                }
                ui.separator();
                for (tool, label) in [
                    (Tool::Draw, "Draw"),
                    (Tool::Select, "Select"),
                    (Tool::Erase, "Erase"),
                ] {
                    if ui.selectable_label(tool == state.tool, label).clicked() {
                        state.tool = tool;
                        state.gesture = None;
                    }
                }
                egui::ComboBox::from_id_salt("drum_snap")
                    .selected_text(format!("Snap {}", state.snap.label()))
                    .show_ui(ui, |ui| {
                        for snap in Snap::VALUES {
                            ui.selectable_value(&mut state.snap, snap, snap.label());
                        }
                    });
                ui.checkbox(&mut state.ghosts, "Ghost notes");
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut state.bar)
                        .range(1..=max_bar)
                        .prefix("Bar "),
                );
                egui::ComboBox::from_id_salt("drum_span")
                    .selected_text(format!("{} bars", state.bars))
                    .show_ui(ui, |ui| {
                        for bars in [1, 2, 4, 8] {
                            ui.selectable_value(&mut state.bars, bars, format!("{bars} bars"));
                        }
                    });
                ui.add(
                    egui::DragValue::new(&mut state.low)
                        .range(0..=128 - KEYS)
                        .prefix("Lowest key "),
                );
                ui.separator();
                ui.add_enabled_ui(!view.busy, |ui| {
                    if ui.button("Copy notes").clicked() {
                        copy_notes(ui.ctx(), track, state);
                    }
                    if ui
                        .add_enabled(
                            !state.clipboard.is_empty(),
                            egui::Button::new("Paste notes"),
                        )
                        .clicked()
                    {
                        edit = paste(
                            state,
                            key,
                            (Frame::from(state.bar - 1) * beat * 4).min(limit),
                            limit,
                        );
                    }
                    if ui
                        .add_enabled(
                            !state.selection.is_empty() && state.snap != Snap::Off,
                            egui::Button::new("Quantize"),
                        )
                        .clicked()
                    {
                        edit = quantize(track, state, state.snap.frames(beat), limit);
                    }
                    if ui
                        .add_enabled(
                            !state.selection.is_empty(),
                            egui::Button::new("Delete notes"),
                        )
                        .clicked()
                    {
                        edit = Some(Edit::Remove(state.selection.clone()));
                    }
                });
            });
            state.bar = state.bar.clamp(1, max_bar);
            let width = ui.available_width().max(440.);
            let size = Vec2::new(width, RULER + f32::from(KEYS) * ROW + VELOCITY);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Drum piano roll grid")
            });
            let begin = Frame::from(state.bar - 1) * beat * 4;
            let scene = Scene::new(rect, begin, beat, state.bars, state.low, limit);
            if scene
                .grid
                .contains(ui.input(|input| input.pointer.hover_pos().unwrap_or(Pos2::ZERO)))
            {
                let scroll = ui.input(|input| input.smooth_scroll_delta.y);
                if scroll.abs() >= 6. {
                    let steps = (scroll / 18.).round().clamp(-12., 12.) as i16;
                    state.low =
                        (i16::from(state.low) + steps).clamp(0, i16::from(128 - KEYS)) as u8;
                }
            }
            let mut overlay = Vec::new();
            let mut box_select = None;
            if !view.busy {
                if let Some(shortcut) = shortcuts(ui.ctx(), track, state, key, &scene) {
                    edit = Some(shortcut);
                }
                if response.drag_started_by(egui::PointerButton::Primary)
                    && let Some(origin) = ui.input(|input| input.pointer.press_origin())
                {
                    start_gesture(
                        state,
                        &scene,
                        track,
                        key,
                        origin,
                        ui.input(|input| input.modifiers.shift),
                    );
                }
                if (response.clicked() || response.secondary_clicked())
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    match click(
                        state,
                        &scene,
                        track,
                        key,
                        pos,
                        response.secondary_clicked(),
                        ui.input(|i| i.modifiers),
                    ) {
                        Click::Edit(next) => edit = Some(next),
                        Click::Audition(pitch) => {
                            command = Some(Command::Preview {
                                track: id,
                                key,
                                pitch: Some(pitch),
                            })
                        }
                        Click::Seek(frame) => command = Some(Command::Seek(frame)),
                        Click::None => {}
                    }
                }
                if let Some(gesture) = state.gesture.as_ref()
                    && let Some(pos) = response
                        .interact_pointer_pos()
                        .or_else(|| ui.input(|i| i.pointer.interact_pos()))
                {
                    let finished = response.drag_stopped_by(egui::PointerButton::Primary);
                    if let Gesture::Select(origin) = gesture {
                        let area = Rect::from_two_pos(*origin, pos).intersect(scene.grid);
                        if finished {
                            state.selection = track
                                .notes
                                .iter()
                                .enumerate()
                                .filter(|(_, note)| {
                                    note.key == key && area.intersects(scene.note_rect(**note))
                                })
                                .map(|(index, _)| index)
                                .collect();
                        } else {
                            box_select = Some(area);
                        }
                    } else if let Some(next) = drag_edit(state, &scene, track, key, pos) {
                        if finished {
                            edit = Some(next);
                        } else {
                            match next {
                                Edit::Insert(notes) => overlay.extend(notes),
                                Edit::Replace(notes) => {
                                    overlay.extend(notes.into_iter().map(|(_, note)| note))
                                }
                                Edit::Remove(_) => {}
                            }
                        }
                    }
                }
            }
            if view.busy || !ui.input(|input| input.pointer.primary_down()) {
                state.gesture = None;
            }
            paint(
                ui,
                &scene,
                track,
                key,
                state,
                view.cursor,
                (&overlay, box_select),
            );
        });
    if close || !visible {
        state.close();
    }
    if let Some(edit) = edit {
        let affected = project.edit(|song| {
            let track = song
                .tracks
                .iter_mut()
                .find(|track| track.id == id)
                .context("Drum track is missing")?;
            match edit {
                Edit::Insert(notes) => {
                    if notes.iter().any(|note| note.drum_pitch.is_some()) {
                        track.edit_drum_channels();
                    }
                    let first = track.notes.len();
                    track.notes.extend(notes);
                    Ok((first..track.notes.len()).collect())
                }
                Edit::Replace(notes) => {
                    if notes.iter().any(|(_, note)| note.drum_pitch.is_some()) {
                        track.edit_drum_channels();
                    }
                    let mut selected = Vec::new();
                    for (i, note) in notes {
                        *track.notes.get_mut(i).context("Note has changed")? = note;
                        selected.push(i);
                    }
                    Ok(selected)
                }
                Edit::Remove(mut notes) => {
                    notes.sort_unstable();
                    notes.dedup();
                    for i in notes.into_iter().rev() {
                        track.notes.remove(i);
                    }
                    Ok(Vec::new())
                }
            }
        })?;
        state.selection = affected;
        state.revision = Some(project.session().revision);
    }
    Ok(command)
}

struct Scene {
    grid: Rect,
    velocity: Rect,
    keyboard: Rect,
    ruler: Rect,
    begin: Frame,
    end: Frame,
    beat: Frame,
    limit: Frame,
    low: u8,
}

impl Scene {
    fn new(rect: Rect, begin: Frame, beat: Frame, bars: u8, low: u8, limit: Frame) -> Self {
        let x = rect.left() + KEY_WIDTH;
        let y = rect.top() + RULER;
        let bottom = rect.bottom() - VELOCITY;
        let keyboard = Rect::from_min_max(egui::pos2(rect.left(), y), egui::pos2(x, bottom));
        let grid = Rect::from_min_max(egui::pos2(x, y), egui::pos2(rect.right(), bottom));
        let velocity = Rect::from_min_max(egui::pos2(x, bottom), rect.right_bottom());
        let ruler = Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(rect.right(), y));
        Self {
            grid,
            velocity,
            keyboard,
            ruler,
            begin,
            end: begin + beat * 4 * Frame::from(bars),
            beat,
            limit,
            low,
        }
    }

    fn x(&self, frame: Frame) -> f32 {
        self.grid.left()
            + ((frame as f64 - self.begin as f64) / (self.end - self.begin) as f64) as f32
                * self.grid.width()
    }

    fn frame(&self, x: f32) -> Frame {
        let fraction = (x - self.grid.left()) / self.grid.width();
        (self.begin as f64 + f64::from(fraction) * (self.end - self.begin) as f64)
            .round()
            .clamp(0., self.limit as f64) as Frame
    }

    fn position(&self, pitch: u8) -> f32 {
        self.grid.top() + f32::from(i16::from(self.low + KEYS - 1) - i16::from(pitch)) * ROW
    }

    fn pitch(&self, y: f32) -> u8 {
        (i16::from(self.low + KEYS - 1) - ((y - self.grid.top()) / ROW).floor() as i16)
            .clamp(0, 127) as u8
    }

    fn note_rect(&self, note: Note) -> Rect {
        let top = self.position(note.drum_pitch.unwrap_or(DRUM_ROOT));
        let left = self.x(note.start);
        Rect::from_min_max(
            egui::pos2(left, top + 1.),
            egui::pos2(
                self.x(note.start + note.frames).max(left + 3.),
                top + ROW - 1.,
            ),
        )
    }

    fn note_at(&self, track: &Track, key: u8, pos: Pos2) -> Option<usize> {
        if self.grid.contains(pos) {
            track
                .notes
                .iter()
                .rposition(|note| note.key == key && self.note_rect(*note).contains(pos))
        } else {
            None
        }
    }

    fn velocity_at(&self, track: &Track, key: u8, pos: Pos2, selected: &[usize]) -> Option<usize> {
        if !self.velocity.contains(pos) {
            return None;
        }
        track
            .notes
            .iter()
            .enumerate()
            .filter(|(_, note)| note.key == key && (self.x(note.start) - pos.x).abs() <= 9.)
            .min_by(|(a, na), (b, nb)| {
                (!selected.contains(a))
                    .cmp(&(!selected.contains(b)))
                    .then_with(|| {
                        (self.x(na.start) - pos.x)
                            .abs()
                            .total_cmp(&(self.x(nb.start) - pos.x).abs())
                    })
            })
            .map(|(i, _)| i)
    }

    fn value(&self, y: f32) -> u8 {
        (((self.velocity.bottom() - y) / self.velocity.height()) * 126. + 1.)
            .round()
            .clamp(1., 127.) as u8
    }
}

fn snapped(frame: Frame, step: Frame) -> Frame {
    ((frame + step / 2) / step) * step
}

fn select(state: &mut Roll, index: usize, add: bool) {
    if add {
        if let Some(i) = state.selection.iter().position(|&value| value == index) {
            state.selection.remove(i);
        } else {
            state.selection.push(index);
        }
    } else if !state.selection.contains(&index) {
        state.selection = vec![index];
    }
}

fn start_gesture(
    state: &mut Roll,
    scene: &Scene,
    track: &Track,
    key: u8,
    origin: Pos2,
    shift: bool,
) {
    state.gesture = if let Some(index) = scene.velocity_at(track, key, origin, &state.selection) {
        select(state, index, false);
        Some(Gesture::Velocity(index))
    } else if scene.grid.contains(origin) && state.tool != Tool::Erase {
        if let Some(index) = scene.note_at(track, key, origin) {
            select(state, index, false);
            let note = scene.note_rect(track.notes[index]);
            if note.right() - origin.x < 7. && note.width() >= 12. {
                Some(Gesture::Resize {
                    origin,
                    reference: index,
                })
            } else {
                Some(Gesture::Move {
                    origin,
                    reference: index,
                })
            }
        } else if shift || state.tool == Tool::Select {
            Some(Gesture::Select(origin))
        } else {
            let start = scene.frame(origin.x);
            let step = state.snap.frames(scene.beat);
            let start = (start / step * step).min(scene.limit - 1);
            Some(Gesture::Draw {
                start,
                pitch: scene.pitch(origin.y),
            })
        }
    } else {
        None
    };
}

enum Click {
    Edit(Edit),
    Audition(u8),
    Seek(Frame),
    None,
}

fn click(
    state: &mut Roll,
    scene: &Scene,
    track: &Track,
    key: u8,
    pos: Pos2,
    right: bool,
    modifiers: egui::Modifiers,
) -> Click {
    if !right && scene.keyboard.contains(pos) {
        return Click::Audition(scene.pitch(pos.y));
    }
    if !right && scene.ruler.contains(pos) {
        let frame = snapped(scene.frame(pos.x), state.snap.frames(scene.beat)).min(scene.limit);
        state.anchor = Some(frame);
        return Click::Seek(frame);
    }
    if !right && let Some(index) = scene.velocity_at(track, key, pos, &state.selection) {
        select(state, index, false);
        return Click::Edit(velocity(track, state, index, scene.value(pos.y)));
    }
    if !scene.grid.contains(pos) {
        return Click::None;
    }
    let frame = scene.frame(pos.x);
    let step = state.snap.frames(scene.beat);
    let at = (frame / step * step).min(scene.limit - 1);
    state.anchor = Some(at);
    if let Some(index) = scene.note_at(track, key, pos) {
        if right || state.tool == Tool::Erase {
            return Click::Edit(Edit::Remove(vec![index]));
        }
        select(state, index, modifiers.ctrl || modifiers.shift);
    } else if !right && state.tool == Tool::Draw && !modifiers.shift {
        let frames = if state.snap == Snap::Off {
            scene.beat / 4
        } else {
            step
        };
        return Click::Edit(Edit::Insert(vec![make_note(
            key,
            scene.pitch(pos.y),
            at,
            frames.min(scene.limit - at),
        )]));
    } else {
        state.selection.clear();
    }
    Click::None
}

fn make_note(key: u8, pitch: u8, start: Frame, frames: Frame) -> Note {
    Note {
        start,
        frames: frames.max(1),
        key,
        velocity: 100,
        drum_pitch: Some(pitch),
    }
}

fn velocity(track: &Track, state: &Roll, index: usize, value: u8) -> Edit {
    let indexes: &[usize] = if state.selection.contains(&index) {
        &state.selection
    } else {
        std::slice::from_ref(&index)
    };
    Edit::Replace(
        indexes
            .iter()
            .map(|&i| {
                (
                    i,
                    Note {
                        velocity: value,
                        ..track.notes[i]
                    },
                )
            })
            .collect(),
    )
}

fn drag_edit(state: &Roll, scene: &Scene, track: &Track, key: u8, pos: Pos2) -> Option<Edit> {
    let step = state.snap.frames(scene.beat);
    match *state.gesture.as_ref()? {
        Gesture::Draw { start, pitch } => {
            let end = snapped(scene.frame(pos.x), step);
            let first = start.min(end).min(scene.limit - 1);
            let end = start.max(end).max(first + step).min(scene.limit);
            Some(Edit::Insert(vec![make_note(
                key,
                pitch,
                first,
                end - first,
            )]))
        }
        Gesture::Move { origin, reference } => {
            let original = track.notes[reference];
            let delta = scene.frame(pos.x) as i64 - scene.frame(origin.x) as i64;
            let position = original.start.saturating_add_signed(delta);
            let dx = if delta == 0 {
                0
            } else {
                snapped(position, step) as i64 - original.start as i64
            };
            let dy = i16::from(scene.pitch(pos.y)) - i16::from(scene.pitch(origin.y));
            shift(track, state, dx, dy, scene.limit)
        }
        Gesture::Resize { origin, reference } => {
            let note = track.notes[reference];
            let delta = scene.frame(pos.x) as i64 - scene.frame(origin.x) as i64;
            let edge = (note.start + note.frames).saturating_add_signed(delta);
            let length = snapped(edge, step).saturating_sub(note.start).max(1);
            let change = length as i64 - note.frames as i64;
            Some(Edit::Replace(
                state
                    .selection
                    .iter()
                    .map(|&i| {
                        let old = track.notes[i];
                        let frames = old
                            .frames
                            .saturating_add_signed(change)
                            .clamp(1, scene.limit - old.start);
                        (
                            i,
                            Note {
                                frames,
                                drum_pitch: Some(old.drum_pitch.unwrap_or(DRUM_ROOT)),
                                ..old
                            },
                        )
                    })
                    .collect(),
            ))
        }
        Gesture::Velocity(i) => Some(velocity(track, state, i, scene.value(pos.y))),
        Gesture::Select(_) => None,
    }
}

fn selected_notes(track: &Track, state: &Roll) -> Vec<Note> {
    state.selection.iter().map(|&i| track.notes[i]).collect()
}

fn shift(track: &Track, state: &Roll, dx: i64, dy: i16, limit: Frame) -> Option<Edit> {
    let notes = selected_notes(track, state);
    let first = notes.iter().map(|n| n.start).min()?;
    let last = notes.iter().map(|n| n.start + n.frames).max()?;
    let low = notes
        .iter()
        .map(|n| n.drum_pitch.unwrap_or(DRUM_ROOT))
        .min()?;
    let high = notes
        .iter()
        .map(|n| n.drum_pitch.unwrap_or(DRUM_ROOT))
        .max()?;
    let dx = dx.clamp(-(first as i64), (limit - last) as i64);
    let dy = dy.clamp(-i16::from(low), 127 - i16::from(high));
    Some(Edit::Replace(
        state
            .selection
            .iter()
            .copied()
            .zip(notes.into_iter().map(|note| {
                let drum_pitch = if dy == 0 {
                    note.drum_pitch
                } else {
                    Some((i16::from(note.drum_pitch.unwrap_or(DRUM_ROOT)) + dy) as u8)
                };
                Note {
                    start: note.start.saturating_add_signed(dx),
                    drum_pitch,
                    ..note
                }
            }))
            .collect(),
    ))
}

fn paste(state: &Roll, key: u8, fallback: Frame, limit: Frame) -> Option<Edit> {
    insert_copy(
        &state.clipboard,
        key,
        state.anchor.unwrap_or(fallback),
        limit,
    )
}

fn insert_copy(notes: &[Note], key: u8, frame: Frame, limit: Frame) -> Option<Edit> {
    let begin = notes.iter().map(|n| n.start).min()?;
    let end = notes.iter().map(|n| n.start + n.frames).max()?;
    let at = frame.min(limit - (end - begin));
    Some(Edit::Insert(
        notes
            .iter()
            .map(|&note| Note {
                key,
                start: at + note.start - begin,
                ..note
            })
            .collect(),
    ))
}

fn quantize(track: &Track, state: &Roll, step: Frame, limit: Frame) -> Option<Edit> {
    (!state.selection.is_empty()).then(|| {
        Edit::Replace(
            state
                .selection
                .iter()
                .map(|&i| {
                    let note = track.notes[i];
                    (
                        i,
                        Note {
                            start: snapped(note.start, step).min(limit - note.frames),
                            ..note
                        },
                    )
                })
                .collect(),
        )
    })
}

const CLIPBOARD_HEADER: &str = "MUSBRY drum notes\n";
const CLIPBOARD_LIMIT: usize = 2 * 1024 * 1024;

fn copy_notes(ctx: &egui::Context, track: &Track, state: &mut Roll) {
    let notes = selected_notes(track, state);
    if notes.is_empty() {
        return;
    }
    if let Ok(payload) = serde_json::to_string(&notes)
        && payload.len() <= CLIPBOARD_LIMIT
    {
        ctx.copy_text(format!("{CLIPBOARD_HEADER}{payload}"));
    }
    state.clipboard = notes;
}

fn clipboard_notes(text: &str, limit: Frame) -> Option<Vec<Note>> {
    let payload = text
        .strip_prefix(CLIPBOARD_HEADER)
        .or_else(|| text.strip_prefix("OpenLab drum notes\n"))?;
    if payload.len() > CLIPBOARD_LIMIT {
        return None;
    }
    let notes: Vec<Note> = serde_json::from_str(payload).ok()?;
    notes
        .iter()
        .all(|note| {
            note.frames > 0
                && note
                    .start
                    .checked_add(note.frames)
                    .is_some_and(|end| end <= limit)
                && (1..=127).contains(&note.velocity)
                && note.drum_pitch.is_none_or(|pitch| pitch < 128)
        })
        .then_some(notes)
}

fn shortcuts(
    ctx: &egui::Context,
    track: &Track,
    state: &mut Roll,
    key: u8,
    scene: &Scene,
) -> Option<Edit> {
    use egui::{Key, Modifiers};
    if ctx
        .memory(|m| m.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
    {
        return None;
    }
    let clipboard_event = ctx.input_mut(|input| {
        let index = input.events.iter().position(|event| {
            matches!(
                event,
                egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
            )
        })?;
        Some(input.events.remove(index))
    });
    match clipboard_event {
        Some(egui::Event::Copy) => {
            copy_notes(ctx, track, state);
            return None;
        }
        Some(egui::Event::Cut) => {
            copy_notes(ctx, track, state);
            return Some(Edit::Remove(state.selection.clone()));
        }
        Some(egui::Event::Paste(text)) => {
            let notes = clipboard_notes(&text, scene.limit)?;
            state.clipboard = notes;
            return paste(state, key, scene.begin, scene.limit);
        }
        _ => {}
    }

    let has = |modifiers, key| ctx.input_mut(|i| i.consume_key(modifiers, key));
    if has(Modifiers::CTRL, Key::A) {
        state.selection = track
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.key == key)
            .map(|(i, _)| i)
            .collect();
    } else if has(Modifiers::CTRL, Key::D) {
        let notes = selected_notes(track, state);
        let end = notes.iter().map(|n| n.start + n.frames).max()?;
        return insert_copy(&notes, key, end, scene.limit);
    } else if has(Modifiers::NONE, Key::Delete) || has(Modifiers::NONE, Key::Backspace) {
        return Some(Edit::Remove(state.selection.clone()));
    } else if has(Modifiers::NONE, Key::ArrowUp) {
        return shift(track, state, 0, 1, scene.limit);
    } else if has(Modifiers::NONE, Key::ArrowDown) {
        return shift(track, state, 0, -1, scene.limit);
    } else if has(Modifiers::NONE, Key::ArrowLeft) {
        return shift(
            track,
            state,
            -(state.snap.frames(scene.beat) as i64),
            0,
            scene.limit,
        );
    } else if has(Modifiers::NONE, Key::ArrowRight) {
        return shift(
            track,
            state,
            state.snap.frames(scene.beat) as i64,
            0,
            scene.limit,
        );
    } else if has(Modifiers::NONE, Key::Escape) {
        state.selection.clear();
        state.gesture = None;
    }
    None
}

fn pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[usize::from(pitch % 12)], pitch / 12)
}

fn paint(
    ui: &egui::Ui,
    scene: &Scene,
    track: &Track,
    key: u8,
    state: &Roll,
    cursor: Frame,
    preview: (&[Note], Option<Rect>),
) {
    let (overlay, box_select) = preview;
    let p = ui.painter();
    let style = ui.visuals();
    let canvas = style.extreme_bg_color;
    let edge = style.widgets.inactive.bg_stroke.color;
    let solid = Stroke::new(1_f32, edge);
    let bg = style.widgets.inactive.bg_fill;
    let small = FontId::monospace(11.);
    p.rect_filled(scene.ruler, 0, bg);
    p.rect_filled(scene.velocity, 0, canvas);
    p.rect_filled(scene.grid, 0, canvas);
    for pitch in scene.low..scene.low + KEYS {
        let top = scene.position(pitch);
        let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
        let row = Rect::from_min_size(
            egui::pos2(scene.grid.left(), top),
            Vec2::new(scene.grid.width(), ROW),
        );
        let key_rect = Rect::from_min_size(
            egui::pos2(scene.keyboard.left(), top),
            Vec2::new(KEY_WIDTH, ROW - 1.),
        );
        let (color, text) = if pitch == DRUM_ROOT {
            (PURPLE.gamma_multiply(0.46), Color32::WHITE)
        } else if black {
            (bg.gamma_multiply(0.65), style.text_color())
        } else {
            (
                Color32::from_rgb(217, 219, 232),
                Color32::from_rgb(30, 33, 46),
            )
        };
        p.rect_filled(key_rect, 1, color);
        if !black || pitch == DRUM_ROOT {
            p.text(
                key_rect.right_center() - egui::vec2(5., 0.),
                Align2::RIGHT_CENTER,
                pitch_name(pitch),
                small.clone(),
                text,
            );
        }
        if black || pitch == DRUM_ROOT {
            p.rect_filled(
                row,
                0,
                if pitch == DRUM_ROOT {
                    PURPLE.gamma_multiply(0.15)
                } else {
                    bg.gamma_multiply(0.45)
                },
            );
        }
        p.hline(
            scene.grid.x_range(),
            top,
            Stroke::new(
                1_f32,
                edge.gamma_multiply(if pitch % 12 == 0 { 1. } else { 0.42 }),
            ),
        );
    }
    let beat_step = if state.snap == Snap::Off {
        scene.beat / 4
    } else {
        state.snap.frames(scene.beat)
    };
    for beat in (scene.begin..scene.end).step_by(scene.beat as usize) {
        let x = scene.x(beat);
        let bar = (beat / scene.beat).is_multiple_of(4);
        p.vline(
            x,
            scene.ruler.top()..=scene.velocity.bottom(),
            Stroke::new(if bar { 1.6_f32 } else { 1_f32 }, edge),
        );
        if bar {
            p.text(
                egui::pos2(x + 6., scene.ruler.center().y),
                Align2::LEFT_CENTER,
                format!("{}", beat / (scene.beat * 4) + 1),
                small.clone(),
                style.text_color(),
            );
        }
        for minor in
            (beat + beat_step..beat + scene.beat).step_by(beat_step.max(scene.beat / 8) as usize)
        {
            if state.snap == Snap::Off || beat_step > 1 {
                p.vline(
                    scene.x(minor),
                    scene.grid.top()..=scene.velocity.bottom(),
                    Stroke::new(1_f32, edge.gamma_multiply(0.44)),
                );
            }
        }
    }
    p.hline(scene.velocity.x_range(), scene.velocity.top(), solid);
    p.text(
        egui::pos2(scene.keyboard.left() + 6., scene.velocity.top() + 16.),
        Align2::LEFT_CENTER,
        "Velocity",
        FontId::proportional(11.),
        MUTED,
    );
    for level in [32., 64., 96.] {
        p.hline(
            scene.velocity.x_range(),
            scene.velocity.bottom() - scene.velocity.height() * level / 127.,
            Stroke::new(1_f32, edge.gamma_multiply(0.54)),
        );
    }
    let plot = p.with_clip_rect(scene.grid);
    for (i, note) in track
        .notes
        .iter()
        .enumerate()
        .filter(|(_, note)| note.key == key || state.ghosts)
    {
        let rect = scene.note_rect(*note);
        if !scene.grid.intersects(rect) {
            continue;
        }
        let selected = state.selection.contains(&i);
        let ghost = note.key != key;
        let fill = if ghost {
            edge.gamma_multiply(0.40)
        } else if selected {
            PURPLE
        } else {
            BLUE.gamma_multiply(0.76)
        };
        plot.rect_filled(rect, 3, fill);
        if !ghost {
            if rect.width() >= 21. {
                plot.with_clip_rect(rect).text(
                    rect.left_center() + egui::vec2(4., 0.),
                    Align2::LEFT_CENTER,
                    pitch_name(note.drum_pitch.unwrap_or(DRUM_ROOT)),
                    small.clone(),
                    Color32::WHITE,
                );
            }
            if (scene.begin..scene.end).contains(&note.start) {
                let x = scene.x(note.start);
                let y = scene.velocity.bottom()
                    - scene.velocity.height() * f32::from(note.velocity) / 127.;
                p.vline(x, y..=scene.velocity.bottom(), Stroke::new(2_f32, fill));
                p.circle_filled(egui::pos2(x, y), 3., fill);
            }
        }
    }
    for note in overlay {
        let rect = scene.note_rect(*note);
        plot.rect_filled(rect, 3, PURPLE.gamma_multiply(0.82));
        plot.rect_stroke(
            rect,
            3,
            Stroke::new(1_f32, Color32::WHITE),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(rect) = box_select {
        plot.rect_filled(rect, 2, PURPLE.gamma_multiply(0.21));
        plot.rect_stroke(
            rect,
            2,
            Stroke::new(1_f32, PURPLE),
            egui::StrokeKind::Inside,
        );
    }
    for (frame, color) in [
        (state.anchor.unwrap_or(cursor), PURPLE.gamma_multiply(0.60)),
        (cursor, BLUE),
    ] {
        if (scene.begin..scene.end).contains(&frame) {
            p.vline(
                scene.x(frame),
                scene.ruler.top()..=scene.velocity.bottom(),
                Stroke::new(1_f32, color),
            );
        }
    }
}
