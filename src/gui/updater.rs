//! Update-Hinweis in der Oberfläche: Prüfung im Hintergrund beim Start (abschaltbar)
//! oder auf Knopfdruck, Hinweis-Knopf in der Werkzeugleiste.

use super::*;
use eframe::egui::RichText;
use phototool::update::{self, Release};

/// Laufende Prüfung: (von Hand gestartet?, Ergebnis)
pub type UpdateJob = (bool, JoinHandle<Result<Option<Release>, String>>);

impl App {
    /// Startet die Prüfung im Hintergrund. `manual`: Ergebnis immer melden.
    pub(super) fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.update_job.is_some() {
            return;
        }
        let ctx = ctx.clone();
        let h = std::thread::spawn(move || {
            let r = update::check().map_err(|e| format!("{e:#}"));
            ctx.request_repaint();
            r
        });
        self.update_job = Some((manual, h));
    }

    pub(super) fn poll_update_check(&mut self) {
        if !self
            .update_job
            .as_ref()
            .is_some_and(|(_, h)| h.is_finished())
        {
            return;
        }
        let Some((manual, h)) = self.update_job.take() else {
            return;
        };
        match h.join() {
            Ok(Ok(Some(r))) => {
                self.notify(format!(
                    "Neue Version {} auf GitHub verfügbar – unten rechts auf „Update“ klicken",
                    r.version
                ));
                self.update = Some(r);
            }
            Ok(Ok(None)) if manual => self.notify(format!(
                "Phototool ist aktuell (Version {})",
                update::VERSION
            )),
            Ok(Err(e)) if manual => self.notify_err(format!("Update-Prüfung fehlgeschlagen: {e}")),
            // Automatische Prüfung: Fehler (z. B. offline) still übergehen
            _ => {}
        }
    }

    /// Hinweis in der Statusleiste, wenn ein Update bereitsteht.
    pub(super) fn update_button(&mut self, ui: &mut egui::Ui) {
        let Some(r) = &self.update else { return };
        let resp = ui
            .add(
                egui::Button::new(
                    RichText::new(format!("⬆ UPDATE {} VERFÜGBAR", r.version))
                        .monospace()
                        .size(11.0)
                        .strong()
                        .color(theme::INK),
                )
                .fill(theme::accent())
                .corner_radius(0.0),
            )
            .on_hover_text(format!(
                "Neue Version {} verfügbar (installiert: {}).\nKlick öffnet die Release-Seite auf GitHub.",
                r.version,
                update::VERSION
            ));
        if resp.clicked() {
            if let Err(e) = phototool::shell::open_url(&r.url) {
                self.notify_err(format!("Release-Seite: {e:#}"));
            }
        }
    }

    /// Abschnitt „Programm“ im ⚙-Menü.
    pub(super) fn update_settings(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("PROGRAMM").size(11.0).weak());
        ui.label(RichText::new(format!("Version {}", update::VERSION)).size(12.0));
        let mut on = self.update_check;
        if ui
            .checkbox(&mut on, "Beim Start nach Updates suchen")
            .on_hover_text("Fragt nur die öffentliche Release-Seite auf GitHub ab – ohne Daten über deine Fotos")
            .changed()
        {
            self.update_check = on;
            self.save_setting("update_check", if on { "1" } else { "0" });
        }
        let busy = self.update_job.is_some();
        if ui
            .add_enabled(
                !busy,
                egui::Button::new(if busy {
                    "Suche läuft …"
                } else {
                    "Jetzt nach Updates suchen"
                }),
            )
            .clicked()
        {
            let ctx = ui.ctx().clone();
            self.start_update_check(&ctx, true);
        }
    }
}
