//! Rechtsklick-Menü einer Kachel und die Aktionsleiste für Mehrfachauswahl.

use super::theme::cat_color;
use super::*;
use eframe::egui::{Color32, CornerRadius, Margin, RichText, Stroke};
use phototool::util::human_bytes;

/// Symbol für „alle“, „einige“ oder „keine“ der ausgewählten Fotos.
fn mark(have: usize, n: usize) -> &'static str {
    if n > 0 && have == n {
        "☑"
    } else if have > 0 {
        "◩"
    } else {
        "☐"
    }
}

impl App {
    /// Kontextmenü: Infos zum Foto (bzw. zur Auswahl) und passende Aktionen.
    pub(super) fn photo_menu(&mut self, ui: &mut egui::Ui, idx: usize) {
        ui.set_min_width(290.0);
        let targets = self.targets();
        let n = targets.len();
        let inspect = n <= INSPECT_LIMIT;
        if inspect {
            self.ensure_meta(&targets);
        }
        let metas: Vec<Photo> = if inspect {
            targets
                .iter()
                .filter_map(|id| self.meta.get(id).cloned())
                .collect()
        } else {
            Vec::new()
        };

        // ---- Info-Kopf
        if n == 1 {
            if let Some(m) = metas.first() {
                ui.horizontal(|ui| {
                    if let Some((t, _)) = self.textures.get(&m.id) {
                        let s = t.size_vec2();
                        let k = 56.0 / s.x.max(s.y);
                        ui.add(egui::Image::new((t.id(), s * k)));
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&m.name).strong());
                        let mut line = super::props::type_label(&m.name);
                        line.push_str(&format!(" · {}", human_bytes(m.size)));
                        ui.label(RichText::new(line).weak().size(12.0));
                        if let (Some(w), Some(h)) = (m.width, m.height) {
                            ui.label(RichText::new(format!("{w} × {h} px")).weak().size(12.0));
                        }
                    });
                });
                egui::Grid::new("ctx_info")
                    .num_columns(2)
                    .spacing([10.0, 2.0])
                    .show(ui, |ui| {
                        let mut row = |k: &str, v: String| {
                            ui.label(RichText::new(k).weak().size(12.0));
                            ui.label(RichText::new(v).size(12.0));
                            ui.end_row();
                        };
                        row(
                            "Aufgenommen",
                            format!("{}{}", m.date, if m.date_exif { "" } else { " (Datei)" }),
                        );
                        if let Some(c) = &m.camera {
                            row("Kamera", c.clone());
                        }
                        if let Some(l) = &m.lens {
                            row("Objektiv", l.clone());
                        }
                        if let Some((lat, lon)) = m.gps {
                            row("Standort", format!("{lat:.4}, {lon:.4}"));
                        }
                        row("Ordner", m.dir.clone());
                    });
            }
        } else {
            ui.label(RichText::new(format!("{} Fotos ausgewählt", fmt_count(n as u64))).strong());
            if inspect && !metas.is_empty() {
                let bytes: u64 = metas.iter().map(|m| m.size).sum();
                let gps = metas.iter().filter(|m| m.gps.is_some()).count();
                ui.label(
                    RichText::new(format!(
                        "{} · {} mit Standort",
                        human_bytes(bytes),
                        fmt_count(gps as u64)
                    ))
                    .weak()
                    .size(12.0),
                );
            }
        }
        ui.separator();

        // ---- Aktionen
        if n == 1 {
            let m = metas.first().cloned();
            if ui.button("🔍  Öffnen (Einzelansicht)").clicked() {
                self.deferred.push(Action::OpenPreview(idx));
                ui.close_menu();
            }
            if let Some(m) = &m {
                if ui.button("🖼  Mit Standard-App öffnen").clicked() {
                    self.deferred.push(Action::OpenExternal(m.path.clone()));
                    ui.close_menu();
                }
                if ui.button("📂  Im Explorer zeigen").clicked() {
                    self.deferred.push(Action::Reveal(m.path.clone()));
                    ui.close_menu();
                }
                if ui.button("📋  Pfad kopieren").clicked() {
                    ui.ctx().copy_text(m.path.clone());
                    ui.close_menu();
                }
                if m.gps.is_some() && ui.button("🌍  Auf Karte zeigen").clicked() {
                    self.deferred.push(Action::ShowOnMap(m.id));
                    ui.close_menu();
                }
            }
        } else if inspect && ui.button("📋  Pfade kopieren").clicked() {
            let paths: Vec<&str> = metas.iter().map(|m| m.path.as_str()).collect();
            ui.ctx().copy_text(paths.join("\n"));
            ui.close_menu();
        }
        ui.separator();

        let label = if n == 1 { "Foto" } else { "Fotos" };
        if ui
            .button(format!("📤  {label} in Ordner kopieren …"))
            .clicked()
        {
            self.deferred
                .push(Action::AskCopySelection(ExportMode::Copy));
            ui.close_menu();
        }
        if ui
            .button(format!("📦  {label} in Ordner verschieben …"))
            .clicked()
        {
            self.deferred
                .push(Action::AskCopySelection(ExportMode::Move));
            ui.close_menu();
        }
        ui.separator();

        ui.menu_button("🏷  Kategorien", |ui| {
            if self.categories.is_empty() {
                ui.label(RichText::new("Noch keine Kategorien angelegt").weak());
            }
            for c in &self.categories {
                let have = metas
                    .iter()
                    .filter(|m| m.categories.contains(&c.id))
                    .count();
                let key = c.hotkey.map(|k| format!("   [{k}]")).unwrap_or_default();
                let text = RichText::new(format!("{}  {}{key}", mark(have, n), c.name))
                    .color(cat_color(c.id));
                if ui.button(text).clicked() {
                    self.deferred.push(Action::ToggleCategory(c.id));
                    ui.close_menu();
                }
            }
            if metas.iter().any(|m| !m.categories.is_empty()) {
                ui.separator();
                if ui.button("Alle Kategorien entfernen   [0]").clicked() {
                    self.deferred.push(Action::ClearCategories);
                    ui.close_menu();
                }
            }
        });
        ui.menu_button("#  Tags", |ui| {
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for t in &self.tags {
                        let have = metas.iter().filter(|m| m.tags.contains(&t.id)).count();
                        if ui
                            .button(format!("{}  #{}", mark(have, n), t.name))
                            .clicked()
                        {
                            self.deferred.push(Action::ToggleTag(t.id));
                            ui.close_menu();
                        }
                    }
                });
            if !self.tags.is_empty() {
                ui.separator();
            }
            if ui.button("➕  Neuer Tag …   [T]").clicked() {
                self.deferred.push(Action::FocusTagInput);
                ui.close_menu();
            }
        });
        ui.menu_button("☆  Bewertung", |ui| {
            for r in (0..=5u8).rev() {
                let have = metas.iter().filter(|m| m.rating == r).count();
                let text = if r == 0 {
                    "Keine Sterne   [Strg+0]".to_string()
                } else {
                    format!("{r} Sterne   [Strg+{r}]")
                };
                if ui.button(format!("{}  {text}", mark(have, n))).clicked() {
                    self.deferred.push(Action::SetRating(r));
                    ui.close_menu();
                }
            }
        });
        ui.menu_button("■  Farbmarke", |ui| {
            for (l, name, _) in
                std::iter::once((0u8, "Keine", [0u8; 3])).chain(phototool::db::LABELS)
            {
                let have = metas.iter().filter(|m| m.label == l).count();
                let col = if l == 0 {
                    ui.visuals().text_color()
                } else {
                    super::theme::label_color(l)
                };
                if ui
                    .button(
                        RichText::new(format!("{}  {name}   [Alt+{l}]", mark(have, n))).color(col),
                    )
                    .clicked()
                {
                    self.deferred.push(Action::SetLabel(l));
                    ui.close_menu();
                }
            }
        });
        if (2..=4).contains(&n) && ui.button("⇆  Vergleichen   [C]").clicked() {
            self.deferred.push(Action::OpenCompare);
            ui.close_menu();
        }
        ui.separator();
        if let Some(&first) = targets.first() {
            if ui.button("ℹ  Eigenschaften   [Alt+Enter]").clicked() {
                self.deferred.push(Action::OpenProps(first));
                ui.close_menu();
            }
        }
    }

    /// Leiste über dem Raster, sobald mehrere Fotos ausgewählt sind.
    pub(super) fn selection_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let n = self.selection.len();
        if n < 2 {
            return;
        }
        // Gelbes Signalband mit schwarzer Schrift
        egui::Frame::default()
            .fill(super::theme::accent())
            .stroke(Stroke::new(1.0_f32, super::theme::INK))
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                {
                    let ink = super::theme::INK;
                    let v = ui.visuals_mut();
                    v.override_text_color = Some(ink);
                    v.widgets.inactive.weak_bg_fill = Color32::from_black_alpha(18);
                    v.widgets.inactive.bg_fill = Color32::from_black_alpha(18);
                    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, ink);
                    v.widgets.hovered.weak_bg_fill = Color32::from_black_alpha(50);
                    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ink);
                    v.widgets.open.weak_bg_fill = Color32::from_black_alpha(50);
                }
                // Umbrechen statt überlaufen – sonst wird das Raster mit verbreitert
                ui.set_max_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let (key, _) = ui.allocate_exact_size(egui::vec2(30.0, 24.0), egui::Sense::hover());
                    ui.painter().rect_filled(key, 0.0, super::theme::INK);
                    ui.painter().text(key.center(), egui::Align2::CENTER_CENTER, "✔", egui::FontId::proportional(14.0), super::theme::accent());
                    ui.label(
                        RichText::new(format!("{} AUSGEWÄHLT", fmt_count(n as u64)))
                            .monospace()
                            .strong(),
                    );
                    if ui
                        .add(
                            egui::Button::new(RichText::new("✖  AUSWAHL AUFHEBEN").strong().color(super::theme::accent()))
                                .fill(super::theme::INK)
                                .min_size(egui::vec2(0.0, 24.0)),
                        )
                        .on_hover_text(
                            "Auswahl aufheben (Esc)\n\nUmschalt + Klick: Bereich wählen\nStrg + Klick: einzeln hinzufügen/entfernen\nRechtsklick: weitere Aktionen",
                        )
                        .clicked()
                    {
                        actions.push(Action::ClearSelection);
                    }
                    ui.separator();
                    ui.menu_button("🏷 Kategorie", |ui| {
                        for c in &self.categories {
                            let key = c.hotkey.map(|k| format!("   [{k}]")).unwrap_or_default();
                            if ui
                                .button(
                                    RichText::new(format!("●  {}{key}", c.name))
                                        .color(cat_color(c.id)),
                                )
                                .clicked()
                            {
                                actions.push(Action::ToggleCategory(c.id));
                                ui.close_menu();
                            }
                        }
                        if self.categories.is_empty() {
                            ui.label(RichText::new("Noch keine Kategorien").weak());
                        }
                    });
                    ui.menu_button("# Tag", |ui| {
                        ui.set_min_width(220.0);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.tag_input)
                                .hint_text("Neuer oder vorhandener Tag")
                                .desired_width(200.0),
                        );
                        resp.request_focus();
                        if resp.lost_focus()
                            && ui.input(|i| i.key_pressed(Key::Enter))
                            && !self.tag_input.trim().is_empty()
                        {
                            actions.push(Action::AddTag(std::mem::take(&mut self.tag_input)));
                            ui.close_menu();
                        }
                        let typed = self.tag_input.trim().to_lowercase();
                        egui::ScrollArea::vertical()
                            .max_height(260.0)
                            .show(ui, |ui| {
                                for t in self.tags.iter().filter(|t| {
                                    typed.is_empty() || t.name.to_lowercase().contains(&typed)
                                }) {
                                    if ui
                                        .button(format!("#{}  ({})", t.name, fmt_count(t.count)))
                                        .clicked()
                                    {
                                        actions.push(Action::AddTag(t.name.clone()));
                                        self.tag_input.clear();
                                        ui.close_menu();
                                    }
                                }
                            });
                    });
                    if ui
                        .button("⇆ Vergleichen")
                        .on_hover_text("2–4 Fotos nebeneinander vergleichen (C)")
                        .clicked()
                    {
                        actions.push(Action::OpenCompare);
                    }
                    if ui
                        .button("📤 Kopieren …")
                        .on_hover_text(
                            "Ausgewählte Fotos in einen Ordner kopieren (Strg + Umschalt + C)",
                        )
                        .clicked()
                    {
                        actions.push(Action::AskCopySelection(ExportMode::Copy));
                    }
                    if ui.button("📦 Verschieben …").clicked() {
                        actions.push(Action::AskCopySelection(ExportMode::Move));
                    }
                });
            });
        ui.add_space(6.0);
    }
}
