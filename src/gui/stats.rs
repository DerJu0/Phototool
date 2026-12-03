//! Statistik-Fenster (⚙ → Statistiken): Kennzahlen und Diagramme zur Bibliothek.

use super::theme::{self, section};
use super::*;
use eframe::egui::{pos2, vec2, Align2, FontId, Rect, RichText, Sense, Stroke};
use phototool::db::DetailedStats;
use phototool::util::human_bytes;

pub struct StatsWindow {
    pub s: DetailedStats,
}

impl StatsWindow {
    pub fn new(s: DetailedStats) -> Self {
        Self { s }
    }
}

fn pct(part: u64, total: u64) -> String {
    if total == 0 {
        "–".into()
    } else {
        format!("{:.0} %", part as f64 * 100.0 / total as f64)
    }
}

/// Kennzahl-Kachel.
fn kpi(ui: &mut egui::Ui, label: &str, value: String, sub: Option<String>) {
    let v = ui.visuals().clone();
    egui::Frame::default()
        .fill(v.extreme_bg_color)
        .stroke(Stroke::new(1.0_f32, theme::line(&v)))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(138.0);
            ui.set_height(58.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(
                    RichText::new(label.to_uppercase())
                        .monospace()
                        .size(9.5)
                        .weak(),
                );
                ui.label(
                    RichText::new(value)
                        .size(20.0)
                        .strong()
                        .color(v.strong_text_color()),
                );
                if let Some(s) = sub {
                    ui.add(
                        egui::Label::new(RichText::new(s).monospace().size(9.0).weak()).truncate(),
                    );
                }
            });
        });
}

/// Waagerechte Balken: Beschriftung, Balken, Wert.
fn bars(ui: &mut egui::Ui, items: &[(String, u64)]) {
    let max = items.iter().map(|x| x.1).max().unwrap_or(1).max(1);
    let v = ui.visuals().clone();
    for (label, n) in items {
        let (r, resp) = ui.allocate_exact_size(
            vec2(ui.available_width().min(ui.max_rect().width()), 18.0),
            Sense::hover(),
        );
        let p = ui.painter();
        let lw = (r.width() * 0.38).min(170.0);
        let g = theme::elide(
            ui,
            label,
            FontId::proportional(12.0),
            v.text_color(),
            lw - 6.0,
        );
        p.galley(
            pos2(r.left(), r.center().y - g.size().y / 2.0),
            g,
            v.text_color(),
        );
        let bw = r.width() - lw - 64.0;
        let bar = Rect::from_min_size(
            pos2(r.left() + lw, r.top() + 3.0),
            vec2(bw.max(10.0) * (*n as f32 / max as f32), 12.0),
        );
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(bw.max(10.0), 12.0)),
            0.0,
            theme::line(&v).gamma_multiply(0.4),
        );
        p.rect_filled(bar, 0.0, theme::accent());
        p.text(
            r.right_center(),
            Align2::RIGHT_CENTER,
            fmt_count(*n),
            FontId::monospace(10.5),
            v.weak_text_color(),
        );
        resp.on_hover_text(format!("{label}: {}", fmt_count(*n)));
    }
}

/// Säulendiagramm mit Beschriftung unter jeder Säule.
fn columns(ui: &mut egui::Ui, labels: &[String], values: &[u64], height: f32) {
    let max = values.iter().copied().max().unwrap_or(1).max(1);
    let v = ui.visuals().clone();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height + 16.0), Sense::hover());
    let p = ui.painter();
    let n = values.len().max(1) as f32;
    let w = r.width() / n;
    p.line_segment(
        [
            pos2(r.left(), r.top() + height),
            pos2(r.right(), r.top() + height),
        ],
        Stroke::new(1.0_f32, theme::line(&v)),
    );
    let hover = ui.input(|i| i.pointer.hover_pos());
    for (i, val) in values.iter().enumerate() {
        let h = height * (*val as f32 / max as f32);
        let col = Rect::from_min_max(
            pos2(r.left() + i as f32 * w + w * 0.15, r.top() + height - h),
            pos2(r.left() + (i as f32 + 1.0) * w - w * 0.15, r.top() + height),
        );
        let hovered = hover.is_some_and(|hp| {
            hp.x >= col.left() && hp.x <= col.right() && hp.y >= r.top() && hp.y <= r.bottom()
        });
        p.rect_filled(
            col,
            0.0,
            if hovered {
                v.strong_text_color()
            } else {
                theme::accent()
            },
        );
        if let Some(l) = labels.get(i) {
            p.text(
                pos2(col.center().x, r.top() + height + 8.0),
                Align2::CENTER_CENTER,
                l,
                FontId::monospace(9.0),
                v.weak_text_color(),
            );
        }
        if hovered {
            p.text(
                pos2(col.center().x, col.top() - 8.0),
                Align2::CENTER_CENTER,
                fmt_count(*val),
                FontId::monospace(10.0),
                v.strong_text_color(),
            );
        }
    }
}

impl App {
    pub(super) fn stats_window(&mut self, ctx: &egui::Context) {
        let Some(sw) = &self.stats_window else { return };
        let s = sw.s.clone();
        let mut open = true;
        let mut reload = false;
        let screen = ctx.screen_rect();
        let width = (screen.width() * 0.8).clamp(560.0, 900.0);
        // Eigenes Fenster mit fester Größe (ein egui::Window wächst mit breitem Inhalt mit)
        let height = (screen.height() * 0.82).max(300.0);
        let rect = Rect::from_center_size(screen.center(), vec2(width, height));
        // Abgedunkelter Hintergrund; Klick daneben schließt
        let bg = egui::Area::new(egui::Id::new("stats_bg"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(r, 0.0, egui::Color32::from_black_alpha(110));
                resp.clicked()
            });
        if bg.inner {
            open = false;
        }
        egui::Area::new(egui::Id::new("stats_window"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                let v = ui.visuals().clone();
                egui::Frame::window(ui.style())
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        let inner_w = width - 28.0;
                        ui.set_width(inner_w);
                        ui.set_height(height - 28.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("📊 STATISTIK")
                                    .size(18.0)
                                    .strong()
                                    .color(v.strong_text_color()),
                            );
                            ui.label(RichText::new("// BIBLIOTHEK").monospace().size(10.5).weak());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("✖").on_hover_text("Schließen (Esc)").clicked()
                                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                                    {
                                        open = false;
                                    }
                                    if ui.button("🔄 Aktualisieren").clicked() {
                                        reload = true;
                                    }
                                },
                            );
                        });
                        ui.separator();
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_max_width(inner_w - 12.0);
                                {
                                    let span = match (&s.first_date, &s.last_date) {
                                        (Some(a), Some(b)) => format!(
                                            "{}–{}",
                                            &a[..4.min(a.len())],
                                            &b[..4.min(b.len())]
                                        ),
                                        _ => "–".into(),
                                    };
                                    let rated: u64 = s.rating_counts[1..].iter().sum();
                                    let tiles: Vec<(&str, String, Option<String>)> = vec![
                                        ("Fotos", fmt_count(s.photos), None),
                                        (
                                            "Speicher",
                                            human_bytes(s.bytes),
                                            Some(format!(
                                                "Ø {}",
                                                human_bytes(s.bytes / s.photos.max(1))
                                            )),
                                        ),
                                        (
                                            "Zeitraum",
                                            span,
                                            s.busiest_day
                                                .as_ref()
                                                .map(|(d, n)| format!("Rekord: {d} ({n})")),
                                        ),
                                        (
                                            "Mit EXIF-Datum",
                                            pct(s.with_exif_date, s.photos),
                                            Some(fmt_count(s.with_exif_date)),
                                        ),
                                        (
                                            "Mit Standort",
                                            pct(s.with_gps, s.photos),
                                            Some(fmt_count(s.with_gps)),
                                        ),
                                        (
                                            "Mit Kamera",
                                            pct(s.with_camera, s.photos),
                                            Some(fmt_count(s.with_camera)),
                                        ),
                                        (
                                            "Kategorisiert",
                                            pct(s.categorized, s.photos),
                                            Some(fmt_count(s.categorized)),
                                        ),
                                        (
                                            "Mit Unterkat.",
                                            pct(s.tagged, s.photos),
                                            Some(fmt_count(s.tagged)),
                                        ),
                                        ("Bewertet", pct(rated, s.photos), Some(fmt_count(rated))),
                                    ];
                                    // Kacheln selbst auf Zeilen verteilen (Frames brechen nicht automatisch um)
                                    let per_row =
                                        ((ui.available_width() + 8.0) / 168.0).floor().max(1.0)
                                            as usize;
                                    for row in tiles.chunks(per_row) {
                                        ui.horizontal(|ui| {
                                            for (label, value, sub) in row {
                                                kpi(ui, label, value.clone(), sub.clone());
                                            }
                                        });
                                    }
                                }

                                ui.columns(2, |cols| {
                                    let ui = &mut cols[0];
                                    section(ui, "Fotos pro Jahr");
                                    let mut years = s.years.clone();
                                    years.sort();
                                    let labels: Vec<String> = years
                                        .iter()
                                        .map(|(y, _)| format!("{:02}", y % 100))
                                        .collect();
                                    let values: Vec<u64> = years.iter().map(|(_, n)| *n).collect();
                                    columns(ui, &labels, &values, 90.0);
                                    section(ui, "Monat");
                                    let m: Vec<String> = [
                                        "J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D",
                                    ]
                                    .iter()
                                    .map(|s| s.to_string())
                                    .collect();
                                    columns(ui, &m, &s.months, 70.0);
                                    section(ui, "Wochentag (EXIF)");
                                    let w: Vec<String> = ["MO", "DI", "MI", "DO", "FR", "SA", "SO"]
                                        .iter()
                                        .map(|s| s.to_string())
                                        .collect();
                                    columns(ui, &w, &s.weekdays, 60.0);
                                    section(ui, "Tageszeit (EXIF)");
                                    let h: Vec<String> = (0..24)
                                        .map(|h| {
                                            if h % 3 == 0 {
                                                h.to_string()
                                            } else {
                                                String::new()
                                            }
                                        })
                                        .collect();
                                    columns(ui, &h, &s.hours, 60.0);
                                    section(ui, "Bewertung");
                                    let stars: Vec<(String, u64)> = (0..=5)
                                        .rev()
                                        .map(|i| {
                                            (
                                                if i == 0 {
                                                    "ohne".to_string()
                                                } else {
                                                    format!("{} Sterne", i)
                                                },
                                                s.rating_counts[i],
                                            )
                                        })
                                        .collect();
                                    bars(ui, &stars);

                                    let ui = &mut cols[1];
                                    section(ui, "Kameras");
                                    if s.cameras.is_empty() {
                                        ui.label(RichText::new("Keine Kameradaten").weak());
                                    }
                                    bars(ui, &s.cameras);
                                    section(ui, "Objektive");
                                    if s.lenses.is_empty() {
                                        ui.label(RichText::new("Keine Objektivdaten").weak());
                                    }
                                    bars(ui, &s.lenses);
                                    section(ui, "Dateitypen");
                                    let ext: Vec<(String, u64)> = s
                                        .extensions
                                        .iter()
                                        .take(8)
                                        .map(|(e, n, b)| {
                                            (format!(".{e} · {}", human_bytes(*b)), *n)
                                        })
                                        .collect();
                                    bars(ui, &ext);
                                    section(ui, "Farbmarken");
                                    let labels: Vec<(String, u64)> = (0..=5u8)
                                        .map(|l| {
                                            let name = phototool::db::LABELS
                                                .iter()
                                                .find(|x| x.0 == l)
                                                .map(|x| x.1)
                                                .unwrap_or("keine");
                                            (name.to_string(), s.label_counts[l as usize])
                                        })
                                        .collect();
                                    bars(ui, &labels);
                                    section(ui, "Größte Ordner");
                                    let folders: Vec<(String, u64)> = s
                                        .folders
                                        .iter()
                                        .map(|(d, n, b)| {
                                            let short = std::path::Path::new(d)
                                                .file_name()
                                                .map(|f| f.to_string_lossy().to_string())
                                                .unwrap_or(d.clone());
                                            (format!("{short} · {}", human_bytes(*b)), *n)
                                        })
                                        .collect();
                                    bars(ui, &folders);
                                });
                                ui.add_space(8.0);
                            });
                    });
            });
        if !open {
            self.stats_window = None;
        } else if reload {
            self.deferred.push(Action::OpenStats);
        }
    }
}
