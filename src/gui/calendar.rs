//! Monatskalender in der Seitenleiste: Tage mit Fotos sind gelb hinterlegt
//! (je mehr Fotos, desto kräftiger). Klick filtert auf den Tag, Umschalt+Klick
//! auf einen Zeitraum, Klick auf den Monatsnamen auf den ganzen Monat.

use super::theme::{self, section};
use super::{date_range_of, Action, App};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke};
use phototool::search::{days_in_month, next_month, weekday, ymd_de, ymd_key, Ymd};
use phototool::util::{civil_from_days, fmt_count};

const MONTHS: [&str; 12] = [
    "JANUAR",
    "FEBRUAR",
    "MÄRZ",
    "APRIL",
    "MAI",
    "JUNI",
    "JULI",
    "AUGUST",
    "SEPTEMBER",
    "OKTOBER",
    "NOVEMBER",
    "DEZEMBER",
];
const WEEKDAYS: [&str; 7] = ["MO", "DI", "MI", "DO", "FR", "SA", "SO"];

fn today() -> Ymd {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    (y as i32, m, d)
}

fn prev_month(y: i32, m: u32) -> (i32, u32) {
    if m == 1 {
        (y - 1, 12)
    } else {
        (y, m - 1)
    }
}

fn ym_of(key: &str) -> Option<(i32, u32)> {
    Some((key.get(0..4)?.parse().ok()?, key.get(5..7)?.parse().ok()?))
}

impl App {
    pub(super) fn side_calendar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.day_counts.is_empty() {
            return;
        }
        section(ui, "Kalender");
        let (y, m) = self.cal_month.unwrap_or_else(|| {
            self.day_counts
                .keys()
                .next_back()
                .and_then(|k| ym_of(k))
                .unwrap_or((2024, 1))
        });
        let active = date_range_of(&self.filter);
        let first: Ymd = (y, m, 1);
        let month_start = ymd_key(first);
        let month_end = ymd_key(next_month(first));
        let month_days: Vec<(&String, &u64)> = self
            .day_counts
            .range(month_start.clone()..month_end.clone())
            .collect();
        let max = month_days
            .iter()
            .map(|(_, n)| **n)
            .max()
            .unwrap_or(1)
            .max(1);
        let total: u64 = month_days.iter().map(|(_, n)| **n).sum();

        // ---- Kopf: Navigation + Monatsname
        let mut new_month = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().button_padding = vec2(3.0, 1.0);
            // Feste Breiten, damit die Seitenleiste nicht von Frame zu Frame wächst
            let full = ui.available_width();
            let bw = 22.0;
            let bh = 22.0;
            // Direkt in die Zeile (ohne Unter-Gruppe) und alle gleich hoch – sonst
            // werden die Knöpfe unterschiedlich vertikal ausgerichtet.
            let nav = |ui: &mut egui::Ui, enabled: bool, t: &str| {
                ui.add_enabled(enabled, egui::Button::new(t).min_size(vec2(bw, bh)))
            };
            let prev_used = self
                .day_counts
                .range(..month_start.clone())
                .next_back()
                .and_then(|(k, _)| ym_of(k));
            let next_used = self
                .day_counts
                .range(month_end.clone()..)
                .next()
                .and_then(|(k, _)| ym_of(k));
            if nav(ui, prev_used.is_some(), "«")
                .on_hover_text("Vorheriger Monat mit Fotos")
                .clicked()
            {
                new_month = prev_used;
            }
            if nav(ui, true, "‹")
                .on_hover_text("Vorheriger Monat")
                .clicked()
            {
                new_month = Some(prev_month(y, m));
            }
            let title = format!("{} {y}", MONTHS[m as usize - 1]);
            let w = (full - 4.0 * bw - 4.0 * 2.0 - 1.0).max(40.0);
            let (r, resp) = ui.allocate_exact_size(vec2(w, bh), Sense::click());
            let v = ui.visuals();
            let month_active =
                active.is_some_and(|a| a.start == first && a.end == next_month(first));
            if month_active {
                let (bg, _) = theme::selected_colors(v);
                ui.painter().rect_filled(r, 0.0, bg);
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(r, 0.0, v.widgets.hovered.weak_bg_fill);
            }
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                &title,
                FontId::monospace(11.5),
                if month_active {
                    theme::accent()
                } else {
                    v.strong_text_color()
                },
            );
            if resp.on_hover_text("Ganzen Monat anzeigen").clicked() && total > 0 {
                actions.push(Action::SetDate(if month_active {
                    None
                } else {
                    Some(format!("{m:02}.{y}"))
                }));
            }
            if nav(ui, true, "›").on_hover_text("Nächster Monat").clicked() {
                let (ny, nm, _) = next_month(first);
                new_month = Some((ny, nm));
            }
            if nav(ui, next_used.is_some(), "»")
                .on_hover_text("Nächster Monat mit Fotos")
                .clicked()
            {
                new_month = next_used;
            }
        });
        if let Some(nm) = new_month {
            self.cal_month = Some(nm);
        }

        // ---- Raster: Wochentage + Tage
        let v = ui.visuals().clone();
        let cw = (ui.available_width() / 7.0).floor();
        let ch = 24.0;
        let lead = weekday(first) as usize;
        let dim = days_in_month(y, m) as usize;
        let rows = (lead + dim).div_ceil(7);
        let (grid, _) =
            ui.allocate_exact_size(vec2(cw * 7.0, 16.0 + ch * rows as f32), Sense::hover());
        let p = ui.painter().clone();
        for (i, wd) in WEEKDAYS.iter().enumerate() {
            let c = pos2(grid.left() + cw * (i as f32 + 0.5), grid.top() + 7.0);
            let col = if i >= 5 {
                v.weak_text_color().gamma_multiply(0.7)
            } else {
                v.weak_text_color()
            };
            p.text(c, Align2::CENTER_CENTER, *wd, FontId::monospace(9.5), col);
        }
        let today = today();
        let shift = ui.input(|i| i.modifiers.shift);
        for d in 1..=dim {
            let slot = lead + d - 1;
            let (row, col) = (slot / 7, slot % 7);
            let r = Rect::from_min_size(
                pos2(
                    grid.left() + cw * col as f32,
                    grid.top() + 16.0 + ch * row as f32,
                ),
                vec2(cw, ch),
            )
            .shrink(1.0);
            let day: Ymd = (y, m, d as u32);
            let count = self.day_counts.get(&ymd_key(day)).copied().unwrap_or(0);
            let in_active = active.is_some_and(|a| day >= a.start && day < a.end);
            let resp = ui.interact(r, ui.id().with(("cal", y, m, d)), Sense::click());

            let (fill, fg) = if in_active {
                let (bg, _) = theme::selected_colors(&v);
                (bg, theme::accent())
            } else if count > 0 {
                // Intensität logarithmisch: auch Tage mit wenigen Fotos bleiben gut sichtbar
                let t = ((count as f32).ln_1p() / (max as f32).ln_1p()).clamp(0.0, 1.0);
                (
                    theme::accent().gamma_multiply(0.35 + 0.65 * t),
                    theme::on_accent(),
                )
            } else {
                (
                    Color32::TRANSPARENT,
                    if col >= 5 {
                        v.weak_text_color().gamma_multiply(0.6)
                    } else {
                        v.weak_text_color()
                    },
                )
            };
            p.rect_filled(r, 0.0, fill);
            if count > 0 && !in_active {
                // kleine Mengenleiste am unteren Rand
                let t = ((count as f32).ln_1p() / (max as f32).ln_1p()).clamp(0.15, 1.0);
                p.rect_filled(
                    Rect::from_min_size(pos2(r.left(), r.bottom() - 2.0), vec2(r.width() * t, 2.0)),
                    0.0,
                    theme::INK,
                );
            }
            if day == today {
                p.rect_stroke(
                    r,
                    0.0,
                    Stroke::new(1.5_f32, v.strong_text_color()),
                    egui::StrokeKind::Inside,
                );
            }
            if resp.hovered() {
                p.rect_stroke(
                    r,
                    0.0,
                    Stroke::new(1.0_f32, v.strong_text_color()),
                    egui::StrokeKind::Inside,
                );
            }
            let font = if count > 0 {
                FontId::monospace(11.5)
            } else {
                FontId::monospace(10.5)
            };
            p.text(r.center(), Align2::CENTER_CENTER, d.to_string(), font, fg);

            let tip = if count > 0 {
                format!(
                    "{} · {} {}",
                    ymd_de(day),
                    fmt_count(count),
                    if count == 1 { "Foto" } else { "Fotos" }
                )
            } else {
                format!("{} · keine Fotos", ymd_de(day))
            };
            let clicked = resp.clicked();
            resp.on_hover_text(format!(
                "{tip}\nKlick: diesen Tag · Umschalt+Klick: Zeitraum"
            ));
            if clicked {
                let value = match active {
                    // Umschalt: Zeitraum vom bisherigen Datum bis hierher
                    Some(a) if shift => {
                        let (from, to) = if day < a.start {
                            (day, a.start)
                        } else {
                            (a.start, day)
                        };
                        let to_incl = if day < a.start {
                            // a.end ist exklusiv → letzter Tag des bisherigen Bereichs
                            last_day_before(a.end)
                        } else {
                            to
                        };
                        Some(format!("{}..{}", ymd_de(from), ymd_de(to_incl)))
                    }
                    Some(a) if a.start == day && a.end == phototool::search::next_day(day) => None,
                    _ => Some(ymd_de(day)),
                };
                actions.push(Action::SetDate(value));
            }
        }

        // ---- Fuß: Monatssumme + Filter aufheben
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} FOTOS · {} TAGE",
                    fmt_count(total),
                    month_days.len()
                ))
                .monospace()
                .size(10.0)
                .weak(),
            );
            if active.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .link(RichText::new("[ DATUM ✖ ]").monospace().size(10.0))
                        .clicked()
                    {
                        actions.push(Action::SetDate(None));
                    }
                });
            }
        });
    }
}

/// Letzter Tag vor einem (exklusiven) Enddatum.
fn last_day_before((y, m, d): Ymd) -> Ymd {
    if d > 1 {
        (y, m, d - 1)
    } else {
        let (py, pm) = prev_month(y, m);
        (py, pm, days_in_month(py, pm))
    }
}
