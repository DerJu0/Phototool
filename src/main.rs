mod gui;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use phototool::db::{Db, Filter};
use phototool::export::{export, ExportMode, ExportProgress, ExportSource};
use phototool::library::Library;
use phototool::scanner::{self, ScanProgress};
use phototool::thumbs::ThumbCache;
use phototool::util::{fmt_count, human_bytes};
use rayon::prelude::*;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(
    name = "phototool",
    version = env!("APP_VERSION"),
    about = "Schnelles Foto-Kategorisierungs-Tool für sehr große Fotoordner",
    long_about = "Ohne Befehl startet die grafische Oberfläche."
)]
struct Cli {
    /// Ordner für Datenbank und Thumbnail-Cache (Standard: %LOCALAPPDATA%\Phototool\data).
    /// Tipp: auf eine SSD legen.
    #[arg(long, global = true, env = "PHOTOTOOL_LIBRARY")]
    library: Option<PathBuf>,

    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Grafische Oberfläche starten (Standard)
    Gui,
    /// Fotoordner zur Bibliothek hinzufügen
    Add { path: PathBuf },
    /// Alle Fotoordner (inkrementell) scannen
    Scan {
        /// Anzahl paralleler Threads (bei einzelner HDD sind 2–4 oft schneller)
        #[arg(short, long)]
        threads: Option<usize>,
    },
    /// Alle fehlenden Thumbnails vorab erzeugen (z. B. über Nacht)
    Thumbs {
        #[arg(short, long)]
        threads: Option<usize>,
    },
    /// Statistik der Bibliothek anzeigen
    Stats,
    /// Kategorien auflisten (oder mit --add anlegen)
    Categories {
        /// Neue Kategorie anlegen – mit Schrägstrich als Unterkategorie, z. B. "Tiere/Katze"
        #[arg(long)]
        add: Option<String>,
    },
    /// Unterkategorien (früher „Tags“) auflisten
    Tags,
    /// Allen Suchtreffern einen Tag geben, z. B.: phototool tag Natur "pfad:wandern"
    Tag {
        /// Name des Tags
        name: String,
        /// Suchanfrage (Syntax wie in der Oberfläche)
        query: String,
        /// Tag entfernen statt hinzufügen
        #[arg(long)]
        remove: bool,
    },
    /// Datenbank als Sicherung exportieren, z. B.: phototool export-db D:\Sicherung\fotos.sqlite
    ExportDb { file: PathBuf },
    /// Exportierte Datenbank einspielen (ersetzt die aktuelle; vorher Phototool schließen)
    ImportDb { file: PathBuf },
    /// Speicherort der Bibliothek anzeigen oder ändern (wirkt ab dem nächsten Start)
    Location {
        /// Neuer Ordner (leer = nur anzeigen). Die Daten werden dorthin kopiert.
        dir: Option<PathBuf>,
        /// Zurück zum Standardordner
        #[arg(long)]
        reset: bool,
    },
    /// Gespeicherte Orte auflisten (oder mit --add anlegen)
    Places {
        /// Neuen Ort anlegen, z. B. --add "Nürburgring" --coords "50.3356, 6.9475"
        #[arg(long, requires = "coords")]
        add: Option<String>,
        /// Koordinaten "Breite, Länge"
        #[arg(long)]
        coords: Option<String>,
    },
    /// Allen Suchtreffern einen Ort geben, z. B.: phototool locate Nürburgring "pfad:Rennen"
    Locate {
        /// Name eines gespeicherten Orts oder Koordinaten "50.33, 6.94"
        place: String,
        /// Suchanfrage (Syntax wie in der Oberfläche)
        query: String,
        /// Manuellen Ort entfernen statt setzen (EXIF-Position beim nächsten Scan)
        #[arg(long)]
        clear: bool,
    },
    /// RAW-Ordner verknüpfen und RAW-Dateien zu Fotos finden,
    /// z. B.: phototool raw --add D:\RAW   ·   phototool raw "pfad:urlaub" --open
    Raw {
        /// Suchanfrage: zu den Treffern die RAW-Dateien ausgeben (leer = Einstellungen zeigen)
        query: Option<String>,
        /// RAW-Ordner verknüpfen
        #[arg(long)]
        add: Option<PathBuf>,
        /// … für diesen Bibliotheksordner (ohne: für alle Ordner)
        #[arg(long = "for", requires = "add")]
        for_: Option<PathBuf>,
        /// Verknüpfung eines RAW-Ordners entfernen
        #[arg(long)]
        remove: Option<PathBuf>,
        /// Bearbeitungsprogramm (.exe); "" = Standardprogramm
        #[arg(long)]
        editor: Option<String>,
        /// Gefundene RAW-Dateien im Bearbeitungsprogramm öffnen
        #[arg(long)]
        open: bool,
        /// Maximal so viele Fotos
        #[arg(short, long, default_value_t = 100)]
        limit: usize,
    },
    /// Mit dem MariaDB-/MySQL-Server abgleichen (einrichten unter ⚙ → Synchronisierung)
    Sync,
    /// Fotos suchen und Pfade ausgeben, z. B.: phototool search "kamera:sony #natur"
    Search {
        query: String,
        /// Maximal so viele Treffer ausgeben
        #[arg(short, long, default_value_t = 100)]
        limit: usize,
    },
    /// Doppelte Fotos finden (identisch und ähnlich) und auflisten
    Duplicates {
        /// Nur bit-identische Dateien suchen
        #[arg(long)]
        exact_only: bool,
        /// Toleranz für ähnliche Bilder (0–8)
        #[arg(long, default_value_t = 5)]
        distance: u32,
        #[arg(short, long)]
        threads: Option<usize>,
    },
    /// Suchtreffer in einen Ordner kopieren, z. B.: phototool copy "#natur" --to E:\Auswahl
    Copy {
        /// Suchanfrage (Syntax wie in der Oberfläche)
        query: String,
        /// Zielordner
        #[arg(short, long)]
        to: PathBuf,
        /// Dateien verschieben statt kopieren
        #[arg(long = "move")]
        move_files: bool,
        /// Unterordner pro Jahr anlegen
        #[arg(long)]
        by_year: bool,
    },
    /// Kategorie oder Tag als Ordnerstruktur exportieren: <ZIEL>/<Name>/<Jahr>/
    Export {
        /// Name der Kategorie
        #[arg(short, long, conflicts_with = "tag", required_unless_present = "tag")]
        category: Option<String>,
        /// Name des Tags (statt Kategorie)
        #[arg(long)]
        tag: Option<String>,
        /// Zielordner
        #[arg(short, long)]
        to: PathBuf,
        /// Dateien verschieben statt kopieren
        #[arg(long = "move")]
        move_files: bool,
        /// Keine Jahres-Unterordner anlegen
        #[arg(long)]
        flat: bool,
    },
}

/// Wurde die GUI per Doppelklick gestartet, gehört das Konsolenfenster nur uns –
/// dann wird es geschlossen. Aus einem Terminal gestartet bleibt es unangetastet.
#[cfg(windows)]
fn hide_own_console() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    unsafe {
        let mut pids = [0u32; 2];
        if GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) == 1 {
            FreeConsole();
        }
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("Fehler: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let lib = Library::resolve(cli.library)?;
    match cli.cmd.unwrap_or(Cmd::Gui) {
        Cmd::Gui => {
            #[cfg(windows)]
            hide_own_console();
            gui::run(lib)
        }
        Cmd::Add { path } => {
            if !path.is_dir() {
                bail!("{} ist kein Ordner", path.display());
            }
            let db = Db::open(&lib.db_path())?;
            db.add_root(&path)?;
            println!(
                "Hinzugefügt: {}  – jetzt `phototool scan` ausführen.",
                path.display()
            );
            Ok(())
        }
        Cmd::Scan { threads } => cmd_scan(&lib, threads.unwrap_or_else(scanner::default_threads)),
        Cmd::Thumbs { threads } => {
            cmd_thumbs(&lib, threads.unwrap_or_else(scanner::default_threads))
        }
        Cmd::Sync => {
            let r = phototool::sync::sync_library(&lib.db_path())?;
            println!("Synchronisiert: {}", r.summary());
            Ok(())
        }
        Cmd::Stats => {
            let db = Db::open(&lib.db_path())?;
            let s = db.stats()?;
            println!("Bibliothek:       {}", lib.dir.display());
            println!("Fotos:            {}", fmt_count(s.photos));
            println!("Datenmenge:       {}", human_bytes(s.bytes));
            println!("Mit EXIF-Datum:   {}", fmt_count(s.with_exif_date));
            println!("Unkategorisiert:  {}", fmt_count(s.uncategorized));
            println!("Ohne Ort:         {}", fmt_count(s.no_location));
            println!("Ordner:");
            for r in db.roots()? {
                println!(
                    "  {} – {} Fotos, zuletzt gescannt: {}",
                    r.path,
                    fmt_count(r.count),
                    r.last_scan.as_deref().unwrap_or("nie")
                );
            }
            Ok(())
        }
        Cmd::Categories { add } => {
            let mut db = Db::open(&lib.db_path())?;
            if let Some(name) = add {
                if name.contains(['/', '›']) {
                    // "Tiere/Katze": Hauptkategorie bei Bedarf anlegen, dann Unterkategorie
                    if db.tag_by_name(&name)?.is_some() {
                        bail!("Unterkategorie „{name}“ gibt es bereits");
                    }
                    db.resolve_subcategory(&name)?;
                } else {
                    db.create_category(&name)?;
                }
            }
            let subs = db.tags()?;
            for c in db.categories()? {
                let key = c
                    .hotkey
                    .map(|k| format!("[{k}]"))
                    .unwrap_or_else(|| "   ".into());
                println!("{key} {} ({})", c.name, fmt_count(c.count));
                for t in subs.iter().filter(|t| t.parent == Some(c.id)) {
                    println!("      └ {} ({})", t.name, fmt_count(t.count));
                }
            }
            let loose: Vec<_> = subs.iter().filter(|t| t.parent.is_none()).collect();
            if !loose.is_empty() {
                println!("    Ohne Hauptkategorie:");
                for t in loose {
                    println!("      └ {} ({})", t.name, fmt_count(t.count));
                }
            }
            Ok(())
        }
        Cmd::ExportDb { file } => {
            Db::open(&lib.db_path())?.backup_to(&file)?;
            println!("Datenbank exportiert nach {}", file.display());
            Ok(())
        }
        Cmd::ImportDb { file } => {
            let info = Db::check_file(&file)?;
            let backup = lib.backups_dir().join(format!(
                "library-{}.sqlite",
                phototool::util::format_unix(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_secs() as i64
                )
                .replace([' ', ':'], "-")
            ));
            Db::open(&lib.db_path())?.backup_to(&backup)?;
            lib.schedule_import(&file)?;
            lib.apply_pending_import()?;
            println!(
                "Importiert: {} Fotos, {} Kategorien, {} Orte. Bisherige Datenbank gesichert: {}",
                fmt_count(info.photos),
                fmt_count(info.categories),
                fmt_count(info.places),
                backup.display()
            );
            Ok(())
        }
        Cmd::Location { dir, reset } => {
            use phototool::library::{self, LibSource};
            if reset {
                library::set_configured_dir(None)?;
                println!(
                    "Ab dem nächsten Start: Standardordner {}",
                    library::default_dir()?.display()
                );
            } else if let Some(d) = dir {
                if lib.source == LibSource::CommandLine {
                    bail!("Der Speicherort ist per --library/PHOTOTOOL_LIBRARY festgelegt");
                }
                if library::has_library(&d) {
                    println!("Vorhandene Bibliothek in {} wird verwendet.", d.display());
                } else {
                    let p = library::MoveProgress::default();
                    library::copy_library(&lib, &d, &p)?;
                    println!(
                        "Kopiert: Datenbank + {} Dateien ({}). Der alte Ordner {} bleibt erhalten.",
                        fmt_count(p.files.load(std::sync::atomic::Ordering::Relaxed)),
                        phototool::util::human_bytes(
                            p.bytes.load(std::sync::atomic::Ordering::Relaxed)
                        ),
                        lib.dir.display()
                    );
                }
                library::set_configured_dir(Some(&d))?;
                println!("Neuer Speicherort: {}", d.display());
            } else {
                let how = match lib.source {
                    LibSource::CommandLine => "per --library",
                    LibSource::Configured => "selbst gewählt",
                    LibSource::Default => "Standard",
                };
                println!("{} ({how})", lib.dir.display());
            }
            Ok(())
        }
        Cmd::Places { add, coords } => {
            let db = Db::open(&lib.db_path())?;
            if let (Some(name), Some(c)) = (add, coords) {
                let Some((lat, lon)) = phototool::db::parse_coords(&c) else {
                    bail!("Koordinaten nicht erkannt: {c} (Format: 50.3356, 6.9475)");
                };
                db.create_place(&name, lat, lon)?;
            }
            for p in db.places()? {
                println!(
                    "{} – {:.5}, {:.5} ({} Fotos)",
                    p.name,
                    p.lat,
                    p.lon,
                    fmt_count(p.count)
                );
            }
            Ok(())
        }
        Cmd::Locate {
            place,
            query,
            clear,
        } => {
            let mut db = Db::open(&lib.db_path())?;
            let ids = db.query_ids(&Filter {
                query,
                ..Default::default()
            })?;
            if clear {
                db.clear_location(&ids)?;
                println!(
                    "Manueller Ort von {} Fotos entfernt",
                    fmt_count(ids.len() as u64)
                );
            } else if let Some(p) = db.place_by_name(&place)? {
                db.assign_place(&ids, p.id)?;
                println!("{} → {} Fotos", p.name, fmt_count(ids.len() as u64));
            } else if let Some((lat, lon)) = phototool::db::parse_coords(&place) {
                db.set_location(&ids, lat, lon)?;
                println!(
                    "Standort {lat:.5}, {lon:.5} → {} Fotos",
                    fmt_count(ids.len() as u64)
                );
            } else {
                bail!("Ort „{place}“ gibt es nicht – erst mit `phototool places --add` anlegen");
            }
            Ok(())
        }
        Cmd::Raw {
            query,
            add,
            for_,
            remove,
            editor,
            open,
            limit,
        } => {
            use phototool::raw;
            let db = Db::open(&lib.db_path())?;
            let mut links = raw::parse_links(&db.setting("raw_dirs").unwrap_or_default());
            let roots = db.roots()?;
            let root_name = |id: Option<i64>| match id {
                Some(r) => roots
                    .iter()
                    .find(|x| x.id == r)
                    .map(|x| x.path.clone())
                    .unwrap_or_else(|| "(entfernter Ordner)".into()),
                None => "alle Ordner".into(),
            };
            let for_root = match &for_ {
                Some(f) => {
                    let f = std::path::absolute(f)?.to_string_lossy().to_string();
                    match roots.iter().find(|r| {
                        phototool::db::path_within(&f, &r.path)
                            && phototool::db::path_within(&r.path, &f)
                    }) {
                        Some(r) => Some(r.id),
                        None => bail!("{f} ist kein Bibliotheksordner (siehe `phototool stats`)"),
                    }
                }
                None => None,
            };
            let key = |p: &std::path::Path| p.to_string_lossy().to_lowercase();
            if let Some(d) = add {
                let d = std::path::absolute(&d)?;
                if !d.is_dir() {
                    bail!("Ordner {} gibt es nicht", d.display());
                }
                if !links
                    .iter()
                    .any(|l| l.root == for_root && key(&l.dir) == key(&d))
                {
                    links.push(raw::RawLink {
                        root: for_root,
                        dir: d,
                    });
                }
            }
            if let Some(d) = remove {
                let d = std::path::absolute(&d)?;
                links.retain(|l| key(&l.dir) != key(&d));
            }
            db.set_setting("raw_dirs", &raw::join_links(&links))?;
            if let Some(e) = &editor {
                db.set_setting("raw_editor", e.trim())?;
            }
            let editor = db
                .setting("raw_editor")
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from);
            let Some(query) = query else {
                println!("RAW-Ordner:");
                if links.is_empty() {
                    println!(
                        "  (keine – RAW-Dateien direkt neben den Fotos werden trotzdem gefunden)"
                    );
                }
                for l in &links {
                    println!("  {}  (für {})", l.dir.display(), root_name(l.root));
                }
                println!(
                    "Bearbeiten mit: {}",
                    editor
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "Standardprogramm".into())
                );
                return Ok(());
            };
            let idx = raw::RawIndex::build(&raw::link_dirs(&links));
            let ids = db.query_ids(&Filter {
                query,
                ..Default::default()
            })?;
            let mut found = 0;
            for p in db.get_photos(&ids[..ids.len().min(limit)])? {
                let prefer = raw::dirs_for_root(&links, p.root_id);
                match idx.find_preferring(std::path::Path::new(&p.path), &prefer) {
                    Some(r) => {
                        found += 1;
                        println!("{}  →  {}", p.path, r.display());
                        if open {
                            raw::open(&r, editor.as_deref())?;
                        }
                    }
                    None => println!("{}  →  –", p.path),
                }
            }
            println!(
                "{} von {} Fotos mit RAW-Datei ({} RAW-Dateien in den Ordnern)",
                fmt_count(found),
                fmt_count(ids.len().min(limit) as u64),
                fmt_count(idx.len() as u64)
            );
            Ok(())
        }
        Cmd::Tags => {
            let db = Db::open(&lib.db_path())?;
            for t in db.tags()? {
                println!("#{} ({})", t.name, fmt_count(t.count));
            }
            Ok(())
        }
        Cmd::Tag {
            name,
            query,
            remove,
        } => {
            let mut db = Db::open(&lib.db_path())?;
            let ids = db.query_ids(&Filter {
                query,
                ..Default::default()
            })?;
            let tag = if remove {
                match db.tag_by_name(&name)? {
                    Some(t) => t.id,
                    None => bail!("Unterkategorie „{name}“ gibt es nicht"),
                }
            } else {
                db.resolve_subcategory(&name)?.id
            };
            db.set_tag(&ids, tag, !remove)?;
            if remove {
                db.prune_unused_tags()?;
            }
            println!(
                "Unterkategorie „{name}“ {} {} Fotos",
                if remove {
                    "entfernt von"
                } else {
                    "vergeben an"
                },
                fmt_count(ids.len() as u64)
            );
            Ok(())
        }
        Cmd::Duplicates {
            exact_only,
            distance,
            threads,
        } => {
            use phototool::duplicates::{find_duplicates, DupKind, DupOptions, DupProgress};
            let mut db = Db::open(&lib.db_path())?;
            let cache = ThumbCache::new(lib.thumbs_dir());
            let opts = DupOptions {
                identical: true,
                similar: !exact_only,
                max_distance: distance.min(8),
                threads: threads.unwrap_or_else(scanner::default_threads),
            };
            eprintln!("Suche Duplikate …");
            let groups = find_duplicates(&mut db, &cache, opts, &DupProgress::default())?;
            let mut extra = 0usize;
            for g in &groups {
                let kind = match g.kind {
                    DupKind::Identical => "IDENTISCH".to_string(),
                    DupKind::Similar(d) => format!("ÄHNLICH Δ{d}"),
                };
                println!("[{kind}] {} Dateien", g.ids.len());
                for p in db.get_photos(&g.ids)? {
                    println!("  {:>10}  {}", human_bytes(p.size), p.path);
                }
                extra += g.ids.len() - 1;
            }
            eprintln!(
                "{} Gruppen, {} überzählige Dateien",
                fmt_count(groups.len() as u64),
                fmt_count(extra as u64)
            );
            Ok(())
        }
        Cmd::Copy {
            query,
            to,
            move_files,
            by_year,
        } => {
            let mut db = Db::open(&lib.db_path())?;
            let ids = db.query_ids(&Filter {
                query,
                ..Default::default()
            })?;
            if ids.is_empty() {
                bail!("Keine Fotos gefunden");
            }
            let mode = if move_files {
                ExportMode::Move
            } else {
                ExportMode::Copy
            };
            let s = export(
                &mut db,
                ExportSource::Photos(ids),
                &to,
                mode,
                by_year,
                &ExportProgress::default(),
            )?;
            println!(
                "{} übertragen, {} übersprungen, {} Fehler",
                fmt_count(s.transferred),
                fmt_count(s.skipped),
                s.errors.len()
            );
            for e in s.errors.iter().take(20) {
                eprintln!("  {e}");
            }
            Ok(())
        }
        Cmd::Search { query, limit } => {
            let db = Db::open(&lib.db_path())?;
            let ids = db.query_ids(&Filter {
                query,
                ..Default::default()
            })?;
            let shown = &ids[..ids.len().min(limit)];
            let mut photos = db.get_photos(shown)?;
            let order: std::collections::HashMap<i64, usize> =
                shown.iter().enumerate().map(|(i, id)| (*id, i)).collect();
            photos.sort_by_key(|p| order[&p.id]);
            for p in photos {
                println!(
                    "{}  {}  {}  {}",
                    &p.date[..p.date.len().min(10)],
                    p.camera.as_deref().unwrap_or("-"),
                    p.lens.as_deref().unwrap_or("-"),
                    p.path
                );
            }
            eprintln!("{} Treffer", fmt_count(ids.len() as u64));
            Ok(())
        }
        Cmd::Export {
            category,
            tag,
            to,
            move_files,
            flat,
        } => {
            let mut db = Db::open(&lib.db_path())?;
            let source = if let Some(tag) = tag {
                ExportSource::Tag(
                    db.tag_by_name(&tag)?
                        .with_context(|| format!("Tag „{tag}“ nicht gefunden"))?
                        .id,
                )
            } else {
                let category = category.unwrap_or_default();
                ExportSource::Category(
                    db.category_by_name(&category)?
                        .with_context(|| format!("Kategorie „{category}“ nicht gefunden"))?
                        .id,
                )
            };
            let mode = if move_files {
                ExportMode::Move
            } else {
                ExportMode::Copy
            };
            let progress = ExportProgress::default();
            let s = export(&mut db, source, &to, mode, !flat, &progress)?;
            println!(
                "{} übertragen, {} übersprungen, {} Fehler",
                fmt_count(s.transferred),
                fmt_count(s.skipped),
                s.errors.len()
            );
            for e in s.errors.iter().take(20) {
                eprintln!("  {e}");
            }
            Ok(())
        }
    }
}

fn cmd_scan(lib: &Library, threads: usize) -> Result<()> {
    let mut db = Db::open(&lib.db_path())?;
    let roots = db.roots()?;
    if roots.is_empty() {
        bail!("Keine Ordner in der Bibliothek – zuerst `phototool add <ORDNER>` ausführen");
    }
    let progress = Arc::new(ScanProgress::default());
    let done = Arc::new(AtomicBool::new(false));
    let printer = {
        let (p, done) = (progress.clone(), done.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                let line = match p.phase.load(Ordering::Relaxed) {
                    scanner::PHASE_WALK => format!(
                        "Durchsuche … {} Fotos gefunden",
                        fmt_count(p.found.load(Ordering::Relaxed))
                    ),
                    scanner::PHASE_ANALYZE => format!(
                        "Analysiere {} / {}",
                        fmt_count(p.processed.load(Ordering::Relaxed)),
                        fmt_count(p.to_process.load(Ordering::Relaxed))
                    ),
                    scanner::PHASE_CLEANUP => "Aktualisiere Index …".into(),
                    _ => String::new(),
                };
                eprint!("\r{line:<70}");
                let _ = std::io::stderr().flush();
                std::thread::sleep(Duration::from_millis(500));
            }
        })
    };
    let started = Instant::now();
    let mut failed = false;
    for r in roots {
        eprintln!("\r{:<70}", format!("Scanne {}", r.path));
        match scanner::scan_root(&mut db, &r, threads, &progress) {
            Ok(s) => eprintln!(
                "\r{:<70}",
                format!(
                    "  {} Fotos, {} neu/geändert, {} entfernt, {} Lesefehler",
                    fmt_count(s.found),
                    fmt_count(s.new_or_changed),
                    fmt_count(s.removed),
                    s.errors
                )
            ),
            Err(e) => {
                failed = true;
                eprintln!("\r  Fehler: {e:#}");
            }
        }
    }
    done.store(true, Ordering::Relaxed);
    let _ = printer.join();
    eprintln!(
        "\rFertig in {:.1} s{:<40}",
        started.elapsed().as_secs_f32(),
        ""
    );
    if failed {
        bail!("Mindestens ein Ordner konnte nicht gescannt werden");
    }
    Ok(())
}

fn cmd_thumbs(lib: &Library, threads: usize) -> Result<()> {
    let db = Db::open(&lib.db_path())?;
    let cache = ThumbCache::new(lib.thumbs_dir());
    let files = db.all_files()?;
    let total = files.len() as u64;
    let done = AtomicU64::new(0);
    let created = AtomicU64::new(0);
    let errors = AtomicU64::new(0);
    let started = Instant::now();
    let last_print = std::sync::Mutex::new(Instant::now());
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()?;
    pool.install(|| {
        files.par_iter().for_each(|(_, path, size, mtime)| {
            match cache.ensure(path, *size, *mtime) {
                Ok(true) => {
                    created.fetch_add(1, Ordering::Relaxed);
                }
                Ok(false) => {}
                Err(_) => {
                    errors.fetch_add(1, Ordering::Relaxed);
                }
            }
            let d = done.fetch_add(1, Ordering::Relaxed) + 1;
            if let Ok(mut lp) = last_print.try_lock() {
                if lp.elapsed() > Duration::from_millis(500) || d == total {
                    *lp = Instant::now();
                    let rate = d as f64 / started.elapsed().as_secs_f64().max(0.001);
                    eprint!(
                        "\rThumbnails {} / {}  ({:.0}/s)      ",
                        fmt_count(d),
                        fmt_count(total),
                        rate
                    );
                    let _ = std::io::stderr().flush();
                }
            }
        });
    });
    eprintln!(
        "\rFertig: {} neu erzeugt, {} bereits vorhanden, {} nicht lesbar ({:.1} s)",
        fmt_count(created.load(Ordering::Relaxed)),
        fmt_count(total - created.load(Ordering::Relaxed) - errors.load(Ordering::Relaxed)),
        fmt_count(errors.load(Ordering::Relaxed)),
        started.elapsed().as_secs_f32()
    );
    Ok(())
}
