use crate::{BLUE, BORDER, CANVAS, MUTED, PURPLE, RAISED, SURFACE};
use eframe::egui::{self, Align2, Color32 as C, FontId, Pos2, Rect, RichText, Stroke, Vec2};
use openlab_core::TrackKind;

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
    theme: Theme,
    pub canvas: C,
    pub surface: C,
    pub raised: C,
    pub border: C,
    pub accent: C,
}

const fn rgb(hex: u32) -> C {
    C::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[derive(Clone, Copy)]
pub struct Chrome {
    pub fill: C,
    pub muted: C,
    buttons: C,
    edge: C,
    text: C,
    selection: C,
}

impl Chrome {
    const fn new(
        fill: u32,
        buttons: u32,
        edge: u32,
        text: u32,
        muted: u32,
        selection: u32,
    ) -> Self {
        Self {
            fill: rgb(fill),
            buttons: rgb(buttons),
            edge: rgb(edge),
            text: rgb(text),
            muted: rgb(muted),
            selection: rgb(selection),
        }
    }

    pub fn apply(self, ui: &mut egui::Ui) {
        let v = ui.visuals_mut();
        v.override_text_color = Some(self.text);
        v.window_fill = self.fill;
        v.extreme_bg_color = self.buttons;
        v.faint_bg_color = self.buttons;
        v.selection.bg_fill = self.selection;
        v.selection.stroke.color = self.text;
        v.widgets.noninteractive.fg_stroke.color = self.text;
        v.widgets.noninteractive.bg_stroke.color = self.edge;
        for widget in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            widget.bg_fill = self.buttons;
            widget.weak_bg_fill = self.buttons;
            widget.bg_stroke.color = self.edge;
            widget.fg_stroke.color = self.text;
        }
        v.widgets.hovered.bg_fill = self.buttons.lerp_to_gamma(self.selection, 0.5);
        v.widgets.hovered.weak_bg_fill = v.widgets.hovered.bg_fill;
        v.widgets.active.bg_stroke.color = self.selection;
    }
}

#[derive(Clone, Copy)]
pub struct LaneColors {
    pub accent: C,
    pub header: C,
    pub body: C,
    pub ink: C,
    pub edge: C,
    pub text: C,
}

impl Colors {
    pub fn chrome(self) -> Option<Chrome> {
        match self.theme {
            Theme::FruityLab => Some(Chrome::new(
                0x475457, 0x354248, 0x56656a, 0xf0f1eb, 0xd1dad4, 0x56734c,
            )),
            Theme::ProLab => Some(Chrome::new(
                0xb9bdbf, 0xcbd0d1, 0x747e83, 0x20282d, 0x30383d, 0x92bada,
            )),
            Theme::Logistical => Some(Chrome::new(
                0xaaa9a7, 0xb9b8b5, 0x7a7a78, 0x22262b, 0x33373b, 0x86add8,
            )),
            _ => None,
        }
    }

    pub fn workspace(self) -> C {
        if self.theme == Theme::ProLab {
            rgb(0x42474b)
        } else {
            self.canvas
        }
    }

    pub fn ruler(self) -> C {
        if self.theme == Theme::FruityLab {
            rgb(0x29383f)
        } else {
            self.surface
        }
    }

    pub fn canvas_text(self) -> C {
        if self.theme == Theme::ProLab {
            rgb(0x39434a)
        } else {
            MUTED
        }
    }

    pub fn lane_divider(self) -> C {
        if self.chrome().is_some() {
            self.border
        } else {
            BORDER
        }
    }

    pub fn transport(self) -> C {
        match self.theme {
            Theme::ProLab => rgb(0x172218),
            Theme::Logistical => rgb(0x222731),
            _ => self.surface,
        }
    }

    pub fn playhead(self) -> C {
        match self.theme {
            Theme::FruityLab => self.accent,
            Theme::ProLab => rgb(0xa4332e),
            Theme::Logistical => rgb(0xd2d5db),
            _ => BLUE,
        }
    }

    pub fn meter_green(self) -> C {
        match self.theme {
            Theme::FruityLab => rgb(0xa8cb67),
            Theme::ProLab => rgb(0xa2d348),
            Theme::Logistical => rgb(0x89c878),
            _ => rgb(0x60d1ac),
        }
    }

    pub fn lane(self, index: usize, kind: TrackKind) -> LaneColors {
        let (accent, header, body, ink, edge, text) = match self.theme {
            Theme::FruityLab => {
                let tint = rgb([
                    0x915887, 0x69867e, 0xa08267, 0x658d89, 0x866b85, 0x6584a1, 0x858b65, 0x796c9c,
                ][index % 8]);
                let pale = tint.lerp_to_gamma(rgb(0xf5f4ea), 0.66);
                (
                    pale,
                    self.surface.lerp_to_gamma(tint, 0.34),
                    self.canvas.lerp_to_gamma(tint, 0.40),
                    pale,
                    tint,
                    rgb(0xf2eeea),
                )
            }
            Theme::ProLab => {
                let tint = rgb([
                    0xa6b65e, 0x56b5dc, 0xb48cda, 0x6bb6aa, 0xd982b2, 0x85b6dc, 0xd7c66f, 0xdc8d82,
                ][index % 8]);
                (
                    tint.lerp_to_gamma(C::WHITE, 0.55),
                    self.surface.lerp_to_gamma(tint, 0.25),
                    tint.lerp_to_gamma(rgb(0xf0f0e6), 0.47),
                    tint.lerp_to_gamma(rgb(0x111824), 0.78),
                    tint.lerp_to_gamma(rgb(0x202b35), 0.58),
                    rgb(0x151e28),
                )
            }
            Theme::Logistical => {
                let body = if kind == TrackKind::Audio {
                    rgb(0x426da9)
                } else {
                    rgb([0x3a639c, 0x3c679d, 0x327380, 0x4775a6, 0x456ba2, 0x32786d][index % 6])
                };
                (
                    rgb(0x9bc9ff),
                    self.surface,
                    body,
                    rgb(0xd0e5ff),
                    rgb(0x789cce),
                    C::WHITE,
                )
            }
            _ => {
                let ink = lane_ink(index);
                (
                    ink,
                    self.surface,
                    ink.gamma_multiply(0.32),
                    ink,
                    ink.gamma_multiply(0.65),
                    C::WHITE,
                )
            }
        };
        LaneColors {
            accent,
            header,
            body,
            ink,
            edge,
            text,
        }
    }

    pub fn lane_background(self, index: usize, selected: bool, lane: LaneColors) -> C {
        let even = index.is_multiple_of(2);
        if self.theme == Theme::ProLab {
            return if selected {
                self.canvas.lerp_to_gamma(lane.body, 0.32)
            } else {
                self.canvas
                    .lerp_to_gamma(self.border, if even { 0.09 } else { 0.02 })
            };
        }
        if selected {
            lane.accent.gamma_multiply(0.12)
        } else {
            self.surface.gamma_multiply(if even { 0.32 } else { 0.15 })
        }
    }

    pub fn region_body(self, lane: LaneColors, selected: bool, midi: bool) -> C {
        if self.chrome().is_some() {
            if selected {
                lane.body.lerp_to_gamma(lane.ink, 0.10)
            } else {
                lane.body
            }
        } else if selected || midi {
            lane.ink.gamma_multiply(if selected { 0.48 } else { 0.20 })
        } else {
            lane.body
        }
    }

    pub fn midi_edge(self, lane: LaneColors) -> C {
        if self.chrome().is_some() {
            lane.edge
        } else {
            lane.ink.gamma_multiply(0.55)
        }
    }

    pub fn drag_body(self, lane: LaneColors) -> C {
        if self.chrome().is_some() {
            self.region_body(lane, true, false)
        } else {
            lane.ink.gamma_multiply(0.62)
        }
    }

    pub fn clip_title(self, lane: LaneColors, selected: bool) -> (Option<C>, C) {
        if self.theme == Theme::Logistical && selected {
            (Some(rgb(0xbcd5f2)), rgb(0x182f50))
        } else {
            (None, lane.text)
        }
    }
}

impl Theme {
    pub fn colors(self) -> Colors {
        let (canvas, surface, raised, border, accent) = match self {
            Self::OpenLab => {
                return Colors {
                    theme: self,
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
            Self::FruityLab => (0x30424b, 0x3d494e, 0x49575c, 0x52636a, 0xbdde74),
            Self::ProLab => (0xb9bdb9, 0x4b5256, 0x565e63, 0x777f82, 0xc4df75),
            Self::Logistical => (0x2f2f30, 0x505050, 0x5d5d5e, 0x68696b, 0xa7ceff),
        };
        Colors {
            theme: self,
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
            Self::ProLab => (2, rgb(0x7db5e3), rgb(0xd6b95f)),
            Self::Logistical => (7, rgb(0x91b4e3), self.colors().accent),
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
