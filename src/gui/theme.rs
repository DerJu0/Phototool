//! Erscheinungsbild im Industrie-/Tech-Stil: Papiergrau, Tintenschwarz und
//! Signalgelb, kantige Flächen, Haarlinien, Eckmarkierungen und Mono-Beschriftungen.
//! Dazu die kleinen eigenen Widgets (Navigationszeilen, Label-Chips, Toasts …).

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Margin, Painter, Rect, Response,
    RichText, Sense, Shadow, Stroke, Style, TextStyle, Theme, Ui, Visuals,
};
use phototool::util::fmt_count;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Signalgelb – die voreingestellte Akzentfarbe.
pub const YELLOW: Color32 = Color32::from_rgb(255, 228, 0);
/// Tintenschwarz.
pub const INK: Color32 = Color32::from_rgb(20, 20, 22);

/// Aktuelle Akzentfarbe (0xRRGGBB) – zur Laufzeit wählbar.
static ACCENT: AtomicU32 = AtomicU32::new(0xFFE400);

/// Vorgaben für die Akzentfarbe (Name, Farbe).
pub const ACCENT_PRESETS: [(&str, Color32); 10] = [
    ("Signalgelb", YELLOW),
    ("Orange", Color32::from_rgb(255, 122, 26)),
    ("Rot", Color32::from_rgb(235, 52, 52)),
    ("Magenta", Color32::from_rgb(232, 0, 122)),
    ("Violett", Color32::from_rgb(130, 96, 255)),
    ("Blau", Color32::from_rgb(30, 120, 255)),
    ("Cyan", Color32::from_rgb(0, 190, 230)),
    ("Grün", Color32::from_rgb(40, 200, 90)),
    ("Lime", Color32::from_rgb(190, 235, 30)),
    ("Weiß", Color32::from_rgb(236, 236, 230)),
];

/// Die aktuelle Akzentfarbe (Auswahl, Markierungen, Hauptaktionen).
pub fn accent() -> Color32 {
    let v = ACCENT.load(Ordering::Relaxed);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Lesbare Schrift auf der Akzentfarbe (schwarz oder weiß).
pub fn on_accent() -> Color32 {
    on_color(accent())
}

pub fn set_accent(c: Color32) {
    ACCENT.store(
        ((c.r() as u32) << 16) | ((c.g() as u32) << 8) | c.b() as u32,
        Ordering::Relaxed,
    );
}

/// #RRGGBB ↔ Farbe (für die gespeicherte Einstellung).
pub fn accent_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

pub fn parse_hex(s: &str) -> Option<Color32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}
/// Zusatzfarben der Signallinie.
pub const CYAN: Color32 = Color32::from_rgb(0, 176, 230);
pub const MAGENTA: Color32 = Color32::from_rgb(232, 0, 122);

const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

/// Kategorie-Farben: kräftige Signalfarben (Gelb ist der Auswahl vorbehalten).
pub const PALETTE: [Color32; 10] = [
    Color32::from_rgb(232, 0, 122),
    Color32::from_rgb(0, 160, 233),
    Color32::from_rgb(45, 184, 77),
    Color32::from_rgb(255, 106, 19),
    Color32::from_rgb(123, 92, 255),
    Color32::from_rgb(229, 57, 53),
    Color32::from_rgb(0, 137, 123),
    Color32::from_rgb(141, 110, 99),
    Color32::from_rgb(84, 110, 122),
    Color32::from_rgb(170, 190, 30),
];

pub fn cat_color(id: i64) -> Color32 {
    PALETTE[id.rem_euclid(PALETTE.len() as i64) as usize]
}

/// Gut lesbare Textfarbe auf einer farbigen Fläche.
pub fn on_color(c: Color32) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if l > 150.0 {
        INK
    } else {
        Color32::WHITE
    }
}

/// Haarlinien-Farbe.
pub fn line(v: &Visuals) -> Color32 {
    v.widgets.noninteractive.bg_stroke.color
}

/// Hintergrund eines ausgewählten Listeneintrags (+ Vordergrund).
pub fn selected_colors(v: &Visuals) -> (Color32, Color32) {
    if v.dark_mode {
        (Color32::from_rgb(38, 40, 45), Color32::WHITE)
    } else {
        (INK, Color32::WHITE)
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
        (Monospace, FontId::monospace(12.0)),
    ]
    .into();
    s.spacing.item_spacing = vec2(8.0, 6.0);
    s.spacing.button_padding = vec2(10.0, 5.0);
    s.spacing.interact_size.y = 26.0;
    s.spacing.window_margin = Margin::same(14);
    s.spacing.menu_margin = Margin::same(6);
    s.spacing.scroll = egui::style::ScrollStyle::floating();
    let v = &mut s.visuals;
    // Kantig: keine Rundungen
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::ZERO;
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::ZERO;
        w.expansion = 0.0;
    }
    // Harte, versetzte Schatten statt weicher Unschärfe
    v.window_shadow = Shadow {
        offset: [6, 6],
        blur: 0,
        spread: 0,
        color: Color32::from_black_alpha(60),
    };
    v.popup_shadow = Shadow {
        offset: [4, 4],
        blur: 0,
        spread: 0,
        color: Color32::from_black_alpha(50),
    };
    v.selection.bg_fill = accent();
    v.selection.stroke = Stroke::new(1.0_f32, on_accent());
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };
}

fn widgets(
    v: &mut Visuals,
    fills: [Color32; 4],
    fgs: [Color32; 4],
    line: Color32,
    hover_line: Color32,
) {
    for (i, w) in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ]
    .into_iter()
    .enumerate()
    {
        w.bg_fill = fills[i];
        w.weak_bg_fill = fills[i];
        w.bg_stroke = Stroke::new(1.0_f32, if i == 0 || i == 3 { line } else { hover_line });
        w.fg_stroke = Stroke::new(1.5_f32, fgs[i]);
    }
}

fn dark() -> Visuals {
    let mut v = Visuals::dark();
    let rgb = Color32::from_rgb;
    v.panel_fill = rgb(20, 21, 24);
    v.window_fill = rgb(27, 28, 32);
    v.extreme_bg_color = rgb(13, 14, 16);
    v.faint_bg_color = rgb(27, 28, 32);
    v.code_bg_color = rgb(34, 36, 40);
    let line = rgb(48, 50, 56);
    v.window_stroke = Stroke::new(1.0_f32, rgb(70, 72, 78));
    v.widgets.noninteractive.bg_fill = v.panel_fill;
    v.widgets.noninteractive.weak_bg_fill = v.panel_fill;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, rgb(170, 170, 164));
    widgets(
        &mut v,
        [
            rgb(30, 31, 35),
            rgb(40, 42, 47),
            rgb(52, 54, 60),
            rgb(36, 38, 42),
        ],
        [
            rgb(214, 214, 208),
            rgb(250, 250, 246),
            Color32::WHITE,
            rgb(240, 240, 236),
        ],
        line,
        rgb(120, 120, 114),
    );
    v.hyperlink_color = accent();
    v.warn_fg_color = rgb(255, 170, 40);
    v.error_fg_color = rgb(255, 86, 86);
    v
}

fn light() -> Visuals {
    let mut v = Visuals::light();
    let rgb = Color32::from_rgb;
    v.panel_fill = rgb(244, 244, 241);
    v.window_fill = Color32::WHITE;
    v.extreme_bg_color = Color32::WHITE;
    v.faint_bg_color = rgb(236, 236, 232);
    v.code_bg_color = rgb(230, 230, 226);
    let line = rgb(208, 208, 202);
    v.window_stroke = Stroke::new(1.0_f32, INK);
    v.widgets.noninteractive.bg_fill = v.panel_fill;
    v.widgets.noninteractive.weak_bg_fill = v.panel_fill;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, line);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, rgb(60, 60, 58));
    widgets(
        &mut v,
        [
            rgb(234, 234, 230),
            rgb(222, 222, 217),
            rgb(205, 205, 199),
            rgb(228, 228, 223),
        ],
        [rgb(36, 36, 38), INK, INK, INK],
        line,
        INK,
    );
    v.hyperlink_color = INK;
    v.warn_fg_color = rgb(196, 98, 0);
    v.error_fg_color = rgb(200, 30, 30);
    v
}

/// Hintergrund der Foto-Fläche.
pub fn canvas(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_rgb(10, 11, 12)
    } else {
        Color32::from_rgb(226, 226, 221)
    }
}

/// Hintergrund einer Foto-Kachel.
pub fn tile(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_rgb(26, 27, 30)
    } else {
        Color32::from_rgb(214, 214, 208)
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

// ------------------------------------------------------------------ Ornamente

/// L-förmige Eckmarkierungen an allen vier Ecken.
pub fn corner_brackets(p: &Painter, r: Rect, len: f32, stroke: Stroke) {
    let (l, t, rr, b) = (r.left(), r.top(), r.right(), r.bottom());
    for (c, dx, dy) in [
        (pos2(l, t), 1.0, 1.0),
        (pos2(rr, t), -1.0, 1.0),
        (pos2(l, b), 1.0, -1.0),
        (pos2(rr, b), -1.0, -1.0),
    ] {
        p.line_segment([c, c + vec2(len * dx, 0.0)], stroke);
        p.line_segment([c, c + vec2(0.0, len * dy)], stroke);
    }
}

/// Diagonale Schraffur innerhalb eines Rechtecks.
pub fn hatch(p: &Painter, r: Rect, color: Color32, gap: f32) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let h = r.height();
    let mut x = r.left() - h;
    while x < r.right() {
        p.line_segment(
            [pos2(x, r.bottom()), pos2(x + h, r.top())],
            Stroke::new(1.0_f32, color),
        );
        x += gap;
    }
}

/// Dünne Signallinie (Haarlinie mit Gelb/Cyan/Magenta-Segmenten am rechten Ende).
pub fn signal_line(p: &Painter, left: f32, right: f32, y: f32, base: Color32) {
    p.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(1.0_f32, base));
    let mut x = right;
    for (w, c) in [(28.0, MAGENTA), (56.0, CYAN), (150.0, accent())] {
        p.line_segment([pos2(x - w, y), pos2(x, y)], Stroke::new(3.0_f32, c));
        x -= w + 4.0;
    }
}

// ------------------------------------------------------------------ Widgets

/// Fünfzackiger Stern (aus konvexen Dreiecken, damit er sauber gefüllt wird).
pub fn star(p: &Painter, c: egui::Pos2, r: f32, fill: Color32) {
    let pts: Vec<egui::Pos2> = (0..10)
        .map(|i| {
            let a = std::f32::consts::PI * (i as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
            let rr = if i % 2 == 0 { r } else { r * 0.45 };
            c + vec2(a.cos() * rr, a.sin() * rr)
        })
        .collect();
    for i in 0..10 {
        p.add(egui::Shape::convex_polygon(
            vec![c, pts[i], pts[(i + 1) % 10]],
            fill,
            Stroke::NONE,
        ));
    }
}

/// Fünf Sterne nebeneinander (nur Anzeige), z. B. auf Kacheln.
pub fn stars(p: &Painter, left_center: egui::Pos2, r: f32, rating: u8, on: Color32, off: Color32) {
    for i in 0..5u8 {
        let c = left_center + vec2(r + i as f32 * (r * 2.2), 0.0);
        star(p, c, r, if i < rating { on } else { off });
    }
}

/// Klickbare Sternebewertung. Liefert die angeklickte Bewertung
/// (erneuter Klick auf dieselbe Zahl = 0 Sterne).
pub fn star_rating(ui: &mut Ui, current: Option<u8>) -> Option<u8> {
    let r = 9.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(5.0 * r * 2.4, r * 2.4), Sense::click());
    let v = ui.visuals().clone();
    let hover_n = resp
        .hover_pos()
        .map(|p| (((p.x - rect.left()) / (r * 2.4)).floor() as u8 + 1).min(5));
    let shown = hover_n.or(current).unwrap_or(0);
    for i in 0..5u8 {
        let c = rect.left_center() + vec2(r * 1.2 + i as f32 * r * 2.4, 0.0);
        let col = if i < shown { accent() } else { line(&v) };
        star(ui.painter(), c, r, col);
    }
    if resp.clicked() {
        let n = hover_n.unwrap_or(0);
        return Some(if current == Some(n) { 0 } else { n });
    }
    None
}

/// Farbmarken-Auswahl (keine + 5 Farben). Liefert die angeklickte Marke.
pub fn label_picker(ui: &mut Ui, current: Option<u8>) -> Option<u8> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for l in 0..=5u8 {
            let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
            let v = ui.visuals();
            let p = ui.painter();
            if l == 0 {
                p.rect_stroke(
                    r.shrink(2.0),
                    0.0,
                    Stroke::new(1.0_f32, v.weak_text_color()),
                    egui::StrokeKind::Inside,
                );
                p.line_segment(
                    [r.shrink(4.0).left_bottom(), r.shrink(4.0).right_top()],
                    Stroke::new(1.0_f32, v.weak_text_color()),
                );
            } else {
                p.rect_filled(r.shrink(2.0), 0.0, label_color(l));
            }
            if current == Some(l) {
                p.rect_stroke(
                    r,
                    0.0,
                    Stroke::new(2.0_f32, v.strong_text_color()),
                    egui::StrokeKind::Inside,
                );
            } else if resp.hovered() {
                p.rect_stroke(
                    r,
                    0.0,
                    Stroke::new(1.0_f32, v.strong_text_color()),
                    egui::StrokeKind::Inside,
                );
            }
            let name = phototool::db::LABELS
                .iter()
                .find(|x| x.0 == l)
                .map(|x| x.1)
                .unwrap_or("Keine");
            if resp.on_hover_text(name).clicked() {
                out = Some(l);
            }
        }
    });
    out
}

/// Farbe einer Farbmarke (1–5).
pub fn label_color(l: u8) -> Color32 {
    phototool::db::LABELS
        .iter()
        .find(|x| x.0 == l)
        .map(|x| Color32::from_rgb(x.2[0], x.2[1], x.2[2]))
        .unwrap_or(Color32::TRANSPARENT)
}

/// Menü-Knopf mit drei waagerechten Strichen (☰).
pub fn hamburger(ui: &mut Ui) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let (bg, fg) = if resp.hovered() {
            selected_colors(v)
        } else {
            (Color32::TRANSPARENT, v.strong_text_color())
        };
        ui.painter().rect_filled(rect, 0.0, bg);
        let c = rect.center();
        for dy in [-5.5_f32, 0.0, 5.5] {
            ui.painter().line_segment(
                [pos2(c.x - 8.0, c.y + dy), pos2(c.x + 8.0, c.y + dy)],
                Stroke::new(2.0_f32, fg),
            );
        }
    }
    resp
}

/// Abschnittsüberschrift: gelber Balken, Mono-Titel, Haarlinie bis zum Rand.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(14.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    let v = ui.visuals();
    let p = ui.painter();
    p.rect_filled(
        Rect::from_min_size(rect.left_top() + vec2(0.0, 3.0), vec2(4.0, 10.0)),
        0.0,
        accent(),
    );
    let g = p.layout_no_wrap(
        title.to_uppercase(),
        FontId::monospace(11.0),
        v.strong_text_color(),
    );
    let gx = rect.left() + 10.0;
    let gw = g.size().x;
    p.galley(
        pos2(gx, rect.center().y - g.size().y / 2.0),
        g,
        v.strong_text_color(),
    );
    let lx = gx + gw + 8.0;
    if lx < rect.right() - 6.0 {
        p.line_segment(
            [
                pos2(lx, rect.center().y),
                pos2(rect.right(), rect.center().y),
            ],
            Stroke::new(1.0_f32, line(v)),
        );
        p.line_segment(
            [
                pos2(rect.right(), rect.center().y - 3.0),
                pos2(rect.right(), rect.center().y + 3.0),
            ],
            Stroke::new(1.0_f32, v.weak_text_color()),
        );
    }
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
    /// Aus den Ergebnissen ausgeschlossen: durchgestrichen und blass
    pub excluded: bool,
}

/// Zeile der Seitenleiste: ausgewählt = Tintenblock mit gelber Kante.
pub fn nav_item(ui: &mut Ui, item: NavItem) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let p = ui.painter();
        let (sel_bg, sel_fg) = selected_colors(v);
        if item.selected {
            p.rect_filled(rect, 0.0, sel_bg);
            p.rect_filled(
                Rect::from_min_size(rect.min, vec2(4.0, rect.height())),
                0.0,
                accent(),
            );
        } else if resp.hovered() {
            p.rect_filled(rect, 0.0, v.widgets.hovered.weak_bg_fill);
            p.rect_filled(
                Rect::from_min_size(rect.min, vec2(2.0, rect.height())),
                0.0,
                v.strong_text_color(),
            );
        }
        let cy = rect.center().y;
        let mut x = rect.left() + 12.0;
        let fg = if item.selected {
            sel_fg
        } else {
            v.text_color()
        };
        if let Some(c) = item.dot {
            let r = Rect::from_center_size(pos2(x + 4.0, cy), vec2(8.0, 8.0));
            p.rect_filled(r, 0.0, c);
            x += 18.0;
        }
        if let Some(i) = item.icon {
            p.text(
                pos2(x, cy),
                Align2::LEFT_CENTER,
                i,
                FontId::proportional(14.0),
                if item.selected { accent() } else { fg },
            );
            x += 22.0;
        }
        let text_color = if item.warn {
            v.warn_fg_color
        } else if item.excluded {
            v.weak_text_color()
        } else {
            fg
        };
        let mut right = rect.right() - 8.0;
        if let Some(n) = item.count {
            let col = if item.selected {
                accent()
            } else {
                v.weak_text_color()
            };
            let g = p.layout_no_wrap(fmt_count(n), FontId::monospace(11.0), col);
            let gx = right - g.size().x;
            p.galley(pos2(gx, cy - g.size().y / 2.0), g, col);
            right = gx - 8.0;
        }
        if let Some(k) = item.kbd {
            let col = if item.selected {
                sel_fg
            } else {
                v.text_color()
            };
            let g = p.layout_no_wrap(k.to_string(), FontId::monospace(10.5), col);
            let r = Rect::from_center_size(pos2(right - 8.0, cy), vec2(16.0, 16.0));
            p.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0_f32, col.gamma_multiply(0.6)),
                egui::StrokeKind::Inside,
            );
            p.galley(r.center() - g.size() / 2.0, g, col);
            right = r.left() - 6.0;
        }
        let g = elide(
            ui,
            item.label,
            FontId::proportional(14.0),
            text_color,
            right - x,
        );
        let w = g.size().x;
        ui.painter()
            .galley(pos2(x, cy - g.size().y / 2.0), g, text_color);
        if item.excluded {
            // Durchgestrichen + rote Markierung am Rand
            ui.painter().line_segment(
                [pos2(x - 2.0, cy), pos2(x + w + 2.0, cy)],
                Stroke::new(1.5_f32, v.error_fg_color),
            );
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min, vec2(4.0, rect.height())),
                0.0,
                v.error_fg_color,
            );
        }
    }
    resp
}

/// Kantiger „Chip“ (Kategorie, aktiver Filter, Vorschlag).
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
            .corner_radius(CornerRadius::ZERO)
            .min_size(vec2(0.0, 24.0)),
    )
}

/// Label-Paar im Stil „[■ # | Natur 12]“: dunkles Kennfeld + helles Wertfeld.
/// `selected` färbt das Wertfeld gelb.
pub fn tag_chip(ui: &mut Ui, name: &str, suffix: Option<&str>, selected: bool) -> Response {
    let v = ui.visuals().clone();
    let font = FontId::proportional(13.0);
    let mono = FontId::monospace(11.0);
    let value_fg = if selected {
        on_accent()
    } else {
        v.text_color()
    };
    let g_name = ui
        .painter()
        .layout_no_wrap(name.to_string(), font, value_fg);
    let g_suf = suffix.map(|s| {
        ui.painter().layout_no_wrap(
            s.to_string(),
            mono.clone(),
            if selected {
                on_accent()
            } else {
                v.weak_text_color()
            },
        )
    });
    let g_hash = ui.painter().layout_no_wrap("#".into(), mono, accent());
    let key_w = 18.0;
    let val_w = g_name.size().x + g_suf.as_ref().map_or(0.0, |g| g.size().x + 6.0) + 14.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(key_w + val_w, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let key = Rect::from_min_size(rect.min, vec2(key_w, rect.height()));
        let val = Rect::from_min_max(pos2(key.right(), rect.top()), rect.max);
        p.rect_filled(
            key,
            0.0,
            if v.dark_mode {
                Color32::from_rgb(8, 8, 9)
            } else {
                INK
            },
        );
        p.galley(key.center() - g_hash.size() / 2.0, g_hash, accent());
        let fill = if selected {
            accent()
        } else if resp.hovered() {
            v.widgets.hovered.weak_bg_fill
        } else {
            v.widgets.inactive.weak_bg_fill
        };
        p.rect_filled(val, 0.0, fill);
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(
                1.0_f32,
                if resp.hovered() {
                    v.strong_text_color()
                } else {
                    line(&v)
                },
            ),
            egui::StrokeKind::Inside,
        );
        let nx = val.left() + 7.0;
        let nw = g_name.size().x;
        p.galley(
            pos2(nx, val.center().y - g_name.size().y / 2.0),
            g_name,
            value_fg,
        );
        if let Some(g) = g_suf {
            p.galley(
                pos2(nx + nw + 6.0, val.center().y - g.size().y / 2.0),
                g,
                value_fg,
            );
        }
    }
    resp
}

/// Hauptaktion: gelber Knopf mit schwarzer Schrift.
pub fn primary_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).color(on_accent()).strong())
        .fill(accent())
        .stroke(Stroke::new(1.0_f32, INK))
        .corner_radius(CornerRadius::ZERO)
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

const TOAST_TIME: f32 = 4.0;

/// Meldungen unten rechts: Tintenblock mit gelber (bzw. roter) Kante.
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
            ui.set_max_width(440.0);
            let n = toasts.len();
            for t in toasts.iter().skip(n.saturating_sub(4)) {
                let age = t.at.elapsed().as_secs_f32();
                let alpha =
                    ((TOAST_TIME - age) / 0.4).clamp(0.0, 1.0) * (age / 0.15).clamp(0.0, 1.0);
                let edge = if t.error {
                    Color32::from_rgb(255, 70, 70)
                } else {
                    accent()
                };
                let resp = egui::Frame::default()
                    .fill(INK)
                    .inner_margin(Margin {
                        left: 16,
                        right: 14,
                        top: 9,
                        bottom: 9,
                    })
                    .shadow(Shadow {
                        offset: [4, 4],
                        blur: 0,
                        spread: 0,
                        color: Color32::from_black_alpha(60),
                    })
                    .multiply_with_opacity(alpha)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(if t.error { "FEHLER" } else { "OK" })
                                    .monospace()
                                    .size(10.5)
                                    .color(edge.gamma_multiply(alpha)),
                            );
                            ui.label(
                                RichText::new(&t.text)
                                    .color(Color32::from_gray(235).gamma_multiply(alpha)),
                            );
                        });
                    })
                    .response;
                ui.painter().rect_filled(
                    Rect::from_min_size(resp.rect.min, vec2(4.0, resp.rect.height())),
                    0.0,
                    edge.gamma_multiply(alpha),
                );
                ui.add_space(6.0);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_roundtrip() {
        let c = Color32::from_rgb(30, 120, 255);
        assert_eq!(parse_hex(&accent_hex(c)), Some(c));
        assert_eq!(parse_hex("#ffe400"), Some(YELLOW));
        assert_eq!(parse_hex("xyz"), None);
        set_accent(c);
        assert_eq!(accent(), c);
        // Blau ist dunkel genug für weiße Schrift, Gelb braucht schwarze
        assert_eq!(on_accent(), Color32::WHITE);
        set_accent(YELLOW);
        assert_eq!(on_accent(), INK);
    }
}
