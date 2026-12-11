use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use openlab_core::{Frame, KeyMode, MusicalKey, Uuid};
use openlab_engine::{
    PitchAnalysis, PitchEdit, PitchRegion, PitchSettings, Scale, TuneSettings, VocalKey,
    VocalKeyEstimate,
};

const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ClipKey {
    id: Uuid,
    asset: Uuid,
    offset: Frame,
    frames: Frame,
}

impl ClipKey {
    pub fn new(clip: &openlab_core::Clip, frames: Frame) -> Self {
        let (asset, offset) = clip.dry_source();
        Self {
            id: clip.id,
            asset,
            offset,
            frames,
        }
    }
}

fn project_scale(key: MusicalKey) -> (u8, Scale) {
    (
        key.root,
        match key.mode {
            KeyMode::Major => Scale::Major,
            KeyMode::Minor => Scale::Minor,
        },
    )
}

fn key_name(root: u8, scale: Scale) -> String {
    match scale {
        Scale::Chromatic => "Chromatic".into(),
        Scale::Major => format!("{} major", NOTES[usize::from(root)]),
        Scale::Minor => format!("{} minor", NOTES[usize::from(root)]),
    }
}

pub enum Command {
    Analyze,
    Render(Vec<PitchEdit>, PitchSettings),
    Tune(TuneSettings),
    Bypass,
}

pub struct Vocal {
    pub clip: Option<ClipKey>,
    pub regions: Vec<PitchRegion>,
    offsets: Vec<f32>,
    selected: usize,
    drag: Option<(usize, f32)>,
    manual: bool,
    root: u8,
    scale: Scale,
    key_estimate: Option<VocalKeyEstimate>,
    key_selected: bool,
    amount: f32,
    retune: f32,
    transition: f32,
    formants: bool,
}
impl Default for Vocal {
    fn default() -> Self {
        Self {
            clip: None,
            regions: vec![],
            offsets: vec![],
            selected: 0,
            drag: None,
            manual: false,
            root: 0,
            scale: Scale::Chromatic,
            key_estimate: None,
            key_selected: false,
            amount: 100.,
            retune: 0.,
            transition: 14.,
            formants: true,
        }
    }
}
impl Vocal {
    pub fn show_tune(&mut self) {
        self.manual = false;
    }

    pub fn tune_settings(&self, project_key: Option<MusicalKey>) -> TuneSettings {
        let (root, scale) = if self.key_selected {
            (self.root, self.scale)
        } else {
            project_key.map_or((self.root, self.scale), project_scale)
        };
        TuneSettings {
            root,
            scale,
            amount: self.amount / 100.,
            retune_ms: self.retune,
            preserve_formants: self.formants,
        }
    }

    pub fn loaded(
        &mut self,
        id: ClipKey,
        analysis: PitchAnalysis,
        project_key: Option<MusicalKey>,
    ) -> String {
        let PitchAnalysis { regions, key } = analysis;
        self.clip = Some(id);
        self.offsets = vec![0.; regions.len()];
        self.regions = regions;
        self.selected = 0;
        self.drag = None;
        self.key_estimate = key;
        if let Some(estimate) = key {
            let VocalKey { root, scale } = estimate.primary;
            self.root = root;
            self.scale = scale;
            self.key_selected = true;
            let heading = if estimate.tentative {
                "Best guess"
            } else {
                "Estimated vocal key"
            };
            format!("{heading} {}", key_name(root, scale))
        } else if self.regions.is_empty() {
            "No sustained pitched notes found".into()
        } else if let Some(key) = project_key {
            (self.root, self.scale) = project_scale(key);
            self.key_selected = true;
            format!("Using project key {}", key.label())
        } else {
            "Too little stable pitch for a key. Try Chromatic or a longer phrase".into()
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        clip: Option<(ClipKey, Option<bool>, bool)>,
        busy: bool,
        monitoring: bool,
        project_key: Option<MusicalKey>,
    ) -> Option<Command> {
        let tuning_busy = busy && !monitoring;
        if !self.key_selected
            && let Some(key) = project_key
        {
            (self.root, self.scale) = project_scale(key);
            self.key_selected = true;
        }
        let current = clip.is_some_and(|(id, _, _)| self.clip == Some(id));
        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.manual, false, "OpenTune");
            ui.selectable_value(&mut self.manual, true, "OpenPitch");
            if ui
                .add_enabled(!busy && clip.is_some(), egui::Button::new("Analyze pitch"))
                .clicked()
            {
                command = Some(Command::Analyze);
            }
            if let Some((_, Some(bypass), denoised)) = clip
                && ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if bypass {
                            "Hear processed"
                        } else if denoised {
                            "Hear denoised take"
                        } else {
                            "Hear original"
                        }),
                    )
                    .clicked()
            {
                command = Some(Command::Bypass);
            }
        });
        if self.manual {
            ui.label("Select or drag a note to change its pitch.");
        } else {
            ui.horizontal_wrapped(|ui|{
                if let Some(key) = project_key
                    && ui.add_enabled(!tuning_busy && (self.root, self.scale) != project_scale(key), egui::Button::new("Use project key"))
                        .on_hover_text(key.label()).clicked()
                {
                    (self.root, self.scale) = project_scale(key);
                    self.key_selected = true;
                }
                if let Some(estimate) = self.key_estimate.filter(|estimate| current && estimate.tentative) {
                    ui.label(format!("Best guess {}",key_name(estimate.primary.root,estimate.primary.scale)))
                        .on_hover_text("Short or ambiguous phrases can fit several keys. Compare by ear or choose the song's key.");
                    if let Some(alternate)=estimate.alternate {
                        let choice=if (self.root,self.scale)==(alternate.root,alternate.scale){estimate.primary}else{alternate};
                        let label=format!("Try {}",key_name(choice.root,choice.scale));
                        if ui.add_enabled(!tuning_busy,egui::Button::new(label)).clicked(){self.root=choice.root;self.scale=choice.scale;}
                    }
                } else if current && self.key_estimate.is_none() && !self.regions.is_empty(){
                    if ui.add_enabled(!tuning_busy && self.scale!=Scale::Chromatic,egui::Button::new("Use Chromatic")).clicked(){self.scale=Scale::Chromatic;}
                    ui.label("A longer phrase gives a better key estimate.");
                }
            });
        }
        if self.manual && current && self.regions.is_empty() {
            ui.label("No sustained pitched notes found.");
        }
        let ready = current && !self.regions.is_empty();
        if self.manual && !ready {
            if clip.is_none() {
                ui.label("Select and analyze an audio clip to edit its notes.");
            }
            return command;
        }
        if self.manual
            && let Some((id, _, _)) = clip
        {
            self.grid(ui, id.frames, busy);
            let r = self.regions[self.selected];
            ui.horizontal(|ui| {
                let key = r.midi.round() as usize;
                ui.label(format!(
                    "{}{} {:+.0} cents",
                    NOTES[key % 12],
                    key / 12 - 1,
                    (r.midi - r.midi.round()) * 100.
                ));
                ui.add(
                    egui::DragValue::new(&mut self.offsets[self.selected])
                        .speed(0.02)
                        .range(-12.0..=12.0)
                        .suffix(" semitones"),
                );
                if ui.button("Up semitone").clicked() {
                    self.offsets[self.selected] = (self.offsets[self.selected] + 1.).min(12.);
                }
                if ui.button("Down semitone").clicked() {
                    self.offsets[self.selected] = (self.offsets[self.selected] - 1.).max(-12.);
                }
                if ui.button("Reset note").clicked() {
                    self.offsets[self.selected] = 0.;
                }
            });
        } else {
            self.tune_surface(ui, tuning_busy);
        }
        ui.horizontal_wrapped(|ui| {
            if self.manual {
                ui.add_enabled(
                    !busy,
                    egui::DragValue::new(&mut self.transition)
                        .range(2.0..=80.0)
                        .suffix(" ms transition"),
                );
            } else {
                let speed = ui
                    .add_enabled(
                        !tuning_busy,
                        egui::DragValue::new(&mut self.retune)
                            .range(0.0..=160.0)
                            .suffix(" ms retune"),
                    )
                    .on_hover_text(
                        "0 ms snaps immediately. Increase retune time for smoother bends.",
                    );
                ui.ctx()
                    .accesskit_node_builder(speed.id, |node| node.set_label("Retune time"));
                if ui
                    .add_enabled(!tuning_busy, egui::Button::new("Hard snap"))
                    .clicked()
                {
                    self.amount = 100.;
                    self.retune = 0.;
                }
            }
            ui.add_enabled(
                !busy,
                egui::Checkbox::new(&mut self.formants, "Preserve formants"),
            )
            .on_hover_text("Used when rendering a clip");
            let label = if self.manual {
                "Render pitch edits"
            } else {
                "Apply vocal tuning"
            };
            if ui
                .add_enabled(
                    !busy
                        && (if self.manual {
                            ready
                        } else {
                            clip.is_some() && self.amount > 0.
                        }),
                    egui::Button::new(RichText::new(label).strong()),
                )
                .clicked()
            {
                command = Some(if self.manual {
                    let edits = self
                        .regions
                        .iter()
                        .zip(&self.offsets)
                        .map(|(&region, &shift)| PitchEdit { region, shift })
                        .collect();
                    Command::Render(
                        edits,
                        PitchSettings {
                            transition_ms: self.transition,
                            preserve_formants: self.formants,
                        },
                    )
                } else {
                    Command::Tune(self.tune_settings(project_key))
                });
            }
        });
        command
    }

    fn tune_surface(&mut self, ui: &mut egui::Ui, busy: bool) {
        let size = ui.available_width().min(720.);
        let offset = ((ui.available_width() - size) / 2.).max(0.);
        ui.horizontal(|ui| {
            ui.add_space(offset);
            crate::studio::panel(ui).show(ui, |ui| {
                ui.set_width((size - 22.).max(300.));
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(158.);
                            ui.label(RichText::new("OpenTune").size(22.).strong());
                            ui.label(RichText::new("Vocal correction").color(crate::MUTED));
                            ui.add_space(14.);
                            ui.label(
                                RichText::new("CORRECTION")
                                    .monospace()
                                    .small()
                                    .color(crate::MUTED),
                            );
                            let amount = ui.add(
                                egui::DragValue::new(&mut self.amount)
                                    .range(0.0..=100.0)
                                    .speed(0.5)
                                    .fixed_decimals(0)
                                    .suffix("%"),
                            );
                            ui.ctx().accesskit_node_builder(amount.id, |node| {
                                node.set_label("Correction amount")
                            });
                        });
                        let ink = ui.visuals().widgets.active.bg_stroke.color;
                        let (dial, response) =
                            ui.allocate_exact_size(Vec2::splat(111.), egui::Sense::drag());
                        if response.dragged() {
                            self.amount =
                                (self.amount - response.drag_motion().y * 1.05).clamp(0., 100.);
                        }
                        response.on_hover_text(
                            "Drag up or down to set how strongly notes move toward the scale",
                        );
                        let p = ui.painter_at(dial);
                        let center = dial.center();
                        let polar = |angle: f32, radius: f32| {
                            center + egui::vec2(angle.cos(), angle.sin()) * radius
                        };
                        for i in 0..=36 {
                            let angle = std::f32::consts::PI * (0.75 + i as f32 / 24.);
                            p.line_segment(
                                [polar(angle, 48.), polar(angle, 52.)],
                                Stroke::new(
                                    2.0_f32,
                                    if i as f32 <= self.amount * 0.36 {
                                        ink
                                    } else {
                                        ui.visuals().widgets.inactive.bg_stroke.color
                                    },
                                ),
                            );
                        }
                        p.circle_filled(center, 40., ui.visuals().widgets.inactive.bg_fill);
                        p.text(
                            center,
                            egui::Align2::CENTER_CENTER,
                            format!("{:.0}%", self.amount),
                            egui::FontId::monospace(22.),
                            Color32::WHITE,
                        );
                        ui.add_space(18.);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Scale").strong());
                                egui::ComboBox::from_id_salt("pitch_scale")
                                    .selected_text(format!("{:?}", self.scale))
                                    .show_ui(ui, |ui| {
                                        for scale in [Scale::Chromatic, Scale::Major, Scale::Minor]
                                        {
                                            if ui
                                                .selectable_value(
                                                    &mut self.scale,
                                                    scale,
                                                    format!("{scale:?}"),
                                                )
                                                .clicked()
                                            {
                                                self.key_selected = true;
                                            }
                                        }
                                    });
                            });
                            ui.add_space(8.);
                            ui.label(
                                RichText::new(format!("Using {}", key_name(self.root, self.scale)))
                                    .strong(),
                            );
                            ui.add_enabled_ui(self.scale != Scale::Chromatic, |ui| {
                                let mut key =
                                    |ui: &mut egui::Ui, index: usize, accidental: bool| {
                                        let button = egui::Button::new(NOTES[index])
                                            .selected(index == usize::from(self.root))
                                            .min_size(Vec2::new(30.0, 22.0));
                                        let button =
                                            if accidental && index != usize::from(self.root) {
                                                button.fill(ui.visuals().extreme_bg_color)
                                            } else {
                                                button
                                            };
                                        if ui.add(button).clicked() {
                                            self.root = index as u8;
                                        }
                                    };
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.horizontal(|ui| {
                                    ui.add_space(17.0);
                                    for index in
                                        [Some(1), Some(3), None, Some(6), Some(8), Some(10)]
                                    {
                                        if let Some(index) = index {
                                            key(ui, index, true);
                                        } else {
                                            ui.add_space(30.0);
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    for index in [0, 2, 4, 5, 7, 9, 11] {
                                        key(ui, index, false);
                                    }
                                });
                            });
                        });
                    });
                });
            });
        });
    }

    fn grid(&mut self, ui: &mut egui::Ui, frames: Frame, busy: bool) {
        let centered = self.regions.iter().map(|r| r.midi);
        let low = centered.clone().fold(127.0, f32::min).floor() - 13.;
        let high = centered.fold(0.0, f32::max).ceil() + 13.;
        let (area, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), ((high - low) * 14.0).clamp(70., 103.)),
            egui::Sense::hover(),
        );
        let paint = ui.painter_at(area);
        paint.rect_filled(area, 4, ui.visuals().extreme_bg_color);
        let y = |key: f32| area.bottom() - (key - low) / (high - low) * area.height();
        let x = |f: Frame| area.left() + area.width() * (f as f64 / frames as f64) as f32;
        for note in low as i32..high as i32 {
            let grid = ui.visuals().widgets.inactive.bg_stroke.color;
            paint.hline(
                area.x_range(),
                y(note as f32),
                Stroke::new(
                    1.0_f32,
                    if note % 12 == 0 {
                        grid
                    } else {
                        grid.gamma_multiply(0.52)
                    },
                ),
            );
        }
        for (i, r) in self.regions.iter().enumerate() {
            let center = y(r.midi + self.offsets[i]);
            let rect = egui::Rect::from_min_max(
                egui::pos2(x(r.start), center - 5.),
                egui::pos2(x(r.end).max(x(r.start) + 4.), center + 5.),
            );
            let response = ui.interact(
                rect,
                ui.id().with(i),
                if busy {
                    egui::Sense::hover()
                } else {
                    egui::Sense::click_and_drag()
                },
            );
            let label = format!(
                "Pitch region {} · MIDI {:.2}",
                i + 1,
                r.midi + self.offsets[i]
            );
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
            if response.drag_started() {
                self.drag = Some((i, self.offsets[i]));
                self.selected = i;
            }
            if let Some(delta) = response.total_drag_delta()
                && let Some((index, from)) = self.drag
                && index == i
            {
                self.offsets[i] = (from - delta.y * (high - low) / area.height())
                    .round()
                    .clamp(-12., 12.);
            }
            if response.drag_stopped() && self.drag.is_some_and(|(index, _)| index == i) {
                self.drag = None;
            }
            if response.clicked() {
                self.selected = i;
            }
            response.on_hover_text(label);
            paint.rect_filled(
                rect,
                4,
                if self.selected == i {
                    Color32::from_rgb(229, 215, 255)
                } else {
                    crate::PURPLE
                },
            );
            if rect.width() >= 31. {
                let key = (r.midi + self.offsets[i]).round() as usize;
                paint.text(
                    rect.left_center() + egui::vec2(5., 0.),
                    egui::Align2::LEFT_CENTER,
                    format!("{}{}", NOTES[key % 12], key / 12 - 1),
                    egui::FontId::monospace(9.),
                    crate::CANVAS,
                );
            }
        }
    }
}
