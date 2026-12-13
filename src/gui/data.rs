//! Fenster „Daten & Speicherort“: Datenbank exportieren/importieren und den
//! Speicherort der Bibliothek (Datenbank + Vorschaubilder) ändern.

use super::*;
use eframe::egui::RichText;
use phototool::db::ImportInfo;
use phototool::library::{self, LibSource, MoveProgress};
use phototool::util::{format_unix, human_bytes};
use std::path::Path;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MoveMode {
    /// Datenbank + Vorschaubilder kopieren, dann dort weiterarbeiten
    Copy,
    /// Am Zielort liegt schon eine Bibliothek – diese verwenden
    UseExisting,
    /// Leer neu beginnen
    Fresh,
}

enum Task {
    Export(JoinHandle<Result<PathBuf, String>>),
    Move(Arc<MoveProgress>, PathBuf, JoinHandle<Result<(), String>>),
    Import(JoinHandle<Result<(), String>>),
}

pub struct DataWindow {
    /// (Datenbank-Bytes, Vorschaubild-Dateien, Vorschaubild-Bytes) – wird im Hintergrund ermittelt
    sizes: Arc<Mutex<Option<(u64, u64, u64)>>>,
    new_dir: Option<PathBuf>,
    mode: MoveMode,
    import: Option<(PathBuf, ImportInfo)>,
    task: Option<Task>,
    message: Option<(bool, String)>,
}

impl DataWindow {
    pub fn new(lib: &Library) -> Self {
        let sizes = Arc::new(Mutex::new(None));
        let (s, dir) = (sizes.clone(), lib.dir.clone());
        std::thread::spawn(move || {
            let db = ["", "-wal"]
                .iter()
                .filter_map(|ext| std::fs::metadata(dir.join(format!("library.sqlite{ext}"))).ok())
                .map(|m| m.len())
                .sum();
            let (files, bytes) = library::dir_size(&dir.join("thumbs"));
            *s.lock().unwrap() = Some((db, files, bytes));
        });
        Self {
            sizes,
            new_dir: None,
            mode: MoveMode::Copy,
            import: None,
            task: None,
            message: None,
        }
    }
}

/// Startet Phototool mit denselben Argumenten neu und schließt dieses Fenster.
fn restart(ctx: &egui::Context) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .spawn();
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

fn stamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_unix(now).replace([' ', ':'], "-")
}

impl App {
    fn busy_reason(&self) -> Option<&'static str> {
        if self.scan.is_some() {
            Some("Während eines Scans nicht möglich")
        } else if self.export.is_some() {
            Some("Während eines Exports nicht möglich")
        } else if self.bg_job.is_some() {
            Some("Während einer Hintergrundaufgabe nicht möglich")
        } else {
            None
        }
    }

    pub(super) fn data_window(&mut self, ctx: &egui::Context) {
        if self.data_win.is_none() {
            return;
        }
        self.poll_data_task(ctx);
        let busy = self.busy_reason();
        let lib = self.lib.clone();
        let Some(w) = &mut self.data_win else { return };
        let mut open = true;
        let mut todo: Option<&'static str> = None;
        egui::Window::new("Daten & Speicherort")
            .id(egui::Id::new("data_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                let running = w.task.is_some();
                // ---------------------------------------------------- Speicherort
                theme::section(ui, "Speicherort");
                ui.add(
                    egui::Label::new(RichText::new(lib.dir.display().to_string()).monospace())
                        .wrap(),
                );
                ui.label(
                    RichText::new(match lib.source {
                        LibSource::Default => "Standardordner",
                        LibSource::Configured => "Selbst gewählt",
                        LibSource::CommandLine => {
                            "Per --library / PHOTOTOOL_LIBRARY festgelegt – hier nicht änderbar"
                        }
                    })
                    .weak()
                    .size(12.0),
                );
                match *w.sizes.lock().unwrap() {
                    Some((db, files, bytes)) => ui.label(format!(
                        "Datenbank {} · Vorschaubilder {} Dateien, {}",
                        human_bytes(db),
                        fmt_count(files),
                        human_bytes(bytes)
                    )),
                    None => ui.label(RichText::new("Größe wird ermittelt …").weak()),
                };
                ui.horizontal_wrapped(|ui| {
                    if ui.button("📂 Im Explorer öffnen").clicked() {
                        todo = Some("reveal");
                    }
                    let can = lib.source != LibSource::CommandLine && !running && busy.is_none();
                    if ui
                        .add_enabled(can, egui::Button::new("Ändern …"))
                        .on_disabled_hover_text(busy.unwrap_or("Nicht möglich"))
                        .clicked()
                    {
                        todo = Some("pick_dir");
                    }
                    if lib.source == LibSource::Configured
                        && ui
                            .add_enabled(!running, egui::Button::new("Standard wiederherstellen"))
                            .on_hover_text("Beim nächsten Start den Standardordner verwenden")
                            .clicked()
                    {
                        todo = Some("reset_dir");
                    }
                });
                if let Some(nd) = &w.new_dir {
                    let exists = library::has_library(nd);
                    ui.add_space(4.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.label(RichText::new(format!("Neuer Ort: {}", nd.display())).strong());
                        if exists {
                            ui.radio_value(
                                &mut w.mode,
                                MoveMode::UseExisting,
                                "Die dort vorhandene Bibliothek verwenden",
                            );
                        } else {
                            ui.radio_value(
                                &mut w.mode,
                                MoveMode::Copy,
                                "Bibliothek dorthin kopieren (empfohlen) – Kategorien, Orte, Vorschaubilder",
                            );
                            ui.radio_value(&mut w.mode, MoveMode::Fresh, "Mit leerer Bibliothek neu beginnen");
                        }
                        ui.label(
                            RichText::new("Der alte Ordner bleibt unverändert und kann danach von Hand gelöscht werden.")
                                .weak()
                                .size(12.0),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!running, egui::Button::new(RichText::new("Übernehmen & neu starten").strong()))
                                .clicked()
                            {
                                todo = Some("apply_dir");
                            }
                            if ui.add_enabled(!running, egui::Button::new("Abbrechen")).clicked() {
                                todo = Some("cancel_dir");
                            }
                        });
                    });
                }
                if let Some(Task::Move(p, _, _)) = &w.task {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!(
                            "Kopiere … {} Dateien, {}",
                            fmt_count(p.files.load(Ordering::Relaxed)),
                            human_bytes(p.bytes.load(Ordering::Relaxed))
                        ));
                        if ui.button("Abbrechen").clicked() {
                            p.cancel.store(true, Ordering::Relaxed);
                        }
                    });
                    ctx.request_repaint_after(Duration::from_millis(200));
                }

                // ---------------------------------------------------- Datenbank
                theme::section(ui, "Datenbank");
                ui.label(
                    RichText::new(
                        "Enthält Ordner, Kategorien, Unterkategorien, Orte, Sterne und Farben. \
                         Vorschaubilder sind nicht enthalten – sie entstehen bei Bedarf neu.",
                    )
                    .weak()
                    .size(12.0),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!running, egui::Button::new("⬆ Exportieren …"))
                        .on_hover_text("Sicherung als .sqlite-Datei speichern")
                        .clicked()
                    {
                        todo = Some("export");
                    }
                    if ui
                        .add_enabled(!running && busy.is_none(), egui::Button::new("⬇ Importieren …"))
                        .on_hover_text("Eine exportierte Datenbank einspielen (ersetzt die aktuelle)")
                        .on_disabled_hover_text(busy.unwrap_or("Bitte warten"))
                        .clicked()
                    {
                        todo = Some("pick_import");
                    }
                });
                if let Some((file, info)) = &w.import {
                    ui.add_space(4.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.label(RichText::new(format!("Import: {}", file.display())).strong());
                        ui.label(format!(
                            "{} Fotos in {} Ordnern · {} Kategorien · {} Unterkategorien · {} Orte",
                            fmt_count(info.photos),
                            fmt_count(info.roots),
                            fmt_count(info.categories),
                            fmt_count(info.subcategories),
                            fmt_count(info.places)
                        ));
                        ui.label(
                            RichText::new(
                                "Die aktuelle Datenbank wird vorher im Bibliotheksordner unter „backups“ gesichert \
                                 und dann ersetzt. Phototool startet dafür neu.",
                            )
                            .color(ui.visuals().warn_fg_color)
                            .size(12.0),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!running, egui::Button::new(RichText::new("Importieren & neu starten").strong()))
                                .clicked()
                            {
                                todo = Some("do_import");
                            }
                            if ui.add_enabled(!running, egui::Button::new("Abbrechen")).clicked() {
                                todo = Some("cancel_import");
                            }
                        });
                    });
                }
                if matches!(w.task, Some(Task::Export(_) | Task::Import(_))) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Datenbank wird gesichert …");
                    });
                    ctx.request_repaint_after(Duration::from_millis(200));
                }
                if let Some((ok, msg)) = &w.message {
                    ui.add_space(6.0);
                    let col = if *ok {
                        ui.visuals().text_color()
                    } else {
                        ui.visuals().error_fg_color
                    };
                    ui.add(egui::Label::new(RichText::new(msg).color(col)).wrap());
                }
            });
        if !open && self.data_win.as_ref().is_some_and(|w| w.task.is_none()) {
            self.data_win = None;
            return;
        }
        if let Some(t) = todo {
            self.data_action(ctx, t);
        }
    }

    fn data_action(&mut self, ctx: &egui::Context, what: &str) {
        let lib = self.lib.clone();
        if what == "reveal" {
            self.reveal(&lib.dir.to_string_lossy());
            return;
        }
        let Some(w) = &mut self.data_win else { return };
        w.message = None;
        match what {
            "pick_dir" => {
                if let Some(d) = rfd::FileDialog::new()
                    .set_title("Neuen Speicherort für die Bibliothek wählen")
                    .pick_folder()
                {
                    w.mode = if library::has_library(&d) {
                        MoveMode::UseExisting
                    } else {
                        MoveMode::Copy
                    };
                    w.new_dir = Some(d);
                }
            }
            "cancel_dir" => w.new_dir = None,
            "reset_dir" => match library::set_configured_dir(None) {
                Ok(()) => restart(ctx),
                Err(e) => w.message = Some((false, format!("{e:#}"))),
            },
            "apply_dir" => {
                let Some(nd) = w.new_dir.clone() else { return };
                match w.mode {
                    MoveMode::UseExisting | MoveMode::Fresh => {
                        let r = std::fs::create_dir_all(&nd)
                            .map_err(anyhow::Error::from)
                            .and_then(|_| library::set_configured_dir(Some(&nd)));
                        match r {
                            Ok(()) => restart(ctx),
                            Err(e) => w.message = Some((false, format!("{e:#}"))),
                        }
                    }
                    MoveMode::Copy => {
                        let p = Arc::new(MoveProgress::default());
                        let (p2, nd2) = (p.clone(), nd.clone());
                        let h = std::thread::spawn(move || {
                            library::copy_library(&lib, &nd2, &p2).map_err(|e| format!("{e:#}"))
                        });
                        w.task = Some(Task::Move(p, nd, h));
                    }
                }
            }
            "export" => {
                let name = format!("phototool-{}.sqlite", &stamp()[..10]);
                if let Some(dest) = rfd::FileDialog::new()
                    .set_title("Datenbank exportieren")
                    .set_file_name(&name)
                    .add_filter("SQLite-Datenbank", &["sqlite", "db"])
                    .save_file()
                {
                    let src = lib.db_path();
                    // Eigene Verbindung im Hintergrund – die Oberfläche bleibt bedienbar
                    let h = std::thread::spawn(move || {
                        Db::open(&src)
                            .and_then(|db| db.backup_to(&dest))
                            .map(|_| dest)
                            .map_err(|e| format!("{e:#}"))
                    });
                    w.task = Some(Task::Export(h));
                }
            }
            "pick_import" => {
                if let Some(f) = rfd::FileDialog::new()
                    .set_title("Datenbank importieren")
                    .add_filter("SQLite-Datenbank", &["sqlite", "db"])
                    .pick_file()
                {
                    if same_file(&f, &lib.db_path()) {
                        w.message =
                            Some((false, "Das ist die aktuell verwendete Datenbank.".into()));
                    } else {
                        match Db::check_file(&f) {
                            Ok(info) => w.import = Some((f, info)),
                            Err(e) => w.message = Some((false, format!("{e:#}"))),
                        }
                    }
                }
            }
            "cancel_import" => w.import = None,
            "do_import" => {
                let Some((file, _)) = w.import.clone() else {
                    return;
                };
                let (src, backup) = (
                    lib.db_path(),
                    lib.backups_dir()
                        .join(format!("library-{}.sqlite", stamp())),
                );
                let h = std::thread::spawn(move || {
                    (|| -> Result<()> {
                        Db::open(&src)?.backup_to(&backup)?;
                        lib.schedule_import(&file)
                    })()
                    .map_err(|e| format!("{e:#}"))
                });
                w.task = Some(Task::Import(h));
            }
            _ => {}
        }
    }

    fn poll_data_task(&mut self, ctx: &egui::Context) {
        let Some(w) = &mut self.data_win else { return };
        let finished = match &w.task {
            Some(Task::Export(h)) => h.is_finished(),
            Some(Task::Move(_, _, h)) => h.is_finished(),
            Some(Task::Import(h)) => h.is_finished(),
            None => false,
        };
        if !finished {
            return;
        }
        match w.task.take() {
            Some(Task::Export(h)) => {
                w.message = Some(match h.join() {
                    Ok(Ok(p)) => (true, format!("✔ Exportiert nach {}", p.display())),
                    Ok(Err(e)) => (false, e),
                    Err(_) => (false, "Export abgestürzt".into()),
                });
            }
            Some(Task::Move(_, nd, h)) => match h.join() {
                Ok(Ok(())) => match library::set_configured_dir(Some(&nd)) {
                    Ok(()) => restart(ctx),
                    Err(e) => w.message = Some((false, format!("{e:#}"))),
                },
                Ok(Err(e)) => {
                    w.message = Some((
                        false,
                        format!("{e} – der bisherige Speicherort bleibt aktiv."),
                    ))
                }
                Err(_) => w.message = Some((false, "Kopieren abgestürzt".into())),
            },
            Some(Task::Import(h)) => match h.join() {
                Ok(Ok(())) => restart(ctx),
                Ok(Err(e)) => w.message = Some((false, e)),
                Err(_) => w.message = Some((false, "Import abgestürzt".into())),
            },
            None => {}
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}
