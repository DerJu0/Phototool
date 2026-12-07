//! Format-Filter (Quer-/Hochformat) und manuelle Orte.
//!
//! Orte sind gespeicherte Positionen mit Namen (z. B. „Nürburgring“). Fotos ohne
//! GPS-Daten – oder mit falschen – lassen sich einem Ort zuweisen oder direkt auf
//! der Karte bzw. per Koordinaten verorten. Solche Positionen gelten als „manuell“
//! und werden von einem erneuten Scan nicht überschrieben.

use super::theme::{nav_item, section, NavItem};
use super::*;
use eframe::egui::{Key, RichText};
use phototool::db::{parse_coords, Shape};
use phototool::search;

/// Dialog „Ort anlegen / bearbeiten / Koordinaten setzen“.
pub struct PlaceDialog {
    /// Bearbeiteter Ort; `None` = neuer Ort (oder nur Koordinaten, wenn ohne Namen)
    pub edit: Option<i64>,
    pub name: String,
    pub coords: String,
    /// Ausgewählte Fotos dem Ort zuweisen
    pub assign: bool,
    focus: bool,
    error: Option<String>,
}

impl PlaceDialog {
    pub fn new(
        edit: Option<(i64, String, f64, f64)>,
        coords: Option<(f64, f64)>,
        assign: bool,
    ) -> Self {
        let (edit, name, pos) = match edit {
            Some((id, name, lat, lon)) => (Some(id), name, Some((lat, lon))),
            None => (None, String::new(), coords),
        };
        Self {
            edit,
            name,
            coords: pos
                .map(|(a, b)| format!("{a:.6}, {b:.6}"))
                .unwrap_or_default(),
            assign,
            focus: true,
            error: None,
        }
    }
}

/// Lesbare Koordinaten, z. B. „50,3356° N, 6,9475° O“.
pub fn coord_label((lat, lon): (f64, f64)) -> String {
    let ns = if lat >= 0.0 { "N" } else { "S" };
    let ew = if lon >= 0.0 { "O" } else { "W" };
    format!("{:.4}° {ns}, {:.4}° {ew}", lat.abs(), lon.abs()).replace('.', ",")
}

impl App {
    // ------------------------------------------------------------ Seitenleiste

    /// Filter Quer-/Hochformat/Quadratisch (setzt den Suchbegriff `format:`).
    pub(super) fn side_format(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        section(ui, "Format");
        let cur = search::parse(&self.filter.query, self.filter.scope)
            .into_iter()
            .find(|t| t.scope == SearchScope::Format && !t.negate)
            .and_then(|t| Shape::parse(&t.value));
        for (i, s) in Shape::ALL.into_iter().enumerate() {
            let selected = cur == Some(s);
            let resp = nav_item(
                ui,
                NavItem {
                    icon: None,
                    dot: None,
                    label: s.label(),
                    count: Some(self.shape_counts[i]),
                    selected,
                    ..Default::default()
                },
            );
            if resp.clicked() {
                actions.push(Action::SetScopeTerm(
                    SearchScope::Format,
                    (!selected).then(|| s.key().to_string()),
                ));
            }
        }
    }

    /// Gespeicherte Orte: Klick filtert, Rechtsklick bietet Zuweisen/Bearbeiten.
    pub(super) fn side_places(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        section(ui, "Orte");
        let cur = search::parse(&self.filter.query, self.filter.scope)
            .into_iter()
            .find(|t| t.scope == SearchScope::Place && !t.negate)
            .map(|t| t.value.to_lowercase());
        let n_sel = self.targets().len();
        for pl in &self.places {
            let selected = cur.as_deref() == Some(&pl.name.to_lowercase());
            let resp = nav_item(
                ui,
                NavItem {
                    icon: Some("📍"),
                    label: &pl.name,
                    count: Some(pl.count),
                    selected,
                    ..Default::default()
                },
            );
            if resp.clicked() {
                actions.push(Action::SetScopeTerm(
                    SearchScope::Place,
                    (!selected).then(|| pl.name.clone()),
                ));
            }
            let (id, name, lat, lon) = (pl.id, pl.name.clone(), pl.lat, pl.lon);
            resp.on_hover_text(coord_label((lat, lon)))
                .context_menu(|ui| {
                    if n_sel > 0
                        && ui
                            .button(format!(
                                "📍  {} ausgewählte(s) Foto(s) hierher",
                                fmt_count(n_sel as u64)
                            ))
                            .clicked()
                    {
                        actions.push(Action::AssignPlace(id));
                        ui.close_menu();
                    }
                    if ui.button("🌍  Auf Karte zeigen").clicked() {
                        actions.push(Action::ShowPlace(id));
                        ui.close_menu();
                    }
                    if ui.button("✏  Bearbeiten (Name, Koordinaten) …").clicked() {
                        actions.push(Action::OpenPlaceDialog(
                            Some((id, name.clone(), lat, lon)),
                            None,
                            false,
                        ));
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("🗑  Ort löschen").clicked() {
                        actions.push(Action::DeletePlace(id));
                        ui.close_menu();
                    }
                });
        }
        if self.places.is_empty() {
            ui.label(
                RichText::new("Noch keine Orte. Rechtsklick auf die Karte oder hier anlegen.")
                    .weak()
                    .size(12.0),
            );
        }
        if ui
            .add(egui::Button::new("➕  Neuer Ort …").frame(false))
            .on_hover_text("Ort mit Namen und Koordinaten anlegen")
            .clicked()
        {
            actions.push(Action::OpenPlaceDialog(None, None, n_sel > 0));
        }
    }

    // --------------------------------------------------------------- Menüs

    /// Untermenü „Ort“ für Kontextmenü und Auswahlleiste.
    pub(super) fn place_menu(
        &self,
        ui: &mut egui::Ui,
        metas: &[Photo],
        n: usize,
        out: &mut Vec<Action>,
    ) {
        ui.set_min_width(240.0);
        if !self.places.is_empty() {
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    for pl in &self.places {
                        let have = metas.iter().filter(|m| m.place == Some(pl.id)).count();
                        let mark = if n > 0 && have == n {
                            "☑"
                        } else if have > 0 {
                            "◩"
                        } else {
                            "☐"
                        };
                        if ui.button(format!("{mark}  📍 {}", pl.name)).clicked() {
                            out.push(Action::AssignPlace(pl.id));
                            ui.close_menu();
                        }
                    }
                });
            ui.separator();
        }
        if ui.button("➕  Neuer Ort …").clicked() {
            out.push(Action::OpenPlaceDialog(None, None, true));
            ui.close_menu();
        }
        if ui
            .button("⌖  Koordinaten eingeben …")
            .on_hover_text("z. B. „50.3356, 6.9475“ aus Google Maps oder OpenStreetMap")
            .clicked()
        {
            out.push(Action::OpenPlaceDialog(None, None, true));
            ui.close_menu();
        }
        if ui
            .button("🌍  Auf der Karte wählen …")
            .on_hover_text("Karte öffnen – dann Rechtsklick auf die gewünschte Stelle")
            .clicked()
        {
            out.push(Action::SetView(ViewMode::Map));
            out.push(Action::Hint(
                "Rechtsklick auf die Karte → „Ausgewählte Fotos hierher“".into(),
            ));
            ui.close_menu();
        }
        if metas.iter().any(|m| m.gps_manual) {
            ui.separator();
            if ui
                .button("✖  Manuellen Ort entfernen")
                .on_hover_text("Die Position aus den EXIF-Daten wird wieder verwendet")
                .clicked()
            {
                out.push(Action::ClearLocation);
                ui.close_menu();
            }
        }
    }

    // -------------------------------------------------------------- Dialog

    pub(super) fn place_dialog(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.place_dialog else {
            return;
        };
        let mut open = true;
        let mut submit = false;
        let title = if d.edit.is_some() {
            "Ort bearbeiten"
        } else {
            "Ort festlegen"
        };
        egui::Window::new(title)
            .id(egui::Id::new("place_dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(380.0)
            .show(ctx, |ui| {
                egui::Grid::new("place_grid")
                    .num_columns(2)
                    .spacing([10.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Name");
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut d.name)
                                .hint_text("z. B. Nürburgring (leer = nur Koordinaten)")
                                .desired_width(260.0),
                        );
                        if d.focus {
                            d.focus = false;
                            r.request_focus();
                        }
                        ui.end_row();
                        ui.label("Koordinaten");
                        let r2 = ui.add(
                            egui::TextEdit::singleline(&mut d.coords)
                                .hint_text("50.3356, 6.9475")
                                .desired_width(260.0),
                        );
                        ui.end_row();
                        if (r.lost_focus() || r2.lost_focus())
                            && ui.input(|i| i.key_pressed(Key::Enter))
                        {
                            submit = true;
                        }
                    });
                match parse_coords(&d.coords) {
                    Some(p) => {
                        ui.label(RichText::new(format!("✔ {}", coord_label(p))).weak().size(12.0));
                    }
                    None if !d.coords.trim().is_empty() => {
                        ui.label(
                            RichText::new("Koordinaten nicht erkannt – Format: Breite, Länge")
                                .color(ui.visuals().warn_fg_color)
                                .size(12.0),
                        );
                    }
                    None => {
                        ui.label(
                            RichText::new(
                                "Tipp: In Google Maps Rechtsklick auf eine Stelle → Koordinaten kopieren.",
                            )
                            .weak()
                            .size(12.0),
                        );
                    }
                }
                ui.checkbox(&mut d.assign, "Ausgewählte Fotos diesem Ort zuweisen");
                if let Some(e) = &d.error {
                    ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(RichText::new("Übernehmen").strong()))
                        .clicked()
                    {
                        submit = true;
                    }
                });
            });
        if !open {
            self.place_dialog = None;
            return;
        }
        if submit {
            self.submit_place_dialog();
        }
    }

    fn submit_place_dialog(&mut self) {
        let Some(d) = &self.place_dialog else { return };
        let name = d.name.trim().to_string();
        let (edit, assign) = (d.edit, d.assign);
        let Some((lat, lon)) = parse_coords(&d.coords) else {
            if let Some(d) = &mut self.place_dialog {
                d.error = Some("Bitte gültige Koordinaten eingeben, z. B. 50.3356, 6.9475".into());
            }
            return;
        };
        let targets = self.targets();
        if assign && targets.is_empty() {
            if let Some(d) = &mut self.place_dialog {
                d.error = Some("Es ist kein Foto ausgewählt".into());
            }
            return;
        }
        let res: Result<String> = (|| match edit {
            Some(id) => {
                self.db.rename_place(id, &name)?;
                self.db.move_place(id, lat, lon)?;
                if assign {
                    self.db.assign_place(&targets, id)?;
                }
                Ok(format!("Ort „{name}“ gespeichert"))
            }
            None if name.is_empty() => {
                if !assign {
                    anyhow::bail!(
                        "Ohne Namen werden nur die Koordinaten ausgewählter Fotos gesetzt"
                    );
                }
                self.db.set_location(&targets, lat, lon)?;
                Ok(format!(
                    "Standort von {} Foto(s) gesetzt",
                    fmt_count(targets.len() as u64)
                ))
            }
            None => {
                let id = self.db.create_place(&name, lat, lon)?;
                if assign {
                    self.db.assign_place(&targets, id)?;
                    Ok(format!(
                        "Ort „{name}“ angelegt – {} Foto(s) zugewiesen",
                        fmt_count(targets.len() as u64)
                    ))
                } else {
                    Ok(format!("Ort „{name}“ angelegt"))
                }
            }
        })();
        match res {
            Ok(msg) => {
                self.place_dialog = None;
                self.after_location_change(&targets);
                self.notify(msg);
            }
            Err(e) => {
                if let Some(d) = &mut self.place_dialog {
                    d.error = Some(format!("{e:#}"));
                }
            }
        }
    }

    // ------------------------------------------------------------- Aktionen

    pub(super) fn assign_place(&mut self, place: i64) {
        let targets = self.targets();
        if targets.is_empty() {
            self.notify_err("Kein Foto ausgewählt");
            return;
        }
        let r = self.db.assign_place(&targets, place);
        if self.report(r).is_some() {
            self.after_location_change(&targets);
            let name = self
                .places
                .iter()
                .find(|p| p.id == place)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            self.notify(format!(
                "📍 {name} → {} Foto(s)",
                fmt_count(targets.len() as u64)
            ));
            self.after_assign(targets.len());
        }
    }

    pub(super) fn set_location(&mut self, lat: f64, lon: f64) {
        let targets = self.targets();
        if targets.is_empty() {
            self.notify_err("Kein Foto ausgewählt – erst Fotos auswählen, dann auf die Karte");
            return;
        }
        let r = self.db.set_location(&targets, lat, lon);
        if self.report(r).is_some() {
            self.after_location_change(&targets);
            self.notify(format!(
                "Standort von {} Foto(s) gesetzt: {}",
                fmt_count(targets.len() as u64),
                coord_label((lat, lon))
            ));
        }
    }

    /// Entfernt manuelle Orte und liest – bei überschaubarer Anzahl – die
    /// EXIF-Position sofort wieder ein (sonst beim nächsten Scan).
    pub(super) fn clear_location(&mut self) {
        let targets = self.targets();
        let r = self.db.clear_location(&targets);
        if self.report(r).is_none() {
            return;
        }
        if targets.len() <= 2000 {
            self.ensure_meta(&targets);
            let rows: Vec<(i64, Option<(f64, f64)>)> = targets
                .iter()
                .filter_map(|id| self.meta.get(id))
                .map(|m| {
                    let p = std::path::Path::new(&m.path);
                    let kind =
                        phototool::util::file_kind(p).unwrap_or(phototool::util::FileKind::Other);
                    let gps = phototool::exifinfo::read_exif_fast(p, kind)
                        .and_then(|e| phototool::exifinfo::info_from_exif(&e).gps);
                    (m.id, gps)
                })
                .collect();
            let r = self.db.restore_gps(&rows);
            self.report(r);
        }
        self.after_location_change(&targets);
        self.notify(format!(
            "Manueller Ort von {} Foto(s) entfernt",
            fmt_count(targets.len() as u64)
        ));
    }

    /// „Nürburgring (manuell)“ bzw. Koordinaten, für Info-Bereich und Menüs.
    pub(super) fn location_text(&self, m: &Photo, gps: (f64, f64)) -> String {
        let place = m
            .place
            .and_then(|id| self.places.iter().find(|p| p.id == id))
            .map(|p| p.name.clone());
        match (place, m.gps_manual) {
            (Some(name), _) => format!("📍 {name}"),
            (None, true) => format!("{} (manuell)", coord_label(gps)),
            (None, false) => coord_label(gps),
        }
    }

    pub(super) fn after_location_change(&mut self, ids: &[i64]) {
        self.invalidate(ids);
        self.map_dirty = true;
        self.refresh_places();
        // Zähler „Ohne Ort“ in der Seitenleiste
        let r = self.db.stats();
        if let Some(s) = self.report(r) {
            self.stats = s;
        }
        if let Some(pid) = self
            .props
            .as_ref()
            .map(|p| p.id)
            .filter(|id| ids.contains(id))
        {
            self.ensure_meta(&[pid]);
            if let Some(m) = self.meta.get(&pid) {
                self.props = Some(props::PropsWindow::load(m));
            }
        }
    }

    pub(super) fn refresh_places(&mut self) {
        let r = self.db.places();
        if let Some(p) = self.report(r) {
            self.places = p;
        }
        let r = self.db.shape_counts();
        if let Some(c) = self.report(r) {
            self.shape_counts = c;
        }
    }
}
