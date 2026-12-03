//! Vergleichsansicht: 2–4 Fotos nebeneinander in großer Vorschau, um das beste
//! aus einer Serie auszuwählen. Der Fokus (←/→ oder Klick) bestimmt, worauf
//! Sterne (Strg+Zahl), Farben (Alt+Zahl), Kategorien und Tags wirken.

use super::theme::{self, cat_color};
use super::*;
use eframe::egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke};
use phototool::util::human_bytes;

const COMPARE_PREVIEW: u32 = 1800;

pub struct Compare {
    pub ids: Vec<i64>,
    pub focus: usize,
    pub tex: HashMap<i64, egui::TextureHandle>,
}

impl App {
    pub(super) fn open_compare(&mut self) {
        let targets = self.targets();
        if targets.len() < 2 {
            self.notify_err("Für den Vergleich 2–4 Fotos auswählen (Umschalt/Strg + Klick)");
            return;
        }
        if targets.len() > 4 {
            self.notify("Es werden die ersten 4 ausgewählten Fotos verglichen");
        }
        let ids: Vec<i64> = targets.iter().take(4).copied().collect();
        self.request_compare_previews(&ids);
        self.preview = None;
        self.compare = Some(Compare {
            ids,
            focus: 0,
            tex: HashMap::new(),
        });
        self.sel_gen += 1;
    }

    fn request_compare_previews(&mut self, ids: &[i64]) {
        self.ensure_meta(ids);
        let jobs = ids
            .iter()
            .filter_map(|id| self.meta.get(id))
            .map(|m| Job {
                id: m.id,
                path: m.path.clone(),
                size: m.size,
                mtime: m.mtime,
                kind: JobKind::Preview(COMPARE_PREVIEW),
            })
            .collect();
        self.loader.request_previews(jobs);
    }

    pub(super) fn compare_view(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(cmp) = &self.compare else { return };
        let ids = cmp.ids.clone();
        let focus = cmp.focus;
        self.ensure_meta(&ids);
        let v = ui.visuals().clone();

        let mut close = false;
        ui.horizontal(|ui| {
            if ui
                .add(theme::primary_button("⬅ ZURÜCK"))
                .on_hover_text("Esc")
                .clicked()
            {
                close = true;
            }
            ui.label(
                RichText::new(format!("VERGLEICH // {} FOTOS", ids.len()))
                    .monospace()
                    .strong(),
            );
            ui.separator();
            ui.label(
                RichText::new("←/→ FOKUS · STRG+1–5 STERNE · ALT+1–5 FARBE · 1–9 KATEGORIE")
                    .monospace()
                    .size(10.5)
                    .weak(),
            );
        });
        ui.add_space(8.0);

        let area = ui.available_rect_before_wrap();
        let n = ids.len();
        let (cols, rows) = if n == 4 { (2, 2) } else { (n, 1) };
        let gap = 10.0;
        let cw = (area.width() - gap * (cols as f32 - 1.0)) / cols as f32;
        let chh = (area.height() - gap * (rows as f32 - 1.0)) / rows as f32;
        let mut new_focus = None;
        let mut remove = None;
        for (i, id) in ids.iter().enumerate() {
            let (cx, cy) = ((i % cols) as f32, (i / cols) as f32);
            let panel = Rect::from_min_size(
                pos2(area.left() + cx * (cw + gap), area.top() + cy * (chh + gap)),
                vec2(cw, chh),
            );
            let resp = ui.interact(panel, ui.id().with(("cmp", id)), Sense::click());
            if resp.clicked() {
                new_focus = Some(i);
            }
            let p = ui.painter_at(panel);
            p.rect_filled(panel, 0.0, theme::tile(&v));
            let meta = self.meta.get(id).cloned();

            // Kopfzeile
            let head = Rect::from_min_size(panel.min, vec2(panel.width(), 26.0));
            let focused = i == focus;
            p.rect_filled(
                head,
                0.0,
                if focused { theme::accent() } else { theme::INK },
            );
            let fg = if focused {
                theme::on_accent()
            } else {
                Color32::WHITE
            };
            p.text(
                head.left_center() + vec2(8.0, 0.0),
                Align2::LEFT_CENTER,
                format!("{:02}", i + 1),
                FontId::monospace(11.0),
                fg,
            );
            if let Some(m) = &meta {
                let g = theme::elide(
                    ui,
                    &m.name,
                    FontId::monospace(11.0),
                    fg,
                    head.width() - 80.0,
                );
                p.galley(head.left_center() + vec2(34.0, -g.size().y / 2.0), g, fg);
            }
            // Entfernen-Knopf
            let x = Rect::from_center_size(head.right_center() - vec2(14.0, 0.0), vec2(22.0, 20.0));
            let xr = ui.interact(x, ui.id().with(("cmpx", id)), Sense::click());
            p.text(
                x.center(),
                Align2::CENTER_CENTER,
                "✖",
                FontId::proportional(12.0),
                if xr.hovered() { theme::accent() } else { fg },
            );
            if xr.on_hover_text("Aus dem Vergleich nehmen").clicked() {
                remove = Some(i);
            }

            // Fußzeile mit Kennzahlen
            let foot = Rect::from_min_max(pos2(panel.left(), panel.bottom() - 46.0), panel.max);
            p.rect_filled(foot, 0.0, v.panel_fill);
            if let Some(m) = &meta {
                let mut info = Vec::new();
                if let (Some(w), Some(h)) = (m.width, m.height) {
                    info.push(format!("{w}×{h}"));
                }
                info.push(human_bytes(m.size));
                info.push(m.date.clone());
                if let Some(c) = &m.camera {
                    info.push(c.clone());
                }
                let g = theme::elide(
                    ui,
                    &info.join("  ·  "),
                    FontId::monospace(10.5),
                    v.text_color(),
                    foot.width() - 16.0,
                );
                p.galley(foot.left_top() + vec2(8.0, 6.0), g, v.text_color());
                theme::stars(
                    &p,
                    foot.left_top() + vec2(8.0, 32.0),
                    6.5,
                    m.rating,
                    theme::accent(),
                    theme::line(&v),
                );
                if m.label > 0 {
                    p.rect_filled(
                        Rect::from_min_size(foot.left_top() + vec2(90.0, 26.0), vec2(14.0, 12.0)),
                        0.0,
                        theme::label_color(m.label),
                    );
                }
                let mut x = foot.left() + 112.0;
                for cid in &m.categories {
                    p.rect_filled(
                        Rect::from_min_size(pos2(x, foot.top() + 27.0), vec2(10.0, 10.0)),
                        0.0,
                        cat_color(*cid),
                    );
                    x += 14.0;
                }
            }

            // Bild
            let img_area = Rect::from_min_max(
                pos2(panel.left() + 6.0, head.bottom() + 6.0),
                pos2(panel.right() - 6.0, foot.top() - 6.0),
            );
            let tex = self
                .compare
                .as_ref()
                .and_then(|c| c.tex.get(id))
                .or_else(|| self.textures.get(id).map(|(t, _)| t));
            if let Some(t) = tex {
                let ts = t.size_vec2();
                let s = (img_area.width() / ts.x).min(img_area.height() / ts.y);
                let r = Rect::from_center_size(img_area.center(), ts * s);
                egui::Image::new((t.id(), r.size())).paint_at(ui, r);
            } else {
                theme::hatch(&p, img_area, theme::line(&v), 10.0);
            }
            let border = if focused {
                Stroke::new(3.0_f32, theme::accent())
            } else {
                Stroke::new(1.0_f32, theme::line(&v))
            };
            ui.painter()
                .rect_stroke(panel, 0.0, border, egui::StrokeKind::Inside);
            if focused {
                theme::corner_brackets(
                    ui.painter(),
                    panel.expand(4.0),
                    18.0,
                    Stroke::new(2.0_f32, v.strong_text_color()),
                );
            }
        }
        if let Some(f) = new_focus {
            if let Some(c) = &mut self.compare {
                c.focus = f;
            }
            self.sel_gen += 1;
        }
        if let Some(i) = remove {
            if let Some(c) = &mut self.compare {
                c.ids.remove(i);
                c.focus = c.focus.min(c.ids.len().saturating_sub(1));
                if c.ids.len() < 2 {
                    close = true;
                }
            }
            self.sel_gen += 1;
        }
        if close {
            self.compare = None;
            self.sel_gen += 1;
        }
        let _ = actions;
    }
}
