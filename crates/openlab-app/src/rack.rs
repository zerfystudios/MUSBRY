use anyhow::{Context, Result};
use eframe::egui::{self, Color32, FontId, RichText, Stroke, Vec2};
use openlab_core::{Track, Uuid};
use openlab_dsp::{Effect, FACTORY_CHAINS, GRAPHIC_BANDS, Insert, PRESETS, VOCAL_STOCK, VocalFx};
use openlab_project::Project;
use std::ops::RangeInclusive;

enum Edit {
    Factory(&'static str, &'static [Effect]),
    Add(Effect),
    Bypass(usize),
    Reorder(usize, usize),
    Remove(usize),
    Set(usize, Effect),
    Rename(String),
}
const LIMIT: usize = 64;

pub fn show(ui: &mut egui::Ui, project: &mut Project, id: Uuid, busy: bool) -> Result<()> {
    let track = project
        .session()
        .tracks
        .iter()
        .find(|t| t.id == id)
        .context("Track is missing")?;
    let mut action = None;
    let mut export = false;
    let mut import = false;
    let id_salt = ui.id().with(id);
    ui.push_id(id_salt, |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_top(|ui| {
                preset_rail(ui, track, &mut action, &mut import, &mut export);
                let show_cards = |ui: &mut egui::Ui| {
                    ui.horizontal_top(|ui| {
                        for (index, insert) in track.inserts.iter().enumerate() {
                            ui.push_id(index, |ui| {
                                effect_card(ui, index, track.inserts.len(), insert, &mut action)
                            });
                        }
                        crate::studio::panel(ui).show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(132., 222.),
                                egui::Layout::top_down(egui::Align::Center),
                                |ui| {
                                    ui.set_width(132.);
                                    ui.add_space(58.);
                                    ui.label(RichText::new("+").size(25.).color(crate::PURPLE));
                                    ui.add_enabled_ui(track.inserts.len() < LIMIT, |ui| {
                                        ui.menu_button("Add stock effect", |ui| {
                                            ui.set_min_width(175.);
                                            for effect in VOCAL_STOCK.iter().copied() {
                                                if ui.button(effect.name()).clicked() {
                                                    action = Some(Edit::Add(effect));
                                                    ui.close();
                                                }
                                            }
                                            ui.separator();
                                            for (label, effect) in PRESETS {
                                                if ui
                                                    .button(label)
                                                    .on_hover_text(effect.name())
                                                    .clicked()
                                                {
                                                    action = Some(Edit::Add(effect));
                                                    ui.close();
                                                }
                                            }
                                        });
                                    });
                                },
                            );
                        });
                    });
                };
                egui::ScrollArea::horizontal()
                    .id_salt("effect_chain")
                    .auto_shrink([false, true])
                    .show(ui, show_cards);
            });
        });
    });
    if export
        && let Some(path) = rfd::FileDialog::new()
            .set_title("Save rack preset")
            .add_filter("MUSBRY rack preset", &["olpreset"])
            .set_file_name(format!(
                "{}.olpreset",
                safe_filename(track.rack_name.as_deref().unwrap_or("My rack"))
            ))
            .save_file()
    {
        openlab_project::write_preset(&path, &track.inserts)?;
    }
    if import
        && let Some(path) = rfd::FileDialog::new()
            .set_title("Load rack preset")
            .add_filter("MUSBRY rack preset", &["olpreset"])
            .pick_file()
    {
        let (name, inserts) = openlab_project::read_named_preset(&path)?;
        return change(project, id, |track| {
            track.rack_name = Some(name);
            track.inserts = inserts;
        });
    }
    if let Some(action) = action {
        change(project, id, |track| match action {
            Edit::Factory(name, effects) => {
                track.rack_name = Some(name.to_owned());
                track.inserts = effects
                    .iter()
                    .map(|&settings| Insert {
                        enabled: true,
                        settings,
                    })
                    .collect();
            }
            Edit::Add(settings) => track.inserts.push(Insert {
                enabled: true,
                settings,
            }),
            Edit::Bypass(i) => track.inserts[i].enabled = !track.inserts[i].enabled,
            Edit::Reorder(a, b) => track.inserts.swap(a, b),
            Edit::Remove(i) => {
                track.inserts.remove(i);
                if track.inserts.is_empty() {
                    track.rack_name = None;
                }
            }
            Edit::Set(i, settings) => track.inserts[i].settings = settings,
            Edit::Rename(name) => track.rack_name = Some(name),
        })?;
    }
    Ok(())
}
fn safe_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    if cleaned.trim_matches([' ', '.']).is_empty() {
        "My rack".to_owned()
    } else {
        cleaned
    }
}
fn change(project: &mut Project, id: Uuid, f: impl FnOnce(&mut Track)) -> Result<()> {
    project.edit(|song| {
        let track = song
            .tracks
            .iter_mut()
            .find(|t| t.id == id)
            .context("Track is missing")?;
        f(track);
        Ok(())
    })
}

fn preset_rail(
    ui: &mut egui::Ui,
    track: &Track,
    action: &mut Option<Edit>,
    import: &mut bool,
    export: &mut bool,
) {
    crate::studio::panel(ui).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(153.);
            ui.set_min_height(222.);
            ui.label(
                RichText::new("FX CHAIN")
                    .monospace()
                    .size(11.)
                    .color(crate::MUTED),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(track.rack_name.as_deref().unwrap_or("Custom rack"))
                        .strong()
                        .size(18.),
                )
                .truncate(),
            );
            ui.label(
                RichText::new(format!(
                    "{} active / {}",
                    track.inserts.iter().filter(|fx| fx.enabled).count(),
                    track.inserts.len()
                ))
                .small()
                .color(crate::MUTED),
            );
            ui.separator();
            ui.menu_button("Factory chains", |ui| {
                for &(name, effects) in FACTORY_CHAINS {
                    if ui.button(name).clicked() {
                        *action = Some(Edit::Factory(name, effects));
                        ui.close();
                    }
                }
            });
            *import = ui.button("Load rack preset").clicked();
            *export = ui
                .add_enabled(
                    !track.inserts.is_empty(),
                    egui::Button::new("Save rack preset"),
                )
                .clicked();
            ui.add_enabled_ui(!track.inserts.is_empty(), |ui| {
                ui.menu_button("Rename rack", |ui| {
                    let id = ui.id().with("rack_name");
                    let mut name = ui
                        .data(|d| d.get_temp::<String>(id))
                        .unwrap_or_else(|| track.rack_name.clone().unwrap_or_default());
                    ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .char_limit(160)
                            .hint_text("Preset name"),
                    );
                    if ui
                        .add_enabled(!name.trim().is_empty(), egui::Button::new("Set name"))
                        .clicked()
                    {
                        *action = Some(Edit::Rename(name.trim().to_owned()));
                        ui.data_mut(|d| d.remove::<String>(id));
                        ui.close();
                    } else {
                        ui.data_mut(|d| d.insert_temp(id, name));
                    }
                });
            });
        });
    });
}

fn effect_card(
    ui: &mut egui::Ui,
    index: usize,
    count: usize,
    insert: &Insert,
    action: &mut Option<Edit>,
) {
    let graphical = matches!(
        insert.settings,
        Effect::Vocal {
            processor: VocalFx::GraphicEq { .. }
        }
    );
    let wide = matches!(
        insert.settings,
        Effect::Vocal {
            processor: VocalFx::FilterDelay { .. } | VocalFx::KneeComp { .. },
        }
    );
    let width = if wide {
        240.
    } else if graphical {
        226.
    } else {
        183.
    };
    let ink = crate::design::lane_ink(index);
    let background = ui.visuals().panel_fill;
    let border = ui.visuals().widgets.inactive.bg_stroke.color;
    egui::Frame::new()
        .fill(background)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(7)
        .inner_margin(9)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.set_min_height(222.);
                let (line, _) = ui.allocate_exact_size(Vec2::new(width, 2.), egui::Sense::hover());
                ui.painter()
                    .rect_filled(line, 1, if insert.enabled { ink } else { border });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:02}", index + 1))
                            .monospace()
                            .size(11.)
                            .color(ink),
                    );
                    ui.label(RichText::new(insert.settings.name()).strong());
                });
                ui.horizontal(|ui| {
                    if ui
                        .small_button(if insert.enabled { "Bypass" } else { "Enable" })
                        .clicked()
                    {
                        *action = Some(Edit::Bypass(index));
                    }
                    ui.menu_button("Options", |ui| {
                        if ui
                            .add_enabled(index > 0, egui::Button::new("Move earlier"))
                            .clicked()
                        {
                            *action = Some(Edit::Reorder(index, index - 1));
                            ui.close();
                        }
                        if ui
                            .add_enabled(index + 1 < count, egui::Button::new("Move later"))
                            .clicked()
                        {
                            *action = Some(Edit::Reorder(index, index + 1));
                            ui.close();
                        }
                        if ui.button("Remove effect").clicked() {
                            *action = Some(Edit::Remove(index));
                            ui.close();
                        }
                    });
                });
                ui.add_space(2.);
                let mut settings = insert.settings;
                ui.add_enabled_ui(insert.enabled, |ui| {
                    if let Effect::Vocal {
                        processor: VocalFx::GraphicEq { bands, level },
                    } = &mut settings
                    {
                        graphic_eq(ui, bands, level, ink);
                    } else {
                        let mut params = parameters(&mut settings);
                        for row in params.chunks_mut(if wide { 4 } else { 3 }) {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.;
                                for param in row {
                                    knob(ui, param, ink);
                                }
                            });
                        }
                        if let Effect::Vocal { processor: VocalFx::DeEsser { split_band, .. } } = &mut settings {
                            ui.checkbox(split_band, "Split band")
                                .on_hover_text("Reduce highs during sibilance while preserving the body of the vocal.");
                        }
                    }
                });
                if settings != insert.settings {
                    *action = Some(Edit::Set(index, settings));
                }
            });
        });
}

struct Param<'a> {
    label: &'static str,
    value: &'a mut f32,
    range: RangeInclusive<f32>,
    units: &'static str,
}
fn parameters(effect: &mut Effect) -> Vec<Param<'_>> {
    let p = |label, value, range, units| Param {
        label,
        value,
        range,
        units,
    };
    match effect {
        Effect::HighPass { hz, q } | Effect::LowPass { hz, q } => vec![
            p("Frequency", hz, 30.0..=16000.0, " Hz"),
            p("Q", q, 0.35..=10.0, ""),
        ],
        Effect::PeakEq { hz, q, db } => vec![
            p("Frequency", hz, 30.0..=16000.0, " Hz"),
            p("Q", q, 0.35..=10.0, ""),
            p("Gain", db, -18.0..=18.0, " dB"),
        ],
        Effect::Compressor {
            threshold,
            ratio,
            attack_ms,
            release_ms,
            makeup,
        } => vec![
            p("Attack", attack_ms, 0.1..=100.0, " ms"),
            p("Release", release_ms, 5.0..=1000.0, " ms"),
            p("Threshold", threshold, -60.0..=0.0, " dB"),
            p("Ratio", ratio, 1.0..=20.0, ":1"),
            p("Makeup", makeup, 0.0..=18.0, " dB"),
        ],
        Effect::SoftClip { drive_db, mix } => vec![
            p("Drive", drive_db, 0.0..=24.0, " dB"),
            p("Mix", mix, 0.0..=1.0, "%"),
        ],
        Effect::Delay { ms, feedback, mix } => vec![
            p("Time", ms, 1.0..=1200.0, " ms"),
            p("Feedback", feedback, 0.0..=0.8, "%"),
            p("Mix", mix, 0.0..=1.0, "%"),
        ],
        Effect::Vocal { processor } => match processor {
            VocalFx::KneeComp {
                threshold,
                ratio,
                attack_ms,
                release_ms,
                knee,
                makeup_db,
                mix,
            } => vec![
                p("Attack", attack_ms, 0.1..=150.0, " ms"),
                p("Release", release_ms, 5.0..=1000.0, " ms"),
                p("Threshold", threshold, -80.0..=0.0, " dB"),
                p("Ratio", ratio, 1.0..=20.0, ":1"),
                p("Knee", knee, 0.0..=24.0, " dB"),
                p("Makeup", makeup_db, -12.0..=24.0, " dB"),
                p("Mix", mix, 0.0..=1.0, "%"),
            ],
            VocalFx::Gate {
                threshold,
                attack_ms,
                release_ms,
                hold_ms,
                range_db,
            } => vec![
                p("Threshold", threshold, -80.0..=0.0, " dB"),
                p("Attack", attack_ms, 0.1..=100.0, " ms"),
                p("Release", release_ms, 10.0..=1000.0, " ms"),
                p("Hold", hold_ms, 0.0..=500.0, " ms"),
                p("Range", range_db, 0.0..=80.0, " dB"),
            ],
            VocalFx::DeEsser {
                threshold,
                hz,
                range_db,
                ..
            } => vec![
                p("Threshold", threshold, -80.0..=0.0, " dB"),
                p("Frequency", hz, 2000.0..=16000.0, " Hz"),
                p("Range", range_db, 0.0..=24.0, " dB"),
            ],
            VocalFx::ToneEq {
                low,
                mid,
                high,
                mid_hz,
            } => vec![
                p("Low", low, -15.0..=15.0, " dB"),
                p("Mid", mid, -15.0..=15.0, " dB"),
                p("High", high, -15.0..=15.0, " dB"),
                p("Mid sweep", mid_hz, 200.0..=7000.0, " Hz"),
            ],
            VocalFx::FilterDelay {
                ms,
                feedback,
                high_pass,
                low_pass,
                dry,
                wet,
                level,
            } => vec![
                p("Time", ms, 1.0..=1200.0, " ms"),
                p("Feedback", feedback, 0.0..=0.8, "%"),
                p("Low cut", high_pass, 30.0..=2000.0, " Hz"),
                p("High cut", low_pass, 2000.0..=16000.0, " Hz"),
                p("Dry", dry, 0.0..=1.0, "%"),
                p("Wet", wet, 0.0..=1.0, "%"),
                p("Level", level, -15.0..=15.0, " dB"),
            ],
            VocalFx::Room {
                mix,
                size,
                tone,
                pre_delay_ms,
            } => vec![
                p("Mix", mix, 0.0..=1.0, "%"),
                p("Size", size, 0.0..=1.0, "%"),
                p("Tone", tone, 0.0..=1.0, "%"),
                p("Pre-delay", pre_delay_ms, 0.0..=200.0, " ms"),
            ],
            VocalFx::GraphicEq { .. } => vec![],
        },
    }
}
fn knob(ui: &mut egui::Ui, p: &mut Param<'_>, ink: Color32) {
    ui.push_id(p.label, |ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(56., 71.),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.set_width(56.);
                ui.spacing_mut().item_spacing.y = 2.;
                let (rect, response) =
                    ui.allocate_exact_size(Vec2::new(34., 31.), egui::Sense::drag());
                let key = response.id;
                let (min, max) = (*p.range.start(), *p.range.end());
                let logarithmic = min > 0. && matches!(p.units, " Hz" | " ms");
                let normalized = |v: f32| {
                    if logarithmic {
                        (v / min).ln() / (max / min).ln()
                    } else {
                        (v - min) / (max - min)
                    }
                };
                let denormalized = |v: f32| {
                    if logarithmic {
                        min * (max / min).powf(v)
                    } else {
                        min + v * (max - min)
                    }
                };
                let correction = response
                    .total_drag_delta()
                    .map(|d| d.x * 0.003 - d.y * 0.008);
                let mut value = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(*p.value);
                if let Some(correction) = correction {
                    value = denormalized((normalized(*p.value) + correction).clamp(0.0, 1.0));
                    ui.data_mut(|d| d.insert_temp(key, value));
                }
                if response.drag_stopped() {
                    *p.value = value;
                    ui.data_mut(|d| d.remove::<f32>(key));
                } else if !response.dragged() && !response.is_pointer_button_down_on() {
                    value = *p.value;
                    ui.data_mut(|d| d.remove::<f32>(key));
                }
                let normalized = normalized(value).clamp(0., 1.);
                let painter = ui.painter();
                let center = rect.center();
                let point =
                    |angle: f32, radius| center + egui::vec2(angle.cos(), angle.sin()) * radius;
                let ring = |count: usize| {
                    (0..=count)
                        .map(|step| point(std::f32::consts::PI * (0.75 + step as f32 / 16.), 13.0))
                        .collect::<Vec<_>>()
                };
                painter.add(egui::Shape::line(
                    ring(24),
                    Stroke::new(1.6_f32, ui.visuals().widgets.inactive.bg_stroke.color),
                ));
                painter.add(egui::Shape::line(
                    ring((normalized * 24.).round() as usize),
                    Stroke::new(1.7_f32, ink),
                ));
                painter.circle_filled(center, 9.5, ui.visuals().widgets.inactive.bg_fill);
                let tip = std::f32::consts::PI * (0.75 + 1.5 * normalized);
                painter.line_segment(
                    [point(tip, 4.0), point(tip, 7.5)],
                    Stroke::new(1.4_f32, Color32::WHITE),
                );
                let factor = if p.units == "%" { 100. } else { 1. };
                let mut displayed = value * factor;
                let label = ui.label(RichText::new(p.label).color(crate::MUTED).size(11.));
                let number = ui
                    .add(
                        egui::DragValue::new(&mut displayed)
                            .range(min * factor..=max * factor)
                            .speed((max - min) * factor / 160.)
                            .suffix(p.units)
                            .max_decimals(if p.units == " Hz" || p.units == "%" {
                                0
                            } else {
                                2
                            }),
                    )
                    .labelled_by(label.id)
                    .on_hover_text(format!("{} · {:.2}{}", p.label, displayed, p.units));
                if number.changed() {
                    *p.value = displayed / factor;
                }
            },
        )
    });
}
fn graphic_eq(ui: &mut egui::Ui, bands: &mut [f32; 7], level: &mut f32, ink: Color32) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        for (index, value) in bands.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(29., 95.),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.set_width(29.);
                        ui.spacing_mut().slider_width = 72.;
                        let key = ui.id().with("fader");
                        let mut draft = ui.data(|d| d.get_temp(key)).unwrap_or(*value);
                        let response = ui.add(
                            egui::Slider::new(&mut draft, -15.0..=15.0)
                                .vertical()
                                .show_value(false)
                                .step_by(0.1),
                        );
                        let hz = GRAPHIC_BANDS[index];
                        let label = if hz >= 1000. {
                            format!("{:.1}k", hz / 1000.)
                        } else {
                            format!("{hz:.0}")
                        };
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Slider,
                                true,
                                format!("{hz:.0} Hz"),
                            )
                        });
                        let response =
                            response.on_hover_text(format!("{hz:.0} Hz · {draft:+.1} dB"));
                        if response.dragged() {
                            ui.data_mut(|d| d.insert_temp(key, draft));
                        } else if response.drag_stopped() || response.changed() {
                            *value = draft;
                            ui.data_mut(|d| d.remove::<f32>(key));
                        }
                        ui.label(RichText::new(label).font(FontId::monospace(9.)).color(ink));
                    },
                );
            });
        }
    });
    ui.horizontal(|ui| {
        ui.label("Level");
        ui.add(
            egui::DragValue::new(level)
                .range(-15.0..=15.0)
                .speed(0.1)
                .suffix(" dB"),
        );
    });
}
