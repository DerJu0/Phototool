//! RAW-Ordner verknüpfen und die RAW-Datei zu einem Foto zum Bearbeiten öffnen.

use super::*;
use eframe::egui::RichText;
use phototool::raw::{self, RawIndex};
use std::path::Path;

/// Einstellungen und Index der RAW-Ordner.
pub struct RawState {
    /// Verknüpfte RAW-Ordner
    pub dirs: Vec<PathBuf>,
    /// Bearbeitungsprogramm (None = Standardprogramm des Systems)
    pub editor: Option<PathBuf>,
    index: Arc<RawIndex>,
    job: Option<JoinHandle<RawIndex>>,
    /// Ordner haben sich während des Einlesens geändert → danach erneut einlesen
    again: bool,
    /// Zwischenspeicher: Foto-ID → gefundene RAW-Datei
    lookup: RefCell<HashMap<i64, Option<PathBuf>>>,
    pub window: bool,
}

impl RawState {
    pub fn load(db: &Db) -> Self {
        Self {
            dirs: raw::parse_dirs(&db.setting("raw_dirs").unwrap_or_default()),
            editor: db
                .setting("raw_editor")
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from),
            index: Arc::new(RawIndex::default()),
            job: None,
            again: false,
            lookup: RefCell::new(HashMap::new()),
            window: false,
        }
    }

    pub fn indexing(&self) -> bool {
        self.job.is_some()
    }

    /// Gefundene Zuordnungen vergessen (z. B. nach F5 oder neuem Index).
    pub fn forget(&self) {
        self.lookup.borrow_mut().clear();
    }

    /// Liest die RAW-Ordner im Hintergrund (neu) ein.
    pub fn reindex(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            self.again = true;
            return;
        }
        if self.dirs.is_empty() {
            self.index = Arc::new(RawIndex::default());
            self.forget();
            return;
        }
        let dirs = self.dirs.clone();
        let ctx = ctx.clone();
        self.job = Some(std::thread::spawn(move || {
            let idx = RawIndex::build(&dirs);
            ctx.request_repaint();
            idx
        }));
    }

    /// Fertigen Index übernehmen. Liefert die Anzahl, wenn gerade fertig geworden.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<usize> {
        if !self.job.as_ref().is_some_and(|h| h.is_finished()) {
            return None;
        }
        let idx = self.job.take()?.join().ok()?;
        if std::mem::take(&mut self.again) {
            self.reindex(ctx);
            return None;
        }
        let n = idx.len();
        self.index = Arc::new(idx);
        self.forget();
        Some(n)
    }

    /// RAW-Datei zu einem Foto (zwischengespeichert).
    pub fn find(&self, id: i64, path: &str) -> Option<PathBuf> {
        if let Some(r) = self.lookup.borrow().get(&id) {
            return r.clone();
        }
        let r = self.index.find(Path::new(path));
        self.lookup.borrow_mut().insert(id, r.clone());
        r
    }
}

impl App {
    fn save_raw_settings(&mut self) {
        let dirs = raw::join_dirs(&self.raw.dirs);
        self.save_setting("raw_dirs", &dirs);
        let ed = self
            .raw
            .editor
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        self.save_setting("raw_editor", &ed);
    }

    pub(super) fn poll_raw_index(&mut self, ctx: &egui::Context) {
        if let Some(n) = self.raw.poll(ctx) {
            if self.raw.window {
                self.notify(format!(
                    "{} RAW-Dateien in den verknüpften Ordnern gefunden",
                    fmt_count(n as u64)
                ));
            }
        }
    }

    /// Öffnet die RAW-Dateien der gewählten Fotos im Bearbeitungsprogramm.
    pub(super) fn open_raw_targets(&mut self) {
        const MAX: usize = 20;
        let targets = self.targets();
        if targets.len() > MAX {
            self.notify_err(format!(
                "Bitte höchstens {MAX} Fotos auf einmal in der RAW-Bearbeitung öffnen"
            ));
            return;
        }
        self.ensure_meta(&targets);
        let found: Vec<PathBuf> = targets
            .iter()
            .filter_map(|id| self.meta.get(id).map(|m| (m.id, m.path.clone())))
            .filter_map(|(id, p)| self.raw.find(id, &p))
            .collect();
        if found.is_empty() {
            self.notify_err(if self.raw.dirs.is_empty() {
                "Keine RAW-Datei gefunden – RAW-Ordner unter ⚙ > „RAW-Dateien …“ verknüpfen"
            } else {
                "Keine RAW-Datei mit demselben Namen gefunden"
            });
            return;
        }
        let editor = self.raw.editor.clone();
        let mut ok = 0;
        for f in &found {
            let r = raw::open(f, editor.as_deref());
            if self.report(r).is_some() {
                ok += 1;
            }
        }
        let missing = targets.len() - found.len();
        if ok > 0 {
            let name = if ok == 1 {
                found[0]
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            } else {
                format!("{ok} RAW-Dateien")
            };
            let extra = if missing > 0 {
                format!(" ({missing} ohne RAW)")
            } else {
                String::new()
            };
            self.notify(format!("{name} wird geöffnet{extra}"));
        }
    }

    /// Zeile „RAW“ im Info-Bereich (ein Foto).
    pub(super) fn raw_row(&self, ui: &mut egui::Ui, m: &Photo, actions: &mut Vec<Action>) {
        let found = self.raw.find(m.id, &m.path);
        let is_self = found.as_deref() == Some(Path::new(&m.path));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| match &found {
            Some(p) => {
                if !is_self {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    ui.label(RichText::new("RAW").monospace().size(10.5).weak());
                    ui.label(RichText::new(name).monospace().size(12.0))
                        .on_hover_text(p.display().to_string());
                    if ui
                        .small_button("📂")
                        .on_hover_text("RAW-Datei im Explorer zeigen")
                        .clicked()
                    {
                        actions.push(Action::Reveal(p.to_string_lossy().to_string()));
                    }
                    ui.end_row();
                }
                if ui
                    .add(theme::primary_button("📷 RAW BEARBEITEN"))
                    .on_hover_text(format!(
                        "Öffnet die RAW-Datei in {} (Taste E)",
                        self.editor_name()
                    ))
                    .clicked()
                {
                    actions.push(Action::OpenRaw);
                }
            }
            None => {
                ui.label(RichText::new("RAW").monospace().size(10.5).weak());
                let text = if self.raw.indexing() {
                    "RAW-Ordner werden eingelesen …"
                } else if self.raw.dirs.is_empty() {
                    "keine RAW-Datei daneben"
                } else {
                    "keine passende RAW-Datei"
                };
                ui.label(RichText::new(text).weak().size(12.0));
                if ui
                    .small_button("⚙")
                    .on_hover_text("RAW-Ordner verknüpfen")
                    .clicked()
                {
                    actions.push(Action::OpenRawWindow);
                }
            }
        });
    }

    fn editor_name(&self) -> String {
        match &self.raw.editor {
            Some(p) => p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string()),
            None => "dem Standardprogramm".into(),
        }
    }

    /// Fenster „RAW-Dateien“: Ordner verknüpfen, Bearbeitungsprogramm wählen.
    pub(super) fn raw_window(&mut self, ctx: &egui::Context) {
        if !self.raw.window {
            return;
        }
        let mut open = true;
        let mut remove = None;
        let mut todo: Option<&'static str> = None;
        let indexing = self.raw.indexing();
        let count = self.raw.index.len();
        egui::Window::new("RAW-Dateien")
            .id(egui::Id::new("raw_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(
                    RichText::new(
                        "Zu jedem Foto (JPG, PNG …) wird die RAW-Datei mit demselben Namen gesucht – \
                         direkt daneben und in den verknüpften Ordnern samt Unterordnern. \
                         Exportnamen wie „IMG_1-bearbeitet.jpg“ werden erkannt.",
                    )
                    .size(12.5)
                    .weak(),
                );
                theme::section(ui, "RAW-Ordner");
                if self.raw.dirs.is_empty() {
                    ui.label(RichText::new("Noch kein Ordner verknüpft.").weak());
                }
                for (i, d) in self.raw.dirs.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("✖").on_hover_text("Verknüpfung entfernen").clicked() {
                            remove = Some(i);
                        }
                        let col = if d.is_dir() {
                            ui.visuals().text_color()
                        } else {
                            ui.visuals().error_fg_color
                        };
                        let resp = ui.add(
                            egui::Label::new(
                                RichText::new(d.display().to_string()).monospace().color(col),
                            )
                            .wrap(),
                        );
                        if !d.is_dir() {
                            resp.on_hover_text("Ordner nicht erreichbar (Laufwerk getrennt?)");
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("➕ Ordner verknüpfen …").clicked() {
                        todo = Some("add");
                    }
                    if !self.raw.dirs.is_empty()
                        && ui
                            .add_enabled(!indexing, egui::Button::new("⟳ Neu einlesen"))
                            .on_hover_text("Nach neuen RAW-Dateien suchen")
                            .clicked()
                    {
                        todo = Some("reindex");
                    }
                });
                ui.label(
                    RichText::new(if indexing {
                        "Wird eingelesen …".to_string()
                    } else if self.raw.dirs.is_empty() {
                        "RAW-Dateien direkt neben den Fotos werden trotzdem gefunden.".to_string()
                    } else {
                        format!("{} RAW-Dateien gefunden", fmt_count(count as u64))
                    })
                    .size(12.0)
                    .weak(),
                );

                theme::section(ui, "Bearbeiten mit");
                ui.label(match &self.raw.editor {
                    Some(p) => RichText::new(p.display().to_string()).monospace(),
                    None => RichText::new("Standardprogramm für RAW-Dateien (Windows-Einstellung)"),
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Programm wählen …")
                        .on_hover_text("z. B. Lightroom, Darktable, RawTherapee, Capture One, Affinity Photo")
                        .clicked()
                    {
                        todo = Some("editor");
                    }
                    if self.raw.editor.is_some() && ui.button("Standardprogramm verwenden").clicked() {
                        todo = Some("default_editor");
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Öffnen: Taste E · Rechtsklick > „RAW bearbeiten“ · Info-Bereich")
                        .size(11.5)
                        .weak(),
                );
            });
        if !open {
            self.raw.window = false;
        }
        if let Some(i) = remove {
            self.raw.dirs.remove(i);
            self.save_raw_settings();
            self.raw.reindex(ctx);
        }
        match todo {
            Some("add") => {
                if let Some(d) = rfd::FileDialog::new()
                    .set_title("RAW-Ordner verknüpfen")
                    .pick_folder()
                {
                    let key = |p: &Path| p.to_string_lossy().to_lowercase();
                    if self.raw.dirs.iter().any(|x| key(x) == key(&d)) {
                        self.notify("Dieser Ordner ist bereits verknüpft");
                    } else {
                        self.raw.dirs.push(d);
                        self.save_raw_settings();
                        self.raw.reindex(ctx);
                    }
                }
            }
            Some("reindex") => self.raw.reindex(ctx),
            Some("editor") => {
                let mut dlg =
                    rfd::FileDialog::new().set_title("Programm zum Bearbeiten von RAW-Dateien");
                if cfg!(windows) {
                    dlg = dlg.add_filter("Programm", &["exe"]);
                }
                if let Some(f) = dlg.pick_file() {
                    self.raw.editor = Some(f);
                    self.save_raw_settings();
                }
            }
            Some("default_editor") => {
                self.raw.editor = None;
                self.save_raw_settings();
            }
            _ => {}
        }
    }
}
