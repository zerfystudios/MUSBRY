use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use openlab_core::{Frame, Uuid};
use openlab_engine::{PitchEdit, PitchRegion, PitchSettings, Scale};

const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ClipKey(pub Uuid, pub Frame, pub Frame);

pub enum Command {
    Analyze,
    Render(Vec<PitchEdit>, PitchSettings, &'static str),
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
    amount: f32,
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
            amount: 100.,
            transition: 14.,
            formants: true,
        }
    }
}
impl Vocal {
    pub fn loaded(&mut self, id: ClipKey, regions: Vec<PitchRegion>) {
        self.clip = Some(id);
        self.offsets = vec![0.; regions.len()];
        self.regions = regions;
        self.selected = 0;
        self.drag = None;
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        clip: Option<(ClipKey, Option<bool>)>,
        busy: bool,
    ) -> Option<Command> {
        let Some((id, bypass)) = clip else {
            ui.label("Select an audio clip to tune it.");
            return None;
        };
        let current = self.clip == Some(id);
        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.manual, false, "OpenTune");
            ui.selectable_value(&mut self.manual, true, "OpenPitch");
            if ui
                .add_enabled(!busy, egui::Button::new("Analyze pitch"))
                .clicked()
            {
                command = Some(Command::Analyze);
            }
            if let Some(bypass) = bypass
                && ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if bypass {
                            "Hear processed"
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
            ui.label(
                "Select a detected note to shift its pitch. Each edit keeps its original timing.",
            );
        } else {
            ui.label("Snap a single vocal or instrument to a scale. Applies to the selected clip.");
        }
        if current && self.regions.is_empty() {
            ui.label("No sustained pitched notes found.");
        }
        if !current || self.regions.is_empty() {
            return command;
        }
        if self.manual {
            self.grid(ui, id.2, busy);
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
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("pitch_root")
                    .selected_text(NOTES[usize::from(self.root)])
                    .show_ui(ui, |ui| {
                        for (i, n) in NOTES.iter().enumerate() {
                            ui.selectable_value(&mut self.root, i as u8, *n);
                        }
                    });
                egui::ComboBox::from_id_salt("pitch_scale")
                    .selected_text(format!("{:?}", self.scale))
                    .show_ui(ui, |ui| {
                        for scale in [Scale::Chromatic, Scale::Major, Scale::Minor] {
                            ui.selectable_value(&mut self.scale, scale, format!("{scale:?}"));
                        }
                    });
                ui.add(
                    egui::Slider::new(&mut self.amount, 0.0..=100.0)
                        .suffix("%")
                        .text("Correction"),
                );
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.transition)
                    .range(2.0..=80.0)
                    .suffix(" ms transition"),
            );
            ui.checkbox(&mut self.formants, "Preserve formants");
            let label = if self.manual {
                "Render pitch edits"
            } else {
                "Apply vocal tuning"
            };
            if ui
                .add_enabled(!busy, egui::Button::new(RichText::new(label).strong()))
                .clicked()
            {
                let edits = self
                    .regions
                    .iter()
                    .enumerate()
                    .map(|(i, &region)| PitchEdit {
                        region,
                        shift: if self.manual {
                            self.offsets[i]
                        } else {
                            (self.scale.target(self.root, region.midi) - region.midi) * self.amount
                                / 100.
                        },
                    })
                    .collect();
                command = Some(Command::Render(
                    edits,
                    PitchSettings {
                        transition_ms: self.transition,
                        preserve_formants: self.formants,
                    },
                    if self.manual { "OpenPitch" } else { "OpenTune" },
                ));
            }
        });
        command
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
