use crate::{BLUE, BORDER, CANVAS, MUTED, PURPLE, RAISED, SURFACE};
use eframe::egui::{self, Align2, Color32 as C, FontId, Pos2, Rect, RichText, Stroke, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    OpenLab,
    Midnight,
    Analog,
    Black,
    Forest,
    Retro,
    FruityLab,
    ProLab,
    Logistical,
}
pub const THEMES: [(Theme, &str); 9] = [
    (Theme::OpenLab, "OpenLab"),
    (Theme::Midnight, "Midnight Blue"),
    (Theme::Analog, "Analog Studio"),
    (Theme::Black, "Pure Black"),
    (Theme::Forest, "Forest"),
    (Theme::Retro, "Retro Wave"),
    (Theme::FruityLab, "FruityLab"),
    (Theme::ProLab, "ProLab"),
    (Theme::Logistical, "Logistical"),
];
#[derive(Clone, Copy)]
pub struct Colors {
    pub canvas: C,
    pub surface: C,
    pub raised: C,
    pub border: C,
    pub accent: C,
}
impl Theme {
    pub fn colors(self) -> Colors {
        let rgb = |hex: u32| C::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
        let (canvas, surface, raised, border, accent) = match self {
            Self::OpenLab => {
                return Colors {
                    canvas: CANVAS,
                    surface: SURFACE,
                    raised: RAISED,
                    border: BORDER,
                    accent: PURPLE,
                };
            }
            Self::Midnight => (0x0a1220, 0x152338, 0x203450, 0x354a67, 0x79acff),
            Self::Analog => (0x181410, 0x27221b, 0x393026, 0x504337, 0xf1b476),
            Self::Black => (0, 0x111111, 0x252525, 0x888888, 0xffffff),
            Self::Forest => (0x101914, 0x1c2922, 0x293c32, 0x425c4b, 0x80d4a3),
            Self::Retro => (0x191020, 0x2a1c38, 0x3a294c, 0x584264, 0xf39bdd),
            Self::FruityLab => (0x1c272d, 0x28363e, 0x394950, 0x50636a, 0xb6dc7a),
            Self::ProLab => (0x222225, 0x2e3034, 0x404449, 0x575e64, 0x83dad2),
            Self::Logistical => (0x161a25, 0x252b3b, 0x333e54, 0x4e607c, 0xa8c4ff),
        };
        Colors {
            canvas: rgb(canvas),
            surface: rgb(surface),
            raised: rgb(raised),
            border: rgb(border),
            accent: rgb(accent),
        }
    }

    pub fn control_style(self) -> (u8, C, C) {
        match self {
            Self::FruityLab => (4, C::from_rgb(245, 175, 109), self.colors().accent),
            Self::ProLab => (2, self.colors().accent, C::from_rgb(222, 188, 121)),
            Self::Logistical => (9, C::from_rgb(200, 176, 247), self.colors().accent),
            _ => (6, BLUE, PURPLE),
        }
    }
    fn path() -> Option<std::path::PathBuf> {
        Some(crate::preferences::directory()?.join("studio-theme.txt"))
    }
    pub fn load() -> Self {
        use std::io::Read;
        let mut name = String::new();
        if let Some(path) = Self::path()
            && let Ok(file) = std::fs::File::open(path)
            && file.take(64).read_to_string(&mut name).is_ok()
        {
            return THEMES
                .iter()
                .find(|(_, n)| *n == name)
                .map_or(Self::OpenLab, |t| t.0);
        }
        Self::OpenLab
    }
    pub fn save(self) -> anyhow::Result<()> {
        use std::io::Write;
        let path = Self::path()
            .ok_or_else(|| anyhow::anyhow!("Windows preferences folder unavailable"))?;
        let directory = path.parent().unwrap();
        std::fs::create_dir_all(directory)?;
        let mut stage = tempfile::NamedTempFile::new_in(directory)?;
        stage.write_all(THEMES.iter().find(|t| t.0 == self).unwrap().1.as_bytes())?;
        stage.persist(path)?;
        Ok(())
    }
}

pub fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).monospace().size(11.0).color(MUTED));
}
pub fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(29.0).strong());
}

pub enum HomeAction {
    Recent(std::path::PathBuf),
    ClearRecent,
    Blank,
    Open,
    Starter,
}

/// An original static sleeve for the bundled composition. The paths describe the cover artwork.
fn sleeve(p: &egui::Painter, r: Rect) {
    let painter = p.with_clip_rect(r);
    let pos = |x: f32, y: f32| Pos2::new(r.left() + x * r.width(), r.top() + y * r.height());
    let mut mesh = egui::Mesh::default();
    for (x, y, col) in [
        (0., 0., C::from_rgb(44, 30, 86)),
        (1., 0., C::from_rgb(65, 46, 158)),
        (0., 1., C::from_rgb(25, 21, 53)),
        (1., 1., C::from_rgb(18, 51, 105)),
    ] {
        mesh.colored_vertex(pos(x, y), col);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    painter.add(mesh);
    let side = r.height().min(r.width() * 0.56);
    let center = pos(0.76, 0.5);
    // A tilted, ridged torus. Draw the distant meridians first, leaving the central aperture open.
    let mut rings: Vec<_> = (0..116)
        .map(|i| i as f32 * std::f32::consts::TAU / 116.0)
        .collect();
    rings.sort_by(|a, b| a.sin().total_cmp(&b.sin()));
    for t in rings {
        let mut points = Vec::with_capacity(65);
        for j in 0..=64 {
            let a = std::f32::consts::TAU * j as f32 / 64.0;
            let radial = 0.38 + 0.13 * a.cos() + 0.027 * (3.0 * t).sin();
            let x = radial * t.cos();
            let y = radial * t.sin() * 0.52 + 0.15 * a.sin() + 0.055 * (2.0 * t).cos();
            points.push(
                center
                    + Vec2::new(
                        (x * 0.90 + y * 0.43) * side * 1.60,
                        (-x * 0.43 + y * 0.90) * side * 1.60,
                    ),
            );
        }
        let k = (1.0 + t.cos()) * 0.5;
        let light = 0.72 + 0.28 * t.sin();
        let col = C::from_rgb(
            ((136. + 93. * k) * light) as u8,
            ((105. + 64. * (1. - k)) * light) as u8,
            (250. * light) as u8,
        );
        painter.add(egui::Shape::line(points, Stroke::new(1.15_f32, col)));
    }
    painter.text(
        pos(0.045, 0.18),
        Align2::LEFT_CENTER,
        "OPENLAB  /  STARTER SESSION",
        FontId::monospace(12.0),
        C::from_rgb(215, 202, 255),
    );
    painter.text(
        pos(0.043, 0.51),
        Align2::LEFT_CENTER,
        "Night Drive",
        FontId::proportional((r.width() * 0.075).clamp(34., 64.)),
        C::WHITE,
    );
    painter.text(
        pos(0.045, 0.83),
        Align2::LEFT_CENTER,
        "120 BPM    /    D MINOR    /    4 TRACKS",
        FontId::monospace(11.0),
        C::from_rgb(216, 209, 239),
    );
}

pub fn home(ui: &mut egui::Ui, recent: &[std::path::PathBuf]) -> Option<HomeAction> {
    let mut action = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(14.0);
        title(ui, "Start a session");
        ui.add_space(14.0);
        let width = ui.available_width().min(1080.0);
        let (art, _) = ui.allocate_exact_size(
            Vec2::new(width, (width * 0.26).clamp(164., 266.)),
            egui::Sense::hover(),
        );
        sleeve(ui.painter(), art);
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Create Night Drive session")
                            .color(CANVAS)
                            .strong(),
                    )
                    .fill(C::from_rgb(190, 166, 255))
                    .min_size(Vec2::new(175., 34.)),
                )
                .clicked()
            {
                action = Some(HomeAction::Starter);
            }
            ui.label(RichText::new("Editable drums, bass, keys and lead.").color(MUTED));
        });
        ui.add_space(21.0);
        ui.separator();
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(egui::Button::new("Create project").min_size(Vec2::new(132., 32.)))
                .clicked()
            {
                action = Some(HomeAction::Blank);
            }
            if ui
                .add(egui::Button::new("Browse projects").min_size(Vec2::new(132., 32.)))
                .clicked()
            {
                action = Some(HomeAction::Open);
            }
        });
        if !recent.is_empty() {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                caption(ui, "RECENT PROJECTS");
                if ui.small_button("Clear list").clicked() {
                    action = Some(HomeAction::ClearRecent);
                }
            });
            ui.horizontal_wrapped(|ui| {
                for manifest in recent {
                    let name = manifest
                        .parent()
                        .and_then(|p| p.file_stem())
                        .unwrap_or_default()
                        .to_string_lossy();
                    if ui
                        .button(name)
                        .on_hover_text(manifest.display().to_string())
                        .clicked()
                    {
                        action = Some(HomeAction::Recent(manifest.clone()));
                    }
                }
            });
        }
    });
    action
}

pub enum TransportIcon {
    Rewind,
    Play,
    Stop,
    Record,
}

pub fn transport(ui: &mut egui::Ui, kind: TransportIcon, enabled: bool, active: bool) -> bool {
    let label = match kind {
        TransportIcon::Rewind => "Rewind",
        TransportIcon::Play => "Play",
        TransportIcon::Stop => "Stop",
        TransportIcon::Record => "Record",
    };
    let btn = egui::Button::new("")
        .min_size(Vec2::new(36., 27.))
        .selected(active);
    let response = ui.add_enabled(enabled, btn);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let center = response.rect.center();
    let color = if matches!(kind, TransportIcon::Record) && (enabled || active) {
        crate::RECORDING
    } else if enabled || active {
        C::WHITE
    } else {
        MUTED.gamma_multiply(0.45)
    };
    let p = ui.painter();
    match kind {
        TransportIcon::Play => p.add(egui::Shape::convex_polygon(
            vec![
                center + Vec2::new(-4., -6.),
                center + Vec2::new(6., 0.),
                center + Vec2::new(-4., 6.),
            ],
            color,
            Stroke::NONE,
        )),
        TransportIcon::Record => p.circle_filled(center, 5.5, color),
        TransportIcon::Stop => {
            p.rect_filled(Rect::from_center_size(center, Vec2::splat(10.)), 2, color)
        }
        TransportIcon::Rewind => {
            p.line_segment(
                [center + Vec2::new(-6., -6.), center + Vec2::new(-6., 6.)],
                Stroke::new(1.7_f32, color),
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    center + Vec2::new(4., -6.),
                    center + Vec2::new(-4., 0.),
                    center + Vec2::new(4., 6.),
                ],
                color,
                Stroke::NONE,
            ))
        }
    };
    response.on_hover_text(label).clicked()
}

pub fn lane_ink(index: usize) -> C {
    [
        C::from_rgb(184, 158, 255),
        C::from_rgb(111, 211, 202),
        C::from_rgb(244, 175, 118),
        C::from_rgb(135, 179, 255),
        C::from_rgb(235, 149, 190),
        BLUE,
    ][index % 6]
}
