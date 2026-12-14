#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(any(feature = "renderer-glow", feature = "renderer-wgpu")))]
compile_error!("Enable renderer-glow or renderer-wgpu for the native app");

mod audio_settings;
mod console;
mod design;
mod drum_roll;
mod drums;
mod editors;
mod plugins;
mod preferences;
mod rack;
mod studio;
mod timeline;
mod vocal;
mod waveforms;
mod workspaces;

use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, Vec2};
use openlab_engine::{CaptureOptions, Input, MAX_SECONDS, Operation, Report};
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const CANVAS: Color32 = Color32::from_rgb(10, 11, 17);
const SURFACE: Color32 = Color32::from_rgb(20, 22, 33);
const RAISED: Color32 = Color32::from_rgb(35, 37, 52);
const BORDER: Color32 = Color32::from_rgb(49, 51, 69);
const MUTED: Color32 = Color32::from_rgb(181, 185, 199);
const PURPLE: Color32 = Color32::from_rgb(139, 92, 246);
const BLUE: Color32 = Color32::from_rgb(59, 130, 246);
const RECORDING: Color32 = Color32::from_rgb(239, 82, 104);
const ERROR: Color32 = Color32::from_rgb(255, 156, 167);
const APP_NAME: &str = "MUSBRY";
const BRAND_MARK: &[u8] = include_bytes!("../../../assets/brand/musbry-256.png");

#[cfg(feature = "renderer-wgpu")]
const RENDERER: eframe::Renderer = eframe::Renderer::Wgpu;
#[cfg(all(feature = "renderer-glow", not(feature = "renderer-wgpu")))]
const RENDERER: eframe::Renderer = eframe::Renderer::Glow;

fn main() -> eframe::Result {
    let argument = std::env::args_os().nth(1);
    let audio_check = argument.as_deref() == Some(std::ffi::OsStr::new("--audio-check"));
    let icon = eframe::icon_data::from_png_bytes(BRAND_MARK).expect("Bundled MUSBRY icon");
    let options = eframe::NativeOptions {
        viewport: if audio_check {
            egui::ViewportBuilder::default()
                .with_inner_size([640.0, 500.0])
                .with_min_inner_size([430.0, 390.0])
        } else {
            egui::ViewportBuilder::default()
                .with_inner_size([1280.0, 760.0])
                .with_min_inner_size([720.0, 520.0])
        }
        .with_icon(icon),
        renderer: RENDERER,
        ..Default::default()
    };
    eframe::run_native(
        if audio_check {
            "MUSBRY — Audio Check"
        } else {
            APP_NAME
        },
        options,
        Box::new(move |cc| {
            theme(&cc.egui_ctx);
            if audio_check {
                Ok(Box::new(AudioCheck::new()))
            } else {
                Ok(Box::new(studio::Studio::new(argument.map(PathBuf::from))))
            }
        }),
    )
}

fn theme(ctx: &egui::Context) {
    apply_theme(ctx, design::Theme::Musbry);
}

fn apply_theme(ctx: &egui::Context, theme: design::Theme) {
    let colors = theme.colors();
    let (radius, hover_outline, active_outline) = theme.control_style();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = colors.workspace();
    visuals.window_fill = colors.surface;
    visuals.override_text_color = Some(Color32::WHITE);
    visuals.selection.bg_fill = colors.accent.gamma_multiply(0.4);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
    ] {
        widget.corner_radius = CornerRadius::same(radius);
        widget.bg_fill = colors.raised;
        widget.weak_bg_fill = colors.raised;
        widget.bg_stroke = Stroke::new(1.0_f32, colors.border);
    }
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, hover_outline);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, active_outline);
    if matches!(
        theme,
        design::Theme::FruityLab | design::Theme::ProLab | design::Theme::Logistical
    ) {
        visuals.extreme_bg_color = colors.workspace();
        visuals.faint_bg_color = colors.surface;
        visuals.window_corner_radius = CornerRadius::same(radius);
        visuals.menu_corner_radius = CornerRadius::same(radius);
    }
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
    });
}

#[derive(Clone, Copy)]
enum Kind {
    Record,
    Play,
}

struct AudioCheck {
    running: Option<(Kind, Operation)>,
    stopped: bool,
    path: String,
    seconds: u32,
    status: String,
    error: bool,
}

impl AudioCheck {
    fn new() -> Self {
        Self {
            running: None,
            stopped: false,
            path: String::new(),
            seconds: 5,
            status: "Ready".into(),
            error: false,
        }
    }

    fn record(&self) -> anyhow::Result<Operation> {
        let directory = std::env::current_dir()?.join("recordings");
        std::fs::create_dir_all(&directory)?;
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let path = directory.join(format!("{APP_NAME}-{timestamp}.wav"));
        Operation::record(
            path,
            CaptureOptions {
                input: Input::Default,
                duration: Duration::from_secs(self.seconds.into()),
            },
        )
    }

    fn start(&mut self, kind: Kind, result: anyhow::Result<Operation>) {
        match result {
            Ok(operation) => {
                self.running = Some((kind, operation));
                self.error = false;
                self.stopped = false;
                self.status = match kind {
                    Kind::Record => "Recording from the default input…",
                    Kind::Play => "Playing through the default output…",
                }
                .into();
            }
            Err(error) => self.show_error(error),
        }
    }

    fn show_error(&mut self, error: anyhow::Error) {
        self.error = true;
        self.status = format!("{error:#}");
    }

    fn finish(&mut self, kind: Kind, report: Report) {
        let heading = match (kind, self.stopped) {
            (Kind::Record, _) => {
                self.path = report.path.to_string_lossy().into_owned();
                "WAV saved"
            }
            (Kind::Play, false) => "Playback complete",
            (Kind::Play, true) => "Playback stopped",
        };
        let time = report.frames as f64 / f64::from(report.sample_rate);
        let peak_warning = if report.peak >= 1.0 {
            " (full scale)"
        } else {
            ""
        };
        self.status = format!(
            "{heading} · {time:.2} s\n{} · {} Hz · {} ch\nPeak {:.3}{peak_warning} · {} callbacks · {}–{} frames per block",
            report.device,
            report.sample_rate,
            report.channels,
            report.peak,
            report.callbacks,
            report.min_block,
            report.max_block,
        );
    }
}

impl eframe::App for AudioCheck {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self
            .running
            .as_ref()
            .is_some_and(|(_, operation)| operation.is_finished())
        {
            let (kind, operation) = self.running.take().unwrap();
            match operation.wait() {
                Ok(report) => self.finish(kind, report),
                Err(error) => self.show_error(error),
            }
        }
        let busy = self.running.is_some();
        if busy {
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(CANVAS).inner_margin(24.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        mark(ui);
                        ui.label(RichText::new(APP_NAME).size(24.0).strong());
                    });
                    ui.label(RichText::new("Music without limits.").color(MUTED));
                    ui.add_space(20.0);
                    ui.label(RichText::new("Audio Check").size(20.0).strong());
                    ui.label(
                        RichText::new(
                            "Record a short WAV from your Windows default input and play it back.",
                        )
                        .color(MUTED),
                    );
                    ui.add_space(12.0);
                    egui::Frame::new()
                        .fill(SURFACE)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .corner_radius(8)
                        .inner_margin(16.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let record =
                                    egui::Button::new(RichText::new("Record").color(CANVAS))
                                        .fill(RECORDING)
                                        .min_size(Vec2::new(76.0, 32.0));
                                if ui.add_enabled(!busy, record).clicked() {
                                    self.start(Kind::Record, self.record());
                                }
                                if ui
                                    .add_enabled(
                                        busy && !self.stopped,
                                        egui::Button::new("Stop").min_size(Vec2::new(68.0, 32.0)),
                                    )
                                    .clicked()
                                    && let Some((_, operation)) = &self.running
                                {
                                    operation.stop();
                                    self.stopped = true;
                                    self.status = "Stopping…".into();
                                }
                                let duration_label = ui.label("Duration");
                                ui.add_enabled(
                                    !busy,
                                    egui::DragValue::new(&mut self.seconds)
                                        .range(1..=MAX_SECONDS)
                                        .suffix(" s"),
                                )
                                .labelled_by(duration_label.id);
                            });
                            ui.add_space(12.0);
                            let label = ui.label("WAV file");
                            ui.horizontal(|ui| {
                                let width = (ui.available_width() - 78.0).max(100.0);
                                ui.add_enabled(
                                    !busy,
                                    egui::TextEdit::singleline(&mut self.path)
                                        .hint_text("Record or enter an existing WAV path")
                                        .desired_width(width),
                                )
                                .labelled_by(label.id);
                                if ui
                                    .add_enabled(
                                        !busy && !self.path.trim().is_empty(),
                                        egui::Button::new("Play").min_size(Vec2::new(64.0, 25.0)),
                                    )
                                    .clicked()
                                {
                                    let result = Operation::play(PathBuf::from(
                                        self.path.trim().trim_matches('"'),
                                    ));
                                    self.start(Kind::Play, result);
                                }
                            });
                        });
                    ui.add_space(12.0);
                    ui.label(RichText::new(&self.status).color(if self.error {
                        ERROR
                    } else {
                        MUTED
                    }));
                });
            });
    }
}

fn mark(ui: &mut egui::Ui) {
    let ctx = ui.ctx();
    let id = egui::Id::new("musbry-brand-mark");
    let texture = ctx
        .data(|data| data.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let icon = eframe::icon_data::from_png_bytes(BRAND_MARK).expect("Bundled MUSBRY mark");
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let texture = ctx.load_texture("MUSBRY mark", pixels, egui::TextureOptions::LINEAR);
            ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        });
    ui.image((texture.id(), Vec2::splat(36.0)));
}
