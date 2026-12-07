//! RAW-Ordner verknüpfen und die RAW-Datei zu einem Foto zum Bearbeiten öffnen.
//!
//! RAW-Ordner werden meist einem Bibliotheksordner zugeordnet (Rechtsklick auf
//! den Ordner in der Seitenleiste). Ihre RAW-Dateien haben für Fotos aus diesem
//! Ordner Vorrang; gefunden wird aber in allen verknüpften Ordnern.

use super::views::root_label;
use super::*;
use eframe::egui::RichText;
use phototool::raw::{self, RawIndex, RawLink};
use std::path::Path;

/// Einstellungen und Index der RAW-Ordner.
pub struct RawState {
    /// Verknüpfte RAW-Ordner (je Bibliotheksordner oder für alle)
    pub links: Vec<RawLink>,
    /// Bearbeitungsprogramm (None = Standardprogramm des Systems)
    pub editor: Option<PathBuf>,
    index: Arc<RawIndex>,
    job: Option<JoinHandle<RawIndex>>,
    /// Ordner haben sich während des Einlesens geändert → danach erneut einlesen
    again: bool,
    /// Zwischenspeicher: Foto-ID → gefundene RAW-Datei
    lookup: RefCell<HashMap<i64, Option<PathBuf>>>,
    pub window: bool,
    /// Ergebnis des nächsten Einlesens melden (vom Nutzer ausgelöst, nicht beim Start)
    announce: bool,
    /// Für Neuzeichnen nach dem Einlesen im Hintergrund
    ctx: egui::Context,
}

impl RawState {
    pub fn load(db: &Db, ctx: &egui::Context) -> Self {
        Self {
            ctx: ctx.clone(),
            announce: false,
            links: raw::parse_links(&db.setting("raw_dirs").unwrap_or_default()),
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
    pub fn reindex(&mut self) {
        if self.job.is_some() {
            self.again = true;
            return;
        }
        if self.links.is_empty() {
            self.index = Arc::new(RawIndex::default());
            self.forget();
            return;
        }
        let dirs = raw::link_dirs(&self.links);
        let ctx = self.ctx.clone();
        self.job = Some(std::thread::spawn(move || {
            let idx = RawIndex::build(&dirs);
            ctx.request_repaint();
            idx
        }));
    }

    /// Fertigen Index übernehmen. Liefert die Anzahl, wenn gerade fertig geworden.
    pub fn poll(&mut self) -> Option<usize> {
        if !self.job.as_ref().is_some_and(|h| h.is_finished()) {
            return None;
        }
        let idx = self.job.take()?.join().ok()?;
        if std::mem::take(&mut self.again) {
            self.reindex();
            return None;
        }
        let n = idx.len();
        self.index = Arc::new(idx);
        self.forget();
        Some(n)
    }

    /// RAW-Datei zu einem Foto (zwischengespeichert).
    pub fn find(&self, m: &Photo) -> Option<PathBuf> {
        if let Some(r) = self.lookup.borrow().get(&m.id) {
            return r.clone();
        }
        let prefer = raw::dirs_for_root(&self.links, m.root_id);
        let r = self.index.find_preferring(Path::new(&m.path), &prefer);
        self.lookup.borrow_mut().insert(m.id, r.clone());
        r
    }

    /// Verknüpfungen eines Bibliotheksordners: (Index in `links`, Ordner).
    pub fn for_root(&self, root: i64) -> Vec<(usize, PathBuf)> {
        self.links
            .iter()
            .enumerate()
            .filter(|(_, l)| l.root == Some(root))
            .map(|(i, l)| (i, l.dir.clone()))
            .collect()
    }
}

impl App {
    fn save_raw_settings(&mut self) {
        let dirs = raw::join_links(&self.raw.links);
        self.save_setting("raw_dirs", &dirs);
        let ed = self
            .raw
            .editor
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        self.save_setting("raw_editor", &ed);
    }

    /// Ordner wählen und als RAW-Ordner verknüpfen – für einen Bibliotheksordner
    /// (`root`) oder für alle.
    pub(super) fn link_raw_dir(&mut self, root: Option<i64>) {
        let root_path = root.and_then(|r| {
            self.roots
                .iter()
                .find(|x| x.id == r)
                .map(|x| x.path.clone())
        });
        let mut dlg = rfd::FileDialog::new().set_title(match &root_path {
            Some(p) => format!("RAW-Ordner für „{}“ wählen", root_label(p)),
            None => "RAW-Ordner verknüpfen".to_string(),
        });
        // Startpunkt: neben dem Bibliotheksordner (RAWs liegen oft parallel)
        if let Some(parent) = root_path.as_deref().and_then(|p| Path::new(p).parent()) {
            dlg = dlg.set_directory(parent);
        }
        let Some(d) = dlg.pick_folder() else { return };
        let key = |p: &Path| p.to_string_lossy().to_lowercase();
        if self
            .raw
            .links
            .iter()
            .any(|l| l.root == root && key(&l.dir) == key(&d))
        {
            self.notify("Dieser RAW-Ordner ist bereits verknüpft");
            return;
        }
        let name = d
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| d.display().to_string());
        self.raw.links.push(RawLink { root, dir: d });
        self.save_raw_settings();
        self.raw.announce = true;
        self.raw.reindex();
        self.notify(match &root_path {
            Some(p) => format!(
                "RAW-Ordner „{name}“ mit „{}“ verknüpft – wird eingelesen …",
                root_label(p)
            ),
            None => format!("RAW-Ordner „{name}“ verknüpft – wird eingelesen …"),
        });
    }

    /// Bibliotheksordner entfernt: seine RAW-Verknüpfungen gleich mit.
    pub(super) fn drop_raw_links_of(&mut self, root: i64) {
        let before = self.raw.links.len();
        self.raw.links.retain(|l| l.root != Some(root));
        if self.raw.links.len() != before {
            self.save_raw_settings();
            self.raw.reindex();
        }
    }

    /// Verknüpfung lösen (Index in `links`).
    pub(super) fn unlink_raw_dir(&mut self, index: usize) {
        if index < self.raw.links.len() {
            let l = self.raw.links.remove(index);
            self.save_raw_settings();
            self.raw.reindex();
            self.notify(format!("Verknüpfung mit {} gelöst", l.dir.display()));
        }
    }

    pub(super) fn poll_raw_index(&mut self) {
        if let Some(n) = self.raw.poll() {
            if std::mem::take(&mut self.raw.announce) {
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
            .filter_map(|id| self.meta.get(id))
            .filter_map(|m| self.raw.find(m))
            .collect();
        if found.is_empty() {
            self.notify_err(if self.raw.links.is_empty() {
                "Keine RAW-Datei gefunden – Rechtsklick auf den Ordner in der Seitenleiste > „RAW-Ordner verknüpfen …“"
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
        let found = self.raw.find(m);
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
                } else if self.raw.for_root(m.root_id).is_empty() {
                    "kein RAW-Ordner verknüpft"
                } else {
                    "keine passende RAW-Datei"
                };
                ui.label(RichText::new(text).weak().size(12.0));
                if ui
                    .small_button("➕")
                    .on_hover_text("RAW-Ordner für diesen Bibliotheksordner verknüpfen")
                    .clicked()
                {
                    actions.push(Action::LinkRaw(Some(m.root_id)));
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
                if self.raw.links.is_empty() {
                    ui.label(RichText::new("Noch kein Ordner verknüpft.").weak());
                }
                for (i, l) in self.raw.links.iter().enumerate() {
                    let d = &l.dir;
                    let for_root = match l.root {
                        Some(r) => self
                            .roots
                            .iter()
                            .find(|x| x.id == r)
                            .map(|x| format!("FÜR {}", root_label(&x.path).to_uppercase()))
                            .unwrap_or_else(|| "ORDNER ENTFERNT".into()),
                        None => "FÜR ALLE ORDNER".into(),
                    };
                    ui.horizontal(|ui| {
                        if ui.small_button("✖").on_hover_text("Verknüpfung lösen").clicked() {
                            remove = Some(i);
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new(for_root).monospace().size(10.5).weak());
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
                    });
                }
                ui.label(
                    RichText::new(
                        "Tipp: Rechtsklick auf einen Ordner in der Seitenleiste > „RAW-Ordner verknüpfen …“ \
                         ordnet den RAW-Ordner genau diesem Ordner zu.",
                    )
                    .size(11.5)
                    .weak(),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("➕ Ordner für alle verknüpfen …")
                        .on_hover_text("RAW-Ordner, der für Fotos aus allen Bibliotheksordnern durchsucht wird")
                        .clicked()
                    {
                        todo = Some("add");
                    }
                    if !self.raw.links.is_empty()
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
                    } else if self.raw.links.is_empty() {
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
            self.unlink_raw_dir(i);
        }
        match todo {
            Some("add") => self.link_raw_dir(None),
            Some("reindex") => {
                self.raw.announce = true;
                self.raw.reindex();
            }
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
