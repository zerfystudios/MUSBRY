use crate::{MUTED, design, studio::panel, timeline::time_label};
use eframe::egui::{self, RichText};
use openlab_core::{Frame, SongSection};
use openlab_engine::MixMetrics;
use openlab_project::Project;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Arrange,
    Console,
    Songbook,
    Master,
}

pub enum MasterAction {
    Analyze,
    Reference,
    ListenMix,
    ListenReference,
    Export,
    Cancel,
}
#[derive(Clone)]
pub struct ReferenceFile {
    pub path: std::path::PathBuf,
    modified: std::time::SystemTime,
    size: u64,
}
impl ReferenceFile {
    pub fn inspect(path: std::path::PathBuf) -> anyhow::Result<Self> {
        let meta = std::fs::metadata(&path)?;
        Ok(Self {
            path,
            modified: meta.modified()?,
            size: meta.len(),
        })
    }
    pub fn check(&self) -> anyhow::Result<()> {
        let meta = std::fs::metadata(&self.path)?;
        anyhow::ensure!(
            meta.len() == self.size && meta.modified()? == self.modified,
            "Reference file changed. Measure it again."
        );
        Ok(())
    }
}
pub struct Master {
    pub mix: Option<(u64, MixMetrics)>,
    pub reference: Option<(ReferenceFile, MixMetrics)>,
    target: f64,
    ceiling: f64,
}
impl Default for Master {
    fn default() -> Self {
        Self {
            mix: None,
            reference: None,
            target: -14.0,
            ceiling: -1.0,
        }
    }
}
fn metrics(ui: &mut egui::Ui, values: Option<MixMetrics>) {
    let value = |field: fn(MixMetrics) -> Option<f64>| {
        values
            .and_then(field)
            .map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"))
    };
    ui.horizontal_wrapped(|ui| {
        for (label, n) in [
            ("INTEGRATED  /  LUFS", value(|m| m.lufs)),
            ("TRUE PEAK  /  dBTP", value(|m| m.true_peak_db)),
            ("SAMPLE PEAK  /  dBFS", value(|m| m.sample_peak_db)),
        ] {
            ui.vertical(|ui| {
                ui.set_min_width(145.0);
                design::caption(ui, label);
                ui.label(RichText::new(n).monospace().size(27.0));
            });
        }
    });
    if let Some(v) = values {
        ui.label(RichText::new(format!("{:.2} s measured", v.seconds)).color(MUTED));
    }
}
impl Master {
    pub fn matched_gains(&self, revision: u64) -> Option<[f32; 2]> {
        let (_, m) = self.mix.filter(|(r, _)| *r == revision)?;
        m.matched_monitor_gains(self.reference.as_ref()?.1)
    }
    pub fn gain(&self, revision: u64) -> Option<f64> {
        let (r, m) = self.mix?;
        (r == revision)
            .then(|| m.target_gain(self.target, self.ceiling))
            .flatten()
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        project: &Project,
        busy: bool,
        analyzing: bool,
    ) -> Option<MasterAction> {
        let mut action = None;
        let rev = project.session().revision;
        egui::ScrollArea::vertical().show(ui, |ui| {
            design::title(ui, "Mastering");
            ui.add_space(8.0);
            panel(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.heading("Project mix");
                    if ui
                        .add_enabled(
                            !busy && project.session().end() > 0,
                            egui::Button::new("Analyze mix"),
                        )
                        .clicked()
                    {
                        action = Some(MasterAction::Analyze);
                    }
                    if analyzing && ui.button("Cancel analysis").clicked() {
                        action = Some(MasterAction::Cancel);
                    }
                });
                metrics(ui, self.mix.filter(|(r, _)| *r == rev).map(|(_, m)| m));
                if self.mix.is_some_and(|(r, _)| r != rev) {
                    ui.label("Project changed. Analyze again for current measurements.");
                }
            });
            ui.add_space(8.0);
            panel(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.heading("Reference");
                    if ui
                        .add_enabled(!busy, egui::Button::new("Measure reference WAV"))
                        .clicked()
                    {
                        action = Some(MasterAction::Reference);
                    }
                });
                if let Some((name, m)) = &self.reference {
                    ui.label(name.path.file_name().unwrap_or_default().to_string_lossy());
                    metrics(ui, Some(*m));
                    ui.add_enabled_ui(!busy && self.matched_gains(rev).is_some(), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Audition matched mix").clicked() {
                                action = Some(MasterAction::ListenMix);
                            }
                            if ui.button("Audition matched reference").clicked() {
                                action = Some(MasterAction::ListenReference);
                            }
                        });
                    });
                } else {
                    ui.label(RichText::new("Compare a local WAV with your mix.").color(MUTED));
                }
            });
            ui.add_space(8.0);
            panel(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Level export");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Loudness target");
                    ui.add(
                        egui::DragValue::new(&mut self.target)
                            .range(-36.0..=-6.0)
                            .speed(0.1)
                            .suffix(" LUFS"),
                    );
                    ui.label("True peak ceiling");
                    ui.add(
                        egui::DragValue::new(&mut self.ceiling)
                            .range(-6.0..=0.0)
                            .speed(0.1)
                            .suffix(" dBTP"),
                    );
                });
                let gain = self.gain(rev);
                if let Some(g) = gain {
                    ui.label(format!("Export gain {g:+.2} dB · 0.2 dB true peak reserve"));
                }
                if ui
                    .add_enabled(
                        !busy && gain.is_some(),
                        egui::Button::new("Export leveled WAV"),
                    )
                    .clicked()
                {
                    action = Some(MasterAction::Export);
                }
            });
        });
        action
    }
}

pub fn songbook(
    ui: &mut egui::Ui,
    project: &mut Project,
    cursor: &mut Frame,
    live: Frame,
    busy: bool,
    selected: &mut Option<Frame>,
) -> anyhow::Result<bool> {
    let mut changed = None;
    let mut remove = None;
    let mut add = false;
    let mut export = false;
    let session = project.session();
    let rate = session.sample_rate;
    let current = session
        .sections
        .partition_point(|s| s.frame <= live)
        .checked_sub(1);
    egui::ScrollArea::vertical().show(ui, |ui| {
        design::title(ui, "Songbook");
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !busy && !session.sections.iter().any(|s| s.frame == *cursor),
                    egui::Button::new("Add section at playhead"),
                )
                .clicked()
            {
                add = true;
            }
            if ui
                .add_enabled(
                    !session.sections.is_empty(),
                    egui::Button::new("Export song sheet"),
                )
                .clicked()
            {
                export = true;
            }
            if let Some(i) = current {
                ui.label(
                    RichText::new(format!("At playhead · {}", session.sections[i].title))
                        .color(MUTED),
                );
            }
        });
        ui.add_space(8.0);
        if session.sections.is_empty() {
            ui.label("Place the playhead where a verse or chorus starts, then add a section.");
            return;
        }
        if !session.sections.iter().any(|s| Some(s.frame) == *selected) {
            *selected = Some(session.sections[current.unwrap_or(0)].frame);
        }
        ui.horizontal_wrapped(|ui| {
            for section in &session.sections {
                if ui
                    .selectable_label(
                        *selected == Some(section.frame),
                        format!("{}   {}", time_label(section.frame, rate), section.title),
                    )
                    .clicked()
                {
                    *selected = Some(section.frame);
                    if !busy {
                        *cursor = section.frame;
                    }
                }
            }
        });
        ui.add_space(8.0);
        if let Some(section) = session.sections.iter().find(|s| Some(s.frame) == *selected) {
            let mut draft = section.clone();
            panel(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add_enabled_ui(!busy, |ui| {
                    let title = ui.label("Section name");
                    ui.text_edit_singleline(&mut draft.title)
                        .labelled_by(title.id);
                    let chord = ui.label("Chords");
                    ui.add(
                        egui::TextEdit::multiline(&mut draft.chords)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(chord.id);
                    let lyrics = ui.label("Lyrics and notes");
                    ui.add(
                        egui::TextEdit::multiline(&mut draft.lyrics)
                            .desired_rows(5)
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(lyrics.id);
                    if ui.button("Remove section").clicked() {
                        remove = Some(section.frame);
                    }
                });
            });
            if &draft != section {
                changed = Some(draft);
            }
        }
    });
    if add {
        let at = *cursor;
        project.edit(|s| {
            let i = s.sections.partition_point(|p| p.frame < at);
            s.sections.insert(
                i,
                SongSection {
                    frame: at,
                    title: format!("Section {}", s.sections.len() + 1),
                    ..Default::default()
                },
            );
            Ok(())
        })?;
        *selected = Some(at);
    } else if let Some(at) = remove {
        project.edit(|s| {
            s.sections.retain(|p| p.frame != at);
            Ok(())
        })?;
    } else if let Some(item) = changed {
        project.edit(|s| {
            if let Some(old) = s.sections.iter_mut().find(|p| p.frame == item.frame) {
                *old = item;
            }
            Ok(())
        })?;
    }
    Ok(export)
}
