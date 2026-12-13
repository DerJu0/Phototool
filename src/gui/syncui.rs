//! Fenster „Synchronisierung“ und der automatische Abgleich im Hintergrund.

use super::*;
use eframe::egui::RichText;
use phototool::sync::{self, Report, SyncConfig, TlsMode};

type Job<T> = JoinHandle<anyhow::Result<T>>;

/// Zustand der Synchronisierung in der App.
pub struct SyncState {
    pub cfg: SyncConfig,
    /// Eingabefelder im Fenster (erst „Speichern“ übernimmt sie)
    edit: SyncConfig,
    password: String,
    /// Passwort im Schlüsselbund vorhanden
    has_password: bool,
    pub window: bool,
    job: Option<Job<Report>>,
    test: Option<Job<u64>>,
    /// Ergebnis „Verbindung testen“ (Text, Fehler?)
    test_result: Option<(String, bool)>,
    /// Letzter Abgleich: Zeit und Ergebnis bzw. Fehler
    pub last: Option<String>,
    pub last_error: Option<String>,
    next: Option<Instant>,
    /// Ergebnis nach manuellem Start auch als Meldung zeigen
    announce: bool,
    ctx: egui::Context,
}

impl SyncState {
    pub fn load(db: &Db, ctx: &egui::Context) -> Self {
        let cfg = SyncConfig::load(db);
        let has_password = cfg.is_complete() && sync::load_password(&cfg).ok().flatten().is_some();
        Self {
            edit: cfg.clone(),
            password: String::new(),
            has_password,
            window: false,
            job: None,
            test: None,
            test_result: None,
            last: db.setting(sync::KEY_LAST),
            last_error: None,
            // Beim Start gleich abgleichen
            next: cfg.enabled.then(Instant::now),
            announce: false,
            cfg,
            ctx: ctx.clone(),
        }
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    fn schedule_next(&mut self) {
        self.next = (self.cfg.enabled && self.cfg.interval_min > 0)
            .then(|| Instant::now() + Duration::from_secs(self.cfg.interval_min as u64 * 60));
    }
}

impl App {
    /// Startet einen Abgleich im Hintergrund (eigene Datenbank-Verbindung).
    pub(super) fn start_sync(&mut self, announce: bool) {
        if self.sync.job.is_some() || !self.sync.cfg.is_complete() {
            return;
        }
        let path = self.lib.db_path();
        let ctx = self.sync.ctx.clone();
        self.sync.announce = announce;
        self.sync.next = None;
        self.sync.job = Some(std::thread::spawn(move || {
            let r = sync::sync_library(&path);
            ctx.request_repaint();
            r
        }));
    }

    /// In jedem Frame: fällige Abgleiche starten, fertige übernehmen.
    pub(super) fn poll_sync(&mut self, ctx: &egui::Context) {
        if let Some(t) = self.sync.next {
            if self.sync.cfg.enabled && Instant::now() >= t && self.scan.is_none() {
                self.start_sync(false);
            } else {
                ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
            }
        }
        if self.sync.job.as_ref().is_some_and(|j| j.is_finished()) {
            let res = self.sync.job.take().and_then(|j| j.join().ok());
            let announce = std::mem::take(&mut self.sync.announce);
            match res {
                Some(Ok(r)) => {
                    self.sync.last = self.db.setting(sync::KEY_LAST);
                    self.sync.last_error = None;
                    if r.received > 0 {
                        self.meta.clear();
                        self.refresh_all(false);
                    }
                    if announce || r.received > 0 {
                        self.notify(format!("🔄 Synchronisiert: {}", r.summary()));
                    }
                    self.status = format!("Synchronisiert: {}", r.summary());
                }
                Some(Err(e)) => {
                    let msg = format!("{e:#}");
                    // Bei automatischen Läufen nur einmal melden, nicht alle paar Minuten
                    if announce || self.sync.last_error.as_deref() != Some(msg.as_str()) {
                        self.notify_err(format!("Synchronisierung: {msg}"));
                    }
                    self.sync.last_error = Some(msg);
                }
                None => self.notify_err("Synchronisierung: unerwarteter Abbruch"),
            }
            self.sync.schedule_next();
        }
        if self.sync.test.as_ref().is_some_and(|j| j.is_finished()) {
            let res = self.sync.test.take().and_then(|j| j.join().ok());
            self.sync.test_result = Some(match res {
                Some(Ok(n)) => (
                    format!(
                        "✔ Verbindung klappt – {} Einträge auf dem Server",
                        fmt_count(n)
                    ),
                    false,
                ),
                Some(Err(e)) => (format!("✖ {e:#}"), true),
                None => ("✖ Unerwarteter Abbruch".into(), true),
            });
        }
    }

    /// Kurzer Status für die Statusleiste.
    pub(super) fn sync_badge(&self) -> Option<(String, String)> {
        if !self.sync.cfg.enabled {
            return None;
        }
        let host = self.sync.cfg.host.trim();
        Some(if self.sync.running() {
            ("⟳ SYNC …".into(), format!("Abgleich mit {host} läuft"))
        } else if let Some(e) = &self.sync.last_error {
            (
                "⚠ SYNC".into(),
                format!("Letzter Abgleich mit {host} fehlgeschlagen:\n{e}"),
            )
        } else {
            let when = self
                .sync
                .last
                .as_deref()
                .and_then(|s| s.get(11..16))
                .unwrap_or("–")
                .to_string();
            (
                format!("⟳ SYNC {when}"),
                format!(
                    "Zuletzt mit {host} abgeglichen: {}\nKlick: Einstellungen",
                    self.sync.last.as_deref().unwrap_or("noch nie")
                ),
            )
        })
    }

    fn sync_save(&mut self, enable: bool) -> bool {
        let mut cfg = self.sync.edit.clone();
        cfg.enabled = enable;
        if enable && !cfg.is_complete() {
            self.sync.test_result = Some((
                "✖ Server, Benutzer und Datenbank angeben (Datenbankname: Buchstaben, Ziffern, _ und -)".into(),
                true,
            ));
            return false;
        }
        // Passwort gehört zur Kennung benutzer@server:port/db
        if !self.sync.password.is_empty() {
            if let Err(e) = sync::save_password(&cfg, &self.sync.password) {
                self.sync.test_result = Some((format!("✖ {e:#}"), true));
                return false;
            }
            self.sync.password.clear();
        }
        if let Err(e) = cfg.save(&self.db) {
            self.notify_err(format!("Einstellungen: {e:#}"));
            return false;
        }
        self.sync.has_password = sync::load_password(&cfg).ok().flatten().is_some();
        self.sync.cfg = cfg;
        self.sync.edit = self.sync.cfg.clone();
        self.sync.last_error = None;
        true
    }

    /// Fenster „Synchronisierung“.
    pub(super) fn sync_window(&mut self, ctx: &egui::Context) {
        if !self.sync.window {
            return;
        }
        let mut open = true;
        let mut todo: Option<&'static str> = None;
        let running = self.sync.running();
        let testing = self.sync.test.is_some();
        egui::Window::new("Synchronisierung")
            .id(egui::Id::new("sync_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(
                    RichText::new(
                        "Gleicht Kategorien, Unterkategorien, Sterne, Farbmarken und Orte über einen \
                         MariaDB-/MySQL-Server mit anderen PCs ab. Fotos werden nicht übertragen – \
                         jeder PC erkennt dasselbe Foto an Dateiname, Größe und Aufnahmedatum, \
                         auch wenn Laufwerk oder Ordner verschieden sind.",
                    )
                    .size(12.5)
                    .weak(),
                );
                theme::section(ui, "Server");
                let e = &mut self.sync.edit;
                egui::Grid::new("sync_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Server");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut e.host)
                                    .hint_text("z. B. nas.local oder 192.168.1.10")
                                    .desired_width(260.0),
                            );
                            ui.label("Port");
                            ui.add(egui::DragValue::new(&mut e.port).range(1..=65535));
                        });
                        ui.end_row();
                        ui.label("Datenbank");
                        ui.add(
                            egui::TextEdit::singleline(&mut e.database)
                                .hint_text("phototool")
                                .desired_width(200.0),
                        );
                        ui.end_row();
                        ui.label("Benutzer");
                        ui.add(egui::TextEdit::singleline(&mut e.user).desired_width(200.0));
                        ui.end_row();
                        ui.label("Passwort");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.sync.password)
                                    .password(true)
                                    .hint_text(if self.sync.has_password {
                                        "gespeichert – nur zum Ändern eingeben"
                                    } else {
                                        ""
                                    })
                                    .desired_width(200.0),
                            );
                        });
                        ui.end_row();
                        ui.label("Verbindung");
                        egui::ComboBox::from_id_salt("sync_tls")
                            .width(300.0)
                            .selected_text(e.tls.label())
                            .show_ui(ui, |ui| {
                                for m in TlsMode::ALL {
                                    ui.selectable_value(&mut e.tls, m, m.label());
                                }
                            });
                        ui.end_row();
                        if e.tls == TlsMode::Verify {
                            ui.label("Zertifikat");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut e.ca_file)
                                        .hint_text("optional – nur für eigene/selbst signierte Server")
                                        .desired_width(300.0),
                                );
                                if ui
                                    .small_button("📂")
                                    .on_hover_text("Zertifikat der Zertifizierungsstelle wählen (.pem, .crt, .der)")
                                    .clicked()
                                {
                                    if let Some(p) = rfd::FileDialog::new()
                                        .set_title("Zertifikat der Zertifizierungsstelle")
                                        .add_filter("Zertifikat", &["pem", "crt", "cer", "der"])
                                        .pick_file()
                                    {
                                        e.ca_file = p.display().to_string();
                                    }
                                }
                            });
                            ui.end_row();
                        }
                    });
                let e = &self.sync.edit;
                let warn = match e.tls {
                    TlsMode::Verify => None,
                    TlsMode::NoVerify => Some(
                        "Verschlüsselt, aber ohne Zertifikatsprüfung: schützt vor Mitlesen, nicht vor \
                         einem vorgetäuschten Server. Nur als Notlösung verwenden.",
                    ),
                    TlsMode::Off => Some(
                        "Unverschlüsselt: Passwort und Zuordnungen gehen im Klartext durchs Netz. \
                         Nur im eigenen Heimnetz verwenden, nie über das Internet oder einen Webhoster.",
                    ),
                };
                if let Some(w) = warn {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("⚠ {w}"))
                                .size(12.0)
                                .color(ui.visuals().warn_fg_color),
                        )
                        .wrap(),
                    );
                }
                ui.label(
                    RichText::new(
                        "Das Passwort liegt in der Windows-Anmeldeinformationsverwaltung, nicht in der Bibliothek.",
                    )
                    .size(11.5)
                    .weak(),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!testing, egui::Button::new("Verbindung testen"))
                        .clicked()
                    {
                        todo = Some("test");
                    }
                    if testing {
                        ui.spinner();
                    }
                });
                if let Some((msg, err)) = &self.sync.test_result {
                    let col = if *err {
                        ui.visuals().error_fg_color
                    } else {
                        ui.visuals().strong_text_color()
                    };
                    ui.add(egui::Label::new(RichText::new(msg).color(col)).wrap());
                }

                theme::section(ui, "Abgleich");
                let e = &mut self.sync.edit;
                ui.horizontal(|ui| {
                    ui.label("Automatisch alle");
                    ui.add(egui::DragValue::new(&mut e.interval_min).range(0..=1440));
                    ui.label("Minuten (0 = nur beim Start und von Hand)");
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if self.sync.cfg.enabled {
                        if ui
                            .add(egui::Button::new(
                                RichText::new("Speichern").color(theme::INK),
                            ).fill(theme::accent()))
                            .clicked()
                        {
                            todo = Some("save");
                        }
                        if ui
                            .add_enabled(!running, egui::Button::new("🔄 Jetzt synchronisieren"))
                            .clicked()
                        {
                            todo = Some("now");
                        }
                        if ui.button("Ausschalten").clicked() {
                            todo = Some("off");
                        }
                    } else if ui
                        .add(egui::Button::new(
                            RichText::new("Einschalten & synchronisieren").color(theme::INK),
                        ).fill(theme::accent()))
                        .clicked()
                    {
                        todo = Some("on");
                    }
                    if running {
                        ui.spinner();
                        ui.label("läuft …");
                    }
                });
                ui.add_space(4.0);
                let status = match (&self.sync.last_error, &self.sync.last) {
                    (Some(e), _) => RichText::new(format!("Letzter Versuch fehlgeschlagen: {e}"))
                        .color(ui.visuals().error_fg_color),
                    (None, Some(t)) => RichText::new(format!("Zuletzt synchronisiert: {t}")).weak(),
                    (None, None) => RichText::new("Noch nicht synchronisiert").weak(),
                };
                ui.add(egui::Label::new(status.size(12.0)).wrap());

                ui.collapsing("Server einrichten (einmalig)", |ui| {
                    ui.label(
                        RichText::new(
                            "Auf dem Server (z. B. MariaDB-Paket auf dem NAS) eine Datenbank und einen \
                             Benutzer anlegen – die Tabellen legt Phototool beim ersten Verbinden selbst an:",
                        )
                        .size(12.0),
                    );
                    let sql = "CREATE DATABASE phototool CHARACTER SET utf8mb4;\n\
                               CREATE USER 'foto'@'%' IDENTIFIED BY 'PASSWORT';\n\
                               GRANT ALL ON phototool.* TO 'foto'@'%';";
                    ui.add(
                        egui::TextEdit::multiline(&mut sql.to_string())
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                    if ui.small_button("📋 Kopieren").clicked() {
                        ui.ctx().copy_text(sql.into());
                    }
                    ui.label(
                        RichText::new(
                            "Gelöschte Kategorien, Unterkategorien und Orte werden nicht übertragen – \
                             nur, dass sie keinem Foto mehr zugeordnet sind. Ändern zwei PCs dasselbe \
                             Foto zwischen zwei Abgleichen, gilt der Stand, der zuletzt hochgeladen wird.",
                        )
                        .size(11.5)
                        .weak(),
                    );
                });
            });
        if !open {
            self.sync.window = false;
        }
        match todo {
            Some("test") => {
                let cfg = self.sync.edit.clone();
                let pw = if self.sync.password.is_empty() {
                    sync::load_password(&cfg).ok().flatten().unwrap_or_default()
                } else {
                    self.sync.password.clone()
                };
                let ctx = ctx.clone();
                self.sync.test_result = None;
                self.sync.test = Some(std::thread::spawn(move || {
                    let r = sync::test_connection(&cfg, &pw);
                    ctx.request_repaint();
                    r
                }));
            }
            Some("save") if self.sync_save(true) => {
                self.sync.schedule_next();
                self.notify("Synchronisierung gespeichert");
            }
            Some("on") if self.sync_save(true) => self.start_sync(true),
            Some("now") => self.start_sync(true),
            Some("off") if self.sync_save(false) => {
                self.sync.next = None;
                self.notify("Synchronisierung ausgeschaltet");
            }
            _ => {}
        }
    }
}
