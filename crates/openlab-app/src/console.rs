use crate::{
    MUTED,
    design::{self, Colors},
    editors::Editors,
};
use anyhow::Result;
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use openlab_core::Uuid;
use openlab_project::Project;
use std::collections::HashSet;

fn segment_color(db: f32, threshold: f32, green: Color32) -> Color32 {
    if db < threshold {
        Color32::from_rgb(52, 59, 68)
    } else if threshold >= -1. {
        crate::RECORDING
    } else if threshold >= -8. {
        Color32::from_rgb(236, 192, 102)
    } else {
        green
    }
}
pub fn meter(ui: &mut egui::Ui, levels: [f32; 2], width: f32, name: &str, green: Color32) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 16.), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let cells = 24;
    for (channel, level) in levels.into_iter().enumerate() {
        let db = 20.0 * level.log10();
        for i in 0..cells {
            let threshold = -60.0 + 60.0 * (i as f32 + 1.) / cells as f32;
            let col = segment_color(db, threshold, green);
            let cell = width / cells as f32;
            painter.rect_filled(
                egui::Rect::from_min_size(
                    rect.min + egui::vec2(i as f32 * cell, channel as f32 * 8.),
                    Vec2::new((cell - 1.).max(1.), 6.),
                ),
                1,
                col,
            );
        }
    }
    let describe = |v: f32| {
        if v > 0.0 {
            format!("{:.1} dBFS", 20. * v.log10())
        } else {
            "silence".into()
        }
    };
    let label = format!(
        "{name} peak meter, left {}, right {}",
        describe(levels[0]),
        describe(levels[1])
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, &label));
    response.on_hover_text(label);
}

pub struct View<'a> {
    pub busy: bool,
    pub colors: Colors,
    pub output_levels: [f32; 2],
    pub record_mutes: Option<&'a mut HashSet<Uuid>>,
}

pub fn show(
    ui: &mut egui::Ui,
    project: &mut Project,
    selected: &mut Option<Uuid>,
    selected_clip: &mut Option<Uuid>,
    editors: &mut Editors,
    view: View<'_>,
) -> Result<()> {
    let View {
        busy,
        colors,
        output_levels,
        record_mutes,
    } = view;
    let recording = record_mutes.is_some();
    let mut change = None;
    let mut record_mute = None;
    design::title(ui, "Mix console");
    if project.session().tracks.is_empty() {
        ui.label("Add an audio track, bus or instrument to start mixing.");
        return Ok(());
    }
    if recording {
        ui.label("Mute applies to backing playback until recording stops.");
    }
    ui.add_space(10.);
    egui::ScrollArea::both().show(ui, |ui| {
        ui.horizontal_top(|ui| {
            for (i, track) in project.session().tracks.iter().enumerate() {
                let lane = colors.lane(i, track.kind);
                let ink = lane.accent;
                ui.push_id(track.id, |ui| {
                    egui::Frame::new()
                        .fill(lane.header)
                        .stroke(Stroke::new(
                            1.0_f32,
                            if *selected == Some(track.id) {
                                ink
                            } else {
                                colors.border
                            },
                        ))
                        .corner_radius(6)
                        .inner_margin(10.)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(125.);
                                let (line, _) = ui
                                    .allocate_exact_size(Vec2::new(124., 3.), egui::Sense::hover());
                                ui.painter().rect_filled(line, 2, ink);
                                design::caption(ui, &format!("CHANNEL  {:02}", i + 1));
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(&track.name).strong())
                                            .truncate()
                                            .frame(false),
                                    )
                                    .clicked()
                                {
                                    *selected = Some(track.id);
                                    *selected_clip = None;
                                }
                                let mut gain = track.gain_db;
                                let mut pan = track.pan;
                                let mut mute = track.muted
                                    ^ record_mutes
                                        .as_ref()
                                        .is_some_and(|mutes| mutes.contains(&track.id));
                                let mut solo = track.solo;
                                ui.add_enabled_ui(!busy, |ui| {
                                    ui.horizontal(|ui| {
                                        let toggle =
                                            ui.add(egui::Button::new("Mute").selected(mute));
                                        toggle.widget_info(|| {
                                            egui::WidgetInfo::selected(
                                                egui::WidgetType::Button,
                                                !busy,
                                                mute,
                                                format!("Mute {}", track.name),
                                            )
                                        });
                                        if toggle.clicked() {
                                            mute = !mute;
                                            if recording {
                                                record_mute = Some(track.id);
                                            }
                                        }
                                        ui.add_enabled_ui(!recording, |ui| {
                                            ui.toggle_value(&mut solo, "Solo");
                                        });
                                    });
                                });
                                ui.add_enabled_ui(!busy && !recording, |ui| {
                                    ui.add_space(8.);
                                    ui.vertical_centered(|ui| {
                                        ui.spacing_mut().slider_width = 125.;
                                        let label = ui.label(
                                            RichText::new(format!("{gain:+.1} dB"))
                                                .monospace()
                                                .color(ink),
                                        );
                                        ui.add_enabled(
                                            track.gain_points.is_empty(),
                                            egui::Slider::new(&mut gain, -60.0..=12.)
                                                .vertical()
                                                .show_value(false)
                                                .step_by(0.1),
                                        )
                                        .labelled_by(label.id)
                                        .on_disabled_hover_text(
                                            "Gain automation controls this channel",
                                        );
                                    });
                                    let pan_label = ui.label(format!("Pan  {:+.0}%", pan * 100.));
                                    ui.add(
                                        egui::Slider::new(&mut pan, -1.0..=1.0)
                                            .show_value(false)
                                            .step_by(0.01),
                                    )
                                    .labelled_by(pan_label.id);
                                });
                                if !recording
                                    && (gain, pan, mute, solo)
                                        != (track.gain_db, track.pan, track.muted, track.solo)
                                {
                                    change = Some((track.id, gain, pan, mute, solo));
                                }
                                ui.separator();
                                if ui
                                    .add_enabled(
                                        track.frozen.is_none(),
                                        egui::Button::new(format!(
                                            "Inserts   {}",
                                            track.inserts.len()
                                        )),
                                    )
                                    .clicked()
                                {
                                    if *selected != Some(track.id) {
                                        *selected_clip = None;
                                    }
                                    *selected = Some(track.id);
                                    editors.rack = true;
                                }
                                let out = track
                                    .output
                                    .and_then(|id| {
                                        project.session().tracks.iter().find(|t| t.id == id)
                                    })
                                    .map_or("Master", |t| t.name.as_str());
                                ui.label(
                                    RichText::new(format!("Out  /  {out}")).small().color(MUTED),
                                );
                            });
                        });
                });
            }
            egui::Frame::new()
                .fill(colors.surface)
                .inner_margin(12)
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(120.);
                        let (line, _) =
                            ui.allocate_exact_size(Vec2::new(118., 3.), egui::Sense::hover());
                        ui.painter().rect_filled(line, 2, colors.meter_green());
                        design::caption(ui, "DEVICE OUT");
                        ui.heading("Master");
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(118., 202.), egui::Sense::hover());
                        let p = ui.painter_at(rect);
                        let top = rect.top() + 8.;
                        let height = 182.;
                        for (ch, level) in output_levels.into_iter().enumerate() {
                            let db = 20. * level.log10();
                            for step in 0..36 {
                                let threshold = -60. + 60. * (step as f32 + 1.) / 36.;
                                let color = segment_color(db, threshold, colors.meter_green());
                                let pos = egui::pos2(
                                    rect.left() + 12. + ch as f32 * 20.,
                                    top + height * (1. - (step + 1) as f32 / 36.),
                                );
                                p.rect_filled(
                                    egui::Rect::from_min_size(
                                        pos,
                                        Vec2::new(16., height / 36. - 1.),
                                    ),
                                    1,
                                    color,
                                );
                            }
                        }
                        for db in [0, 6, 12, 24, 36, 48, 60] {
                            p.text(
                                egui::pos2(rect.left() + 62., top + height * db as f32 / 60.),
                                egui::Align2::LEFT_CENTER,
                                format!("{}", -db),
                                egui::FontId::monospace(10.),
                                MUTED,
                            );
                        }
                        ui.label(
                            RichText::new("L    R     dBFS")
                                .monospace()
                                .small()
                                .color(MUTED),
                        );
                    });
                });
        });
    });
    if let (Some(id), Some(mutes)) = (record_mute, record_mutes) {
        crate::timeline::toggle_record_mute(mutes, id);
    }
    if let Some((id, gain, pan, mute, solo)) = change {
        project.edit(|s| {
            let t = s.tracks.iter_mut().find(|t| t.id == id).unwrap();
            t.gain_db = gain;
            t.pan = pan;
            t.muted = mute;
            t.solo = solo;
            Ok(())
        })?;
    }
    Ok(())
}
