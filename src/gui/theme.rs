//! Modernes Erscheinungsbild (dunkles und helles Theme) und kleine Widgets.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Margin, Rect, Response, RichText,
    Sense, Shadow, Stroke, Style, TextStyle, Theme, Ui, Visuals,
};
use phototool::util::fmt_count;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const ACCENT_DARK: Color32 = Color32::from_rgb(136, 118, 255);
pub const ACCENT_LIGHT: Color32 = Color32::from_rgb(98, 76, 245);

const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

pub const PALETTE: [Color32; 10] = [
    Color32::from_rgb(239, 83, 80),
    Color32::from_rgb(66, 165, 245),
    Color32::from_rgb(102, 187, 106),
    Color32::from_rgb(255, 202, 40),
    Color32::from_rgb(171, 71, 188),
    Color32::from_rgb(255, 138, 61),
    Color32::from_rgb(38, 198, 218),
    Color32::from_rgb(236, 64, 122),
    Color32::from_rgb(141, 110, 99),
    Color32::from_rgb(120, 144, 156),
];

pub fn cat_color(id: i64) -> Color32 {
    PALETTE[id.rem_euclid(PALETTE.len() as i64) as usize]
}

/// Gut lesbare Textfarbe auf einer farbigen Fläche.
pub fn on_color(c: Color32) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if l > 165.0 {
        Color32::from_rgb(25, 25, 30)
    } else {
        Color32::WHITE
    }
}

pub fn icon_data() -> egui::IconData {
    let img = image::load_from_memory(ICON_PNG).expect("Icon").to_rgba8();
    egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }
}

pub fn load_logo(ctx: &egui::Context) -> egui::TextureHandle {
    let img = image::load_from_memory(ICON_PNG).expect("Icon").to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    ctx.load_texture("logo", ci, egui::TextureOptions::LINEAR)
}

pub fn install(ctx: &egui::Context) {
    ctx.style_mut_of(Theme::Dark, |s| {
        s.visuals = dark();
        common(s);
    });
    ctx.style_mut_of(Theme::Light, |s| {
        s.visuals = light();
        common(s);
    });
}

fn common(s: &mut Style) {
    use TextStyle::*;
    s.text_styles = [
        (Heading, FontId::proportional(19.0)),
        (Body, FontId::proportional(14.0)),
        (Button, FontId::proportional(14.0)),
        (Small, FontId::proportional(11.5)),
        (Monospace, FontId::monospace(12.5)),
    ]
    .into();
    s.spacing.item_spacing = vec2(8.0, 6.0);
    s.spacing.button_padding = vec2(10.0, 5.0);
    s.spacing.interact_size.y = 26.0;
    s.spacing.window_margin = Margin::same(14);
    s.spacing.menu_margin = Margin::same(8);
    s.spacing.scroll = egui::style::ScrollStyle::floating();
    let v = &mut s.visuals;
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(8);
        w.expansion = 0.0;
    }
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 30,
        spread: 0,
        color: Color32::from_black_alpha(90),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(70),
    };
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.hyperlink_color = v.selection.bg_fill;
    v.slider_trailing_fill = true;
}

fn dark() -> Visuals {
    let mut v = Visuals::dark();
    let rgb = Color32::from_rgb;
    v.panel_fill = rgb(23, 25, 31);
    v.window_fill = rgb(30, 33, 41);
    v.extreme_bg_color = rgb(17, 19, 24);
    v.faint_bg_color = rgb(30, 33, 41);
    v.code_bg_color = rgb(36, 40, 50);
    v.window_stroke = Stroke::new(1.0_f32, rgb(46, 50, 62));
    v.widgets.noninteractive.bg_fill = v.panel_fill;
    v.widgets.noninteractive.weak_bg_fill = v.panel_fill;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, rgb(40, 44, 54));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, rgb(176, 182, 196));
    for (w, fill, fg) in [
        (&mut v.widgets.inactive, rgb(37, 41, 52), rgb(214, 218, 228)),
        (&mut v.widgets.hovered, rgb(47, 52, 66), rgb(245, 246, 250)),
        (&mut v.widgets.active, rgb(58, 64, 80), Color32::WHITE),
        (&mut v.widgets.open, rgb(42, 46, 58), rgb(240, 242, 248)),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.5_f32, fg);
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, rgb(72, 78, 98));
    v.selection.bg_fill = ACCENT_DARK;
    v.warn_fg_color = rgb(255, 176, 70);
    v.error_fg_color = rgb(255, 99, 99);
    v
}

fn light() -> Visuals {
    let mut v = Visuals::light();
    let rgb = Color32::from_rgb;
    v.panel_fill = rgb(246, 247, 251);
    v.window_fill = Color32::WHITE;
    v.extreme_bg_color = Color32::WHITE;
    v.faint_bg_color = rgb(240, 241, 246);
    v.code_bg_color = rgb(232, 234, 241);
    v.window_stroke = Stroke::new(1.0_f32, rgb(222, 225, 233));
    v.widgets.noninteractive.bg_fill = v.panel_fill;
    v.widgets.noninteractive.weak_bg_fill = v.panel_fill;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, rgb(226, 229, 237));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, rgb(70, 76, 90));
    for (w, fill, fg) in [
        (&mut v.widgets.inactive, rgb(233, 235, 242), rgb(40, 44, 56)),
        (&mut v.widgets.hovered, rgb(221, 224, 234), rgb(20, 22, 30)),
        (&mut v.widgets.active, rgb(208, 212, 226), rgb(10, 12, 20)),
        (&mut v.widgets.open, rgb(226, 229, 238), rgb(20, 22, 30)),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.5_f32, fg);
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, rgb(196, 200, 214));
    v.selection.bg_fill = ACCENT_LIGHT;
    v
}

/// Hintergrund der Foto-Fläche.
pub fn canvas(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_rgb(15, 17, 21)
    } else {
        Color32::from_rgb(234, 236, 242)
    }
}

/// Hintergrund einer Foto-Kachel.
pub fn tile(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_rgb(27, 30, 37)
    } else {
        Color32::from_rgb(222, 225, 233)
    }
}

/// Einzeiliger Text, bei Platzmangel mit „…“ gekürzt.
pub fn elide(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width: max_w.max(8.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.fonts(|f| f.layout_job(job))
}

/// Menü-Knopf mit drei waagerechten Strichen (☰).
pub fn hamburger(ui: &mut Ui) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, 7.0, v.widgets.hovered.weak_bg_fill);
        }
        let col = if resp.hovered() {
            v.strong_text_color()
        } else {
            v.text_color()
        };
        let c = rect.center();
        for dy in [-5.5_f32, 0.0, 5.5] {
            ui.painter().line_segment(
                [pos2(c.x - 8.0, c.y + dy), pos2(c.x + 8.0, c.y + dy)],
                Stroke::new(2.0_f32, col),
            );
        }
    }
    resp
}

/// Abschnittsüberschrift der Seitenleiste.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(12.0);
    ui.label(
        RichText::new(title.to_uppercase())
            .size(11.0)
            .strong()
            .color(ui.visuals().weak_text_color()),
    );
    ui.add_space(2.0);
}

#[derive(Default)]
pub struct NavItem<'a> {
    pub icon: Option<&'a str>,
    pub dot: Option<Color32>,
    pub label: &'a str,
    pub count: Option<u64>,
    pub kbd: Option<u8>,
    pub selected: bool,
    pub warn: bool,
}

/// Zeile der Seitenleiste (ganze Breite, Icon/Farbpunkt, Name, Anzahl).
pub fn nav_item(ui: &mut Ui, item: NavItem) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let accent = v.selection.bg_fill;
        let p = ui.painter();
        if item.selected {
            p.rect_filled(rect, 7.0, accent.gamma_multiply(0.22));
        } else if resp.hovered() {
            p.rect_filled(rect, 7.0, v.widgets.hovered.weak_bg_fill);
        }
        let cy = rect.center().y;
        let mut x = rect.left() + 9.0;
        if let Some(c) = item.dot {
            p.circle_filled(pos2(x + 5.0, cy), 5.0, c);
            x += 18.0;
        }
        if let Some(i) = item.icon {
            p.text(
                pos2(x, cy),
                Align2::LEFT_CENTER,
                i,
                FontId::proportional(14.0),
                if item.selected {
                    accent
                } else {
                    v.text_color()
                },
            );
            x += 22.0;
        }
        let text_color = if item.warn {
            v.warn_fg_color
        } else if item.selected {
            v.strong_text_color()
        } else {
            v.text_color()
        };
        let mut right = rect.right() - 6.0;
        if let Some(n) = item.count {
            let g = p.layout_no_wrap(
                fmt_count(n),
                FontId::proportional(11.5),
                v.weak_text_color(),
            );
            let pill = Rect::from_min_size(
                pos2(right - g.size().x - 12.0, cy - 9.0),
                vec2(g.size().x + 12.0, 18.0),
            );
            p.rect_filled(pill, 9.0, v.widgets.inactive.weak_bg_fill);
            p.galley(pill.center() - g.size() / 2.0, g, v.weak_text_color());
            right = pill.left() - 5.0;
        }
        if let Some(k) = item.kbd {
            let g = p.layout_no_wrap(k.to_string(), FontId::monospace(11.0), v.text_color());
            let r = Rect::from_center_size(pos2(right - 9.0, cy), vec2(18.0, 18.0));
            p.rect_stroke(
                r,
                4.0,
                Stroke::new(1.0_f32, v.weak_text_color()),
                egui::StrokeKind::Inside,
            );
            p.galley(r.center() - g.size() / 2.0, g, v.text_color());
            right = r.left() - 5.0;
        }
        let g = elide(
            ui,
            item.label,
            FontId::proportional(14.0),
            text_color,
            right - x,
        );
        ui.painter()
            .galley(pos2(x, cy - g.size().y / 2.0), g, text_color);
    }
    resp
}

/// Abgerundeter „Chip“ (Tag, Kategorie, aktiver Filter).
pub fn chip(
    ui: &mut Ui,
    text: impl Into<String>,
    fill: Color32,
    fg: Color32,
    stroke: Stroke,
) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text.into()).color(fg).size(13.0))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(12))
            .min_size(vec2(0.0, 24.0)),
    )
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

const TOAST_TIME: f32 = 4.0;

pub fn show_toasts(ctx: &egui::Context, toasts: &mut Vec<Toast>) {
    toasts.retain(|t| t.at.elapsed().as_secs_f32() < TOAST_TIME);
    if toasts.is_empty() {
        return;
    }
    ctx.request_repaint_after(Duration::from_millis(100));
    egui::Area::new(egui::Id::new("toasts"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -46.0))
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            let n = toasts.len();
            for t in toasts.iter().skip(n.saturating_sub(4)) {
                let age = t.at.elapsed().as_secs_f32();
                let alpha =
                    ((TOAST_TIME - age) / 0.4).clamp(0.0, 1.0) * (age / 0.15).clamp(0.0, 1.0);
                let v = ui.visuals().clone();
                egui::Frame::default()
                    .fill(v.window_fill)
                    .stroke(v.window_stroke)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(14, 10))
                    .shadow(v.popup_shadow)
                    .multiply_with_opacity(alpha)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon, col) = if t.error {
                                ("⚠", v.error_fg_color)
                            } else {
                                ("✔", v.selection.bg_fill)
                            };
                            ui.label(
                                RichText::new(icon)
                                    .color(col.gamma_multiply(alpha))
                                    .size(15.0),
                            );
                            ui.label(
                                RichText::new(&t.text).color(v.text_color().gamma_multiply(alpha)),
                            );
                        });
                    });
                ui.add_space(6.0);
            }
        });
}
