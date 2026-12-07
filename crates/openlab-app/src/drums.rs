use crate::{BLUE, PURPLE, RAISED, editors::Editors, waveforms::Waveforms};
use anyhow::{Context, Result};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use openlab_core::{
    DrumChannel, DrumSource, Frame, MAX_TIMELINE_FRAMES, Note, STOCK_DRUMS, Track, Uuid,
    release_frames, stock_drum_frames, stock_drum_name,
};
use openlab_project::Project;

#[derive(Default)]
pub struct Inspector {
    pub selected: Option<(Uuid, u8)>,
    stock_wave: Option<(u8, u32, [[f32; 2]; 96])>,
}

pub enum Command {
    Import {
        track: Uuid,
        replace: Option<u8>,
    },
    Preview {
        track: Uuid,
        key: u8,
        pitch: Option<u8>,
    },
    Seek(Frame),
}

enum Edit {
    AddStock(u8),
    Set(DrumChannel),
    RemoveChannel(u8),
    AddStep(Note),
    ClearStep { key: u8, start: Frame, step: Frame },
    Velocity(usize, u8),
}

pub fn show(
    ctx: &egui::Context,
    project: &mut Project,
    track_id: Uuid,
    state: &mut Editors,
    view: crate::editors::View,
    waves: &mut Waveforms,
) -> Result<Option<Command>> {
    let track = project
        .session()
        .tracks
        .iter()
        .find(|track| track.id == track_id)
        .context("Drum track is missing")?;
    let channels = track.drum_channels();
    let rate = project.session().sample_rate;
    let mut edit = None;
    let mut command = None;
    let mut open = state.midi;
    let busy = view.busy;
    let browse_blocked = view.browse_blocked;
    let playhead = (browse_blocked && !busy).then_some(view.cursor);
    let rack = egui::Window::new("Drum sequencer")
        .id(egui::Id::new("openlab_drum_rack"))
        .open(&mut open)
        .default_width(654.)
        .default_height(270.)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&track.name).strong().size(16.));
                ui.separator();
                ui.add_enabled_ui(!busy, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.bpm)
                            .range(40..=240)
                            .suffix(" BPM"),
                    );
                    let step = Frame::from(rate) * 60 / (Frame::from(state.bpm) * 4);
                    let max = (MAX_TIMELINE_FRAMES / (step * 16)) as u32;
                    state.bar = state.bar.clamp(1, max);
                    ui.add(
                        egui::DragValue::new(&mut state.bar)
                            .range(1..=max)
                            .prefix("Bar "),
                    );
                    ui.separator();
                    ui.add_enabled_ui(track.free_drum_key().is_some(), |ui| {
                        ui.menu_button("Add stock sound", |ui| {
                            for &voice in STOCK_DRUMS {
                                if ui.button(stock_drum_name(voice)).clicked() {
                                    edit = Some(Edit::AddStock(voice));
                                    ui.close();
                                }
                            }
                        });
                        if ui
                            .add_enabled(!browse_blocked, egui::Button::new("Add WAV channel"))
                            .on_disabled_hover_text("Stop transport to browse for a sample")
                            .clicked()
                        {
                            command = Some(Command::Import {
                                track: track_id,
                                replace: None,
                            });
                        }
                    });
                });
            });
            ui.separator();
            ui.add_enabled_ui(!busy, |ui| {
                let view = GridView {
                    rate,
                    playhead,
                    width: ui.available_width(),
                };
                egui::ScrollArea::both()
                    .max_height(360.)
                    .auto_shrink([true, true])
                    .show(ui, |ui| {
                        step_grid(ui, track, &channels, view, state, &mut edit);
                    });
            });
        });
    state.midi = open;
    if !open {
        state.drum.selected = None;
        if state.drum_roll.is_open_for(track_id) {
            state.drum_roll.close();
        }
    }
    if let Some((owner, key)) = state.drum.selected
        && owner == track_id
        && !state.drum_roll.is_open_for(track_id)
        && let Some(channel) = channels.iter().find(|channel| channel.key == key)
    {
        let mut inspector_open = true;
        let mut close_inspector = false;
        let mut draft = channel.clone();
        let mut sampler = egui::Window::new("Drum sampler")
            .id(egui::Id::new("openlab_drum_sampler"))
            .open(&mut inspector_open)
            .default_width(540.)
            .max_height(490.)
            .vscroll(true);
        if let Some(rack) = rack {
            let rack = rack.response.rect;
            let screen = ctx.content_rect();
            let side = rack.right() + 8.;
            if side + 554. <= screen.right() {
                sampler = sampler.default_pos(egui::pos2(side, rack.top()));
            }
        }
        sampler.show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(&draft.name);
                if ui.button("Open piano roll").clicked() {
                    state.drum_roll.open(track_id, key, state.bar);
                }
                if ui.button("Close sampler").clicked() {
                    close_inspector = true;
                }
                if ui
                    .add_enabled(!busy, egui::Button::new("Preview sound"))
                    .clicked()
                {
                    command = Some(Command::Preview {
                        track: track_id,
                        key,
                        pitch: None,
                    });
                }
            });
            waveform(ui, project, &draft, rate, &mut state.drum, waves);
            ui.add_enabled_ui(!busy, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!browse_blocked, egui::Button::new("Replace WAV"))
                        .on_disabled_hover_text("Stop transport to browse for a sample")
                        .clicked()
                    {
                        command = Some(Command::Import {
                            track: track_id,
                            replace: Some(key),
                        });
                    }
                    ui.menu_button("Use stock sound", |ui| {
                        for &voice in STOCK_DRUMS {
                            let name = stock_drum_name(voice);
                            if ui
                                .selectable_label(draft.source == DrumSource::Stock(voice), &name)
                                .clicked()
                            {
                                draft.change_source(DrumSource::Stock(voice), name);
                                ui.close();
                            }
                        }
                    });
                    ui.checkbox(&mut draft.muted, "Mute channel");
                });
                ui.separator();
                ui.columns(2, |cols| {
                    cols[0].label(RichText::new("Level and pitch").strong());
                    cols[0].add(
                        egui::DragValue::new(&mut draft.gain_db)
                            .range(-60.0..=12.0)
                            .speed(0.25)
                            .prefix("Gain ")
                            .suffix(" dB"),
                    );
                    cols[0].add(
                        egui::DragValue::new(&mut draft.pan)
                            .range(-1.0..=1.0)
                            .speed(0.01)
                            .prefix("Pan ")
                            .fixed_decimals(2),
                    );
                    cols[0].add(
                        egui::DragValue::new(&mut draft.pitch)
                            .range(-24.0..=24.0)
                            .speed(0.1)
                            .prefix("Pitch ")
                            .suffix(" st"),
                    );
                    cols[0].checkbox(&mut draft.reverse, "Reverse");
                    cols[0].checkbox(&mut draft.normalize, "Normalize");
                    cols[0].checkbox(&mut draft.remove_dc, "Remove DC offset");
                    cols[1].label(RichText::new("Trim and fades").strong());
                    let max_start = draft.end - 0.001;
                    percent(
                        &mut cols[1],
                        &mut draft.start,
                        "Start",
                        0.0..=max_start.max(0.),
                    );
                    let min_end = (draft.start + 0.001).min(1.);
                    percent(&mut cols[1], &mut draft.end, "End", min_end..=1.);
                    percent(&mut cols[1], &mut draft.fade_in, "Fade in", 0.0..=1.0);
                    percent(&mut cols[1], &mut draft.fade_out, "Fade out", 0.0..=1.0);
                    cols[1].checkbox(&mut draft.invert, "Invert polarity");
                    cols[1].checkbox(&mut draft.swap_stereo, "Swap stereo");
                });
                ui.separator();
                if ui.button("Remove channel").clicked() {
                    edit = Some(Edit::RemoveChannel(key));
                    close_inspector = true;
                } else if &draft != channel {
                    edit = Some(Edit::Set(draft));
                }
            });
        });
        if !inspector_open || close_inspector {
            state.drum.selected = None;
        }
    }
    if let Some(edit) = edit {
        let selected = project.edit(|session| {
            let track = session
                .tracks
                .iter_mut()
                .find(|track| track.id == track_id)
                .context("Drum track is missing")?;
            match edit {
                Edit::AddStock(voice) => {
                    let key = track
                        .free_drum_key()
                        .context("All 128 drum channels are assigned")?;
                    track
                        .edit_drum_channels()
                        .push(DrumChannel::stock(key, voice));
                    Ok(Some(key))
                }
                Edit::Set(channel) => {
                    let row = track
                        .edit_drum_channels()
                        .iter_mut()
                        .find(|row| row.key == channel.key)
                        .context("Drum channel is missing")?;
                    *row = channel;
                    Ok(None)
                }
                Edit::RemoveChannel(key) => {
                    track.edit_drum_channels().retain(|row| row.key != key);
                    track.notes.retain(|note| note.key != key);
                    Ok(None)
                }
                Edit::AddStep(note) => {
                    track.notes.push(note);
                    Ok(None)
                }
                Edit::ClearStep { key, start, step } => {
                    track.notes.retain(|note| {
                        note.key != key || !(start..start + step).contains(&note.start)
                    });
                    Ok(None)
                }
                Edit::Velocity(i, velocity) => {
                    track.notes[i].velocity = velocity;
                    Ok(None)
                }
            }
        })?;
        if let Some(key) = selected {
            state.drum.selected = Some((track_id, key));
        }
    }
    if state.drum_roll.is_open_for(track_id) {
        let roll_command = crate::drum_roll::show(
            ctx,
            project,
            track_id,
            &view,
            state.bpm,
            &mut state.drum_roll,
        )?;
        return Ok(roll_command.or(command));
    }
    Ok(command)
}

struct GridView {
    rate: u32,
    playhead: Option<Frame>,
    width: f32,
}

fn step_grid(
    ui: &mut egui::Ui,
    track: &Track,
    channels: &[DrumChannel],
    view: GridView,
    state: &mut Editors,
    edit: &mut Option<Edit>,
) {
    let GridView {
        rate,
        playhead,
        width,
    } = view;
    let step = Frame::from(rate) * 60 / (Frame::from(state.bpm) * 4);
    let begin = Frame::from(state.bar - 1) * step * 16;
    let channel_size = [130., 26.];
    let roll_size = [43., 26.];
    let step_size = [22., 26.];
    let gap = 4.;
    let header = channel_size[0] + roll_size[0] + 2. * gap;
    let bar_width = (step_size[0] + gap) * 16.;
    let remaining = ((MAX_TIMELINE_FRAMES - begin) / (step * 16)).max(1) as usize;
    let bars = (((width - header + gap) / bar_width).floor() as usize).clamp(1, remaining.min(16));
    let columns = bars * 16;
    let end = begin + step * columns as Frame;
    let mut cells = vec![None; 128 * columns];
    for (index, note) in track.notes.iter().enumerate() {
        if (begin..end).contains(&note.start) {
            let column = ((note.start - begin) / step) as usize;
            cells[usize::from(note.key) * columns + column].get_or_insert(index);
        }
    }
    let beat = playhead
        .filter(|&frame| (begin..end).contains(&frame))
        .map(|frame| ((frame - begin) / step) as usize);
    ui.spacing_mut().item_spacing = Vec2::splat(gap);
    ui.horizontal(|ui| {
        ui.add_space(header - gap);
        for bar in 0..bars {
            ui.add_sized(
                [bar_width - gap, 18.],
                egui::Label::new(RichText::new(format!("Bar {}", state.bar + bar as u32)).small()),
            );
        }
    });
    ui.horizontal(|ui| {
        ui.add_sized(channel_size, egui::Label::new("Sound"));
        ui.add_sized(roll_size, egui::Label::new("Roll"));
        for column in 0..columns {
            let text = RichText::new(format!("{:02}", column % 16 + 1))
                .monospace()
                .small();
            let text = if beat == Some(column) {
                text.color(PURPLE).strong()
            } else {
                text
            };
            ui.add_sized(step_size, egui::Label::new(text));
        }
    });
    for channel in channels {
        ui.push_id(channel.key, |ui| {
            ui.horizontal(|ui| {
                let label = egui::Button::new(&channel.name)
                    .truncate()
                    .selected(state.drum.selected == Some((track.id, channel.key)));
                if ui
                    .add_sized(channel_size, label)
                    .on_hover_text("Open sampler")
                    .clicked()
                {
                    state.drum.selected = Some((track.id, channel.key));
                }
                let open_roll = ui.add_sized(roll_size, egui::Button::new("Roll"));
                open_roll.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        format!("Piano roll for {}", channel.name),
                    )
                });
                if open_roll
                    .on_hover_text("Open this sound’s piano roll")
                    .clicked()
                {
                    state.drum_roll.open(track.id, channel.key, state.bar);
                }
                let row = &cells[usize::from(channel.key) * columns..][..columns];
                for (column, &cell) in row.iter().enumerate() {
                    let start = begin + column as Frame * step;
                    let active = cell.is_some();
                    let fill = if active && channel.muted {
                        PURPLE.gamma_multiply(0.46)
                    } else if active {
                        PURPLE
                    } else if column / 4 % 2 == 0 {
                        RAISED
                    } else {
                        BLUE.gamma_multiply(0.28)
                    };
                    let mut button = egui::Button::new("").fill(fill);
                    if beat == Some(column) {
                        button = button.stroke(Stroke::new(1_f32, PURPLE));
                    }
                    let bar = state.bar + (column / 16) as u32;
                    let number = column % 16 + 1;
                    let name = if bar == 1 {
                        format!("{} step {number}", channel.name)
                    } else {
                        format!("{} bar {bar} step {number}", channel.name)
                    };
                    let response = ui.add_sized(step_size, button);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &name)
                    });
                    if active {
                        ui.painter().circle_filled(
                            response.rect.center(),
                            3.,
                            ui.visuals().text_color(),
                        );
                    }
                    if response.clone().on_hover_text(&name).clicked() {
                        if cell.is_some() {
                            *edit = Some(Edit::ClearStep {
                                key: channel.key,
                                start,
                                step,
                            });
                        } else {
                            let frames = step.min(
                                MAX_TIMELINE_FRAMES.saturating_sub(start + release_frames(rate)),
                            );
                            if frames > 0 {
                                *edit = Some(Edit::AddStep(Note {
                                    start,
                                    frames,
                                    key: channel.key,
                                    velocity: 100,
                                    drum_pitch: None,
                                }));
                            }
                        }
                    }
                    if let Some(i) = cell {
                        response.context_menu(|ui| {
                            let mut velocity = track.notes[i].velocity;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut velocity)
                                        .range(1..=127)
                                        .prefix("Velocity "),
                                )
                                .changed()
                            {
                                *edit = Some(Edit::Velocity(i, velocity));
                            }
                            if ui.button("Clear step").clicked() {
                                *edit = Some(Edit::ClearStep {
                                    key: channel.key,
                                    start,
                                    step,
                                });
                                ui.close();
                            }
                        });
                    }
                }
            });
        });
    }
}

fn percent(ui: &mut egui::Ui, value: &mut f32, label: &str, range: std::ops::RangeInclusive<f32>) {
    ui.add(
        egui::DragValue::from_get_set(|update| {
            if let Some(percent) = update {
                *value = (percent / 100.) as f32;
            }
            f64::from(*value) * 100.
        })
        .range(f64::from(*range.start()) * 100. ..=f64::from(*range.end()) * 100.)
        .prefix(format!("{label} "))
        .suffix("%")
        .speed(0.5)
        .fixed_decimals(1),
    );
}

fn waveform(
    ui: &mut egui::Ui,
    project: &Project,
    channel: &DrumChannel,
    rate: u32,
    state: &mut Inspector,
    waves: &mut Waveforms,
) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(220.), 91.),
        egui::Sense::hover(),
    );
    let p = ui.painter_at(rect);
    let ink = BLUE;
    p.rect_filled(rect, 5, ui.visuals().extreme_bg_color);
    let mid = rect.center().y;
    p.hline(
        rect.x_range(),
        mid,
        Stroke::new(1_f32, ui.visuals().widgets.inactive.bg_stroke.color),
    );
    let bins = match channel.source {
        DrumSource::Stock(key) => {
            let cache = state
                .stock_wave
                .get_or_insert_with(|| (key, rate, openlab_engine::stock_drum_waveform(key, rate)));
            if (cache.0, cache.1) != (key, rate) {
                *cache = (key, rate, openlab_engine::stock_drum_waveform(key, rate));
            }
            ui.label(format!(
                "Stock · {:.3} s",
                stock_drum_frames(key, rate) as f64 / f64::from(rate)
            ));
            Some(cache.2)
        }
        DrumSource::Sample(id) => {
            let asset = &project.session().assets[&id];
            ui.label(format!(
                "WAV · {:.3} s",
                asset.frames as f64 / f64::from(rate)
            ));
            match waves.get(id, project, ui.ctx()) {
                Some(Ok(peaks)) => Some(std::array::from_fn(|i| {
                    let from = i as Frame * asset.frames / 96;
                    let to = ((i as Frame + 1) * asset.frames / 96)
                        .max(from + 1)
                        .min(asset.frames);
                    peaks.range(from, to)
                })),
                Some(Err(error)) => {
                    ui.colored_label(crate::ERROR, error);
                    None
                }
                None => {
                    ui.label("Reading waveform…");
                    None
                }
            }
        }
    };
    if let Some(bins) = bins {
        let peak = bins
            .iter()
            .flat_map(|bin| bin.iter())
            .map(|s| s.abs())
            .fold(0., f32::max)
            .max(0.001);
        for (i, [low, high]) in bins.into_iter().enumerate() {
            let phase = (i as f32 + 0.5) / 96.;
            let x = rect.left() + rect.width() * phase;
            let color = if (channel.start..=channel.end).contains(&phase) {
                ink
            } else {
                Color32::GRAY
            };
            let scale = rect.height() * 0.41 / peak;
            p.vline(
                x,
                mid - high * scale..=mid - low * scale + 1.,
                Stroke::new(2_f32, color),
            );
        }
    }
    for edge in [channel.start, channel.end] {
        p.vline(
            rect.left() + rect.width() * edge,
            rect.y_range(),
            Stroke::new(1.5_f32, PURPLE),
        );
    }
}
