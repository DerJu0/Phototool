//! Paralleler, inkrementeller Scan eines Fotoordners.
//!
//! 1. **Durchsuchen**: `jwalk` liest Verzeichnisse parallel. Dateien, deren Größe
//!    und Änderungszeit mit dem Index übereinstimmen, werden nicht erneut geöffnet –
//!    ein erneuter Scan von mehreren TB dauert dadurch nur so lange wie das Auflisten.
//! 2. **Analysieren**: Neue/geänderte Dateien werden in Blöcken parallel ausgewertet
//!    (EXIF-Header, Abmessungen) und blockweise in die Datenbank geschrieben.
//! 3. **Aufräumen**: Nicht mehr vorhandene Dateien werden aus dem Index entfernt –
//!    aber nur, wenn der Ordner erreichbar ist (abgesteckte Laufwerke bleiben erhalten).

use crate::db::{Db, NewPhoto, Root, META_VERSION};
use crate::exifinfo::{info_from_exif, read_exif_fast};
use crate::util::{file_kind, format_unix, is_ignored_dir, FileKind};
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

pub const PHASE_IDLE: u8 = 0;
pub const PHASE_WALK: u8 = 1;
pub const PHASE_ANALYZE: u8 = 2;
pub const PHASE_CLEANUP: u8 = 3;

/// Wird im Hintergrund aktualisiert und von GUI/CLI gelesen.
#[derive(Default)]
pub struct ScanProgress {
    pub phase: AtomicU8,
    pub current_root: Mutex<String>,
    pub found: AtomicU64,
    pub to_process: AtomicU64,
    pub processed: AtomicU64,
    pub errors: AtomicU64,
    pub cancel: AtomicBool,
}

impl ScanProgress {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Default, Clone)]
pub struct ScanStats {
    pub found: u64,
    pub new_or_changed: u64,
    pub removed: u64,
    pub errors: u64,
}

/// Anzahl Dateien, die pro Block analysiert und gespeichert werden.
const BATCH: usize = 1000;

pub fn default_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 16)
}

pub fn scan_root(
    db: &mut Db,
    root: &Root,
    threads: usize,
    progress: &ScanProgress,
) -> Result<ScanStats> {
    let root_path = Path::new(&root.path);
    if !root_path.is_dir() {
        bail!(
            "Ordner nicht erreichbar (Laufwerk getrennt?): {}",
            root.path
        );
    }
    *progress.current_root.lock().unwrap() = root.path.clone();
    for c in [&progress.found, &progress.to_process, &progress.processed] {
        c.store(0, Ordering::Relaxed);
    }
    progress.phase.store(PHASE_WALK, Ordering::Relaxed);

    let mut index = db.load_index(root.id)?;
    let mut stats = ScanStats::default();
    let mut work: Vec<(String, u64, i64)> = Vec::new();

    let walker = jwalk::WalkDir::new(root_path)
        .skip_hidden(false)
        .follow_links(false)
        .parallelism(jwalk::Parallelism::RayonNewPool(threads))
        .process_read_dir(|depth, _path, _state, children| {
            // depth == None: Wurzelordner selbst – nie herausfiltern
            if depth.is_none() {
                return;
            }
            children.retain(|e| match e {
                Ok(e) if e.file_type().is_dir() => {
                    !is_ignored_dir(&e.file_name().to_string_lossy())
                }
                _ => true,
            });
        });

    for entry in walker {
        if progress.cancelled() {
            bail!("Scan abgebrochen");
        }
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                stats.errors += 1;
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if file_kind(&path).is_none() {
            continue;
        }
        let md = match entry.metadata() {
            Ok(m) => m,
            Err(_) => {
                stats.errors += 1;
                continue;
            }
        };
        let size = md.len();
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let p = path.to_string_lossy().into_owned();
        stats.found += 1;
        progress.found.fetch_add(1, Ordering::Relaxed);
        match index.remove(&p) {
            Some(e) if e.size == size && e.mtime == mtime && e.meta_version >= META_VERSION => {}
            _ => work.push((p, size, mtime)),
        }
    }

    // ---- Analysieren
    progress.phase.store(PHASE_ANALYZE, Ordering::Relaxed);
    progress
        .to_process
        .store(work.len() as u64, Ordering::Relaxed);
    stats.new_or_changed = work.len() as u64;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .context("Thread-Pool konnte nicht erstellt werden")?;
    for chunk in work.chunks(BATCH) {
        if progress.cancelled() {
            bail!("Scan abgebrochen");
        }
        let photos: Vec<NewPhoto> = pool.install(|| {
            chunk
                .par_iter()
                .map(|(p, s, m)| analyze(p, *s, *m))
                .collect()
        });
        db.upsert_photos(root.id, &photos)?;
        progress
            .processed
            .fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }

    // ---- Aufräumen
    progress.phase.store(PHASE_CLEANUP, Ordering::Relaxed);
    // Sicherheitsnetz: Wurde gar nichts gefunden, obwohl der Index Einträge hat,
    // ist vermutlich ein Netzlaufwerk/USB-Laufwerk weg -> nichts löschen.
    if !(stats.found == 0 && !index.is_empty()) {
        let gone: Vec<i64> = index.values().map(|e| e.id).collect();
        stats.removed = gone.len() as u64;
        db.delete_photos(&gone)?;
    }
    db.set_root_scanned(root.id)?;
    progress.errors.fetch_add(stats.errors, Ordering::Relaxed);
    progress.phase.store(PHASE_IDLE, Ordering::Relaxed);
    Ok(stats)
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ChangeStats {
    pub added: u64,
    pub updated: u64,
    pub removed: u64,
}

/// Spielt einzelne Dateisystem-Änderungen ein (für die Ordner-Beobachtung):
/// neue/geänderte Fotos werden analysiert, verschwundene Dateien bzw. Ordner
/// entfernt. ignore (z. B. der Bibliotheksordner) wird übersprungen.
pub fn apply_changes(
    db: &mut Db,
    paths: &[std::path::PathBuf],
    ignore: &Path,
) -> Result<ChangeStats> {
    let mut stats = ChangeStats::default();
    let roots = db.roots()?;
    let ignore_key = ignore.to_string_lossy().to_string();
    let mut work: Vec<(i64, String, u64, i64, bool)> = Vec::new();
    let consider =
        |p: &Path, work: &mut Vec<(i64, String, u64, i64, bool)>, db: &Db| -> Result<()> {
            let s = p.to_string_lossy().to_string();
            if crate::db::path_within(&s, &ignore_key) || file_kind(p).is_none() {
                return Ok(());
            }
            let Some(root) = roots.iter().find(|r| crate::db::path_within(&s, &r.path)) else {
                return Ok(());
            };
            // Nur Ordner unterhalb des Fotoordners prüfen (z. B. @eaDir, .thumbnails)
            let rel = p.strip_prefix(&root.path).unwrap_or(p);
            if rel.parent().is_some_and(|d| {
                d.components()
                    .any(|c| is_ignored_dir(&c.as_os_str().to_string_lossy()))
            }) {
                return Ok(());
            }
            let Ok(md) = std::fs::metadata(p) else {
                return Ok(());
            };
            let size = md.len();
            let mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            match db.index_entry(&s)? {
                Some(e) if e.size == size && e.mtime == mtime && e.meta_version >= META_VERSION => {
                }
                existing => work.push((root.id, s, size, mtime, existing.is_none())),
            }
            Ok(())
        };
    for p in paths {
        if p.is_file() {
            consider(p, &mut work, db)?;
        } else if p.is_dir() {
            // Neu angelegter oder hereinverschobener Ordner: Inhalt aufnehmen
            for e in jwalk::WalkDir::new(p)
                .skip_hidden(false)
                .into_iter()
                .flatten()
            {
                if e.file_type().is_file() {
                    consider(&e.path(), &mut work, db)?;
                }
            }
        } else {
            // Datei oder Ordner existiert nicht mehr
            let s = p.to_string_lossy().to_string();
            if !crate::db::path_within(&s, &ignore_key) {
                stats.removed += db.delete_path(&s)? as u64;
            }
        }
    }
    work.sort();
    work.dedup_by(|a, b| a.1 == b.1);
    let mut by_root: std::collections::HashMap<i64, Vec<NewPhoto>> =
        std::collections::HashMap::new();
    let analyzed: Vec<(i64, NewPhoto, bool)> = work
        .par_iter()
        .map(|(rid, p, s, m, new)| (*rid, analyze(p, *s, *m), *new))
        .collect();
    for (rid, photo, new) in analyzed {
        if new {
            stats.added += 1;
        } else {
            stats.updated += 1;
        }
        by_root.entry(rid).or_default().push(photo);
    }
    for (rid, photos) in by_root {
        db.upsert_photos(rid, &photos)?;
    }
    Ok(stats)
}

fn jpeg_dimensions(p: &Path) -> Option<(u32, u32)> {
    let f = std::fs::File::open(p).ok()?;
    let mut dec = jpeg_decoder::Decoder::new(std::io::BufReader::with_capacity(64 * 1024, f));
    dec.read_info().ok()?;
    let info = dec.info()?;
    Some((info.width as u32, info.height as u32))
}

/// Liest die Metadaten einer einzelnen Datei.
pub fn analyze(path: &str, size: u64, mtime: i64) -> NewPhoto {
    let p = Path::new(path);
    let kind = file_kind(p).unwrap_or(FileKind::Other);
    let info = read_exif_fast(p, kind)
        .map(|e| info_from_exif(&e))
        .unwrap_or_default();
    let (mut width, mut height) = (info.width, info.height);
    if width.is_none() || height.is_none() {
        let dims = match kind {
            FileKind::Other => image::image_dimensions(p).ok(),
            // Nur der JPEG-Kopf wird gelesen (wenige Kilobyte) – für Quer/Hoch-Erkennung
            FileKind::Jpeg => jpeg_dimensions(p),
            FileKind::Raw => None,
        };
        if let Some((w, h)) = dims {
            width = Some(w);
            height = Some(h);
        }
    }
    let date_exif = info.taken_at.is_some();
    NewPhoto {
        path: path.to_string(),
        dir: p
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        name: p
            .file_name()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size,
        mtime,
        date: info.taken_at.unwrap_or_else(|| format_unix(mtime)),
        date_exif,
        camera: info.camera,
        lens: info.lens,
        gps: info.gps,
        width,
        height,
        orientation: info.orientation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Filter;
    use image::RgbImage;

    #[test]
    fn incremental_scan() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("2023/urlaub")).unwrap();
        std::fs::create_dir_all(root.join("@eaDir")).unwrap();
        let img = RgbImage::new(64, 48);
        img.save(root.join("a.jpg")).unwrap();
        img.save(root.join("2023/urlaub/b.JPG")).unwrap();
        img.save(root.join("2023/c.png")).unwrap();
        img.save(root.join("@eaDir/thumb.jpg")).unwrap();
        std::fs::write(root.join("notiz.txt"), "x").unwrap();

        let mut db = Db::open_in_memory().unwrap();
        let rid = db.add_root(root).unwrap();
        let r = db
            .roots()
            .unwrap()
            .into_iter()
            .find(|r| r.id == rid)
            .unwrap();
        let progress = ScanProgress::default();

        let s = scan_root(&mut db, &r, 2, &progress).unwrap();
        assert_eq!(s.found, 3);
        assert_eq!(s.new_or_changed, 3);
        assert_eq!(db.query_ids(&Filter::default()).unwrap().len(), 3);
        let png = db
            .query_ids(&Filter {
                query: "name:c.png".into(),
                ..Default::default()
            })
            .unwrap();
        let p = &db.get_photos(&png).unwrap()[0];
        assert_eq!((p.width, p.height), (Some(64), Some(48)));

        // Zweiter Scan: nichts geändert
        let s = scan_root(&mut db, &r, 2, &progress).unwrap();
        assert_eq!(s.new_or_changed, 0);
        assert_eq!(s.removed, 0);

        // Datei löschen -> wird entfernt
        std::fs::remove_file(root.join("a.jpg")).unwrap();
        let s = scan_root(&mut db, &r, 2, &progress).unwrap();
        assert_eq!(s.removed, 1);
        assert_eq!(db.query_ids(&Filter::default()).unwrap().len(), 2);
    }

    #[test]
    fn watch_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("fotos");
        std::fs::create_dir_all(&root).unwrap();
        let mut db = Db::open_in_memory().unwrap();
        db.add_root(&root).unwrap();
        let lib = dir.path().join("lib");
        let img = RgbImage::new(16, 16);

        // Neue Datei + neuer Ordner mit Inhalt
        img.save(root.join("neu.jpg")).unwrap();
        std::fs::create_dir_all(root.join("urlaub")).unwrap();
        img.save(root.join("urlaub/1.jpg")).unwrap();
        img.save(root.join("urlaub/2.jpg")).unwrap();
        let s = apply_changes(&mut db, &[root.join("neu.jpg"), root.join("urlaub")], &lib).unwrap();
        assert_eq!(s.added, 3);
        // Unverändert erneut gemeldet -> nichts zu tun; Fremddateien ignorieren
        std::fs::write(root.join("notiz.txt"), "x").unwrap();
        let s = apply_changes(
            &mut db,
            &[root.join("neu.jpg"), root.join("notiz.txt")],
            &lib,
        )
        .unwrap();
        assert_eq!((s.added, s.updated), (0, 0));
        // Ordner gelöscht -> alle Fotos darin entfernt
        std::fs::remove_dir_all(root.join("urlaub")).unwrap();
        let s = apply_changes(&mut db, &[root.join("urlaub")], &lib).unwrap();
        assert_eq!(s.removed, 2);
        assert_eq!(db.query_ids(&Filter::default()).unwrap().len(), 1);
    }

    #[test]
    fn missing_root_is_error() {
        let mut db = Db::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("weg");
        std::fs::create_dir(&gone).unwrap();
        let rid = db.add_root(&gone).unwrap();
        std::fs::remove_dir(&gone).unwrap();
        let r = db
            .roots()
            .unwrap()
            .into_iter()
            .find(|r| r.id == rid)
            .unwrap();
        assert!(scan_root(&mut db, &r, 2, &ScanProgress::default()).is_err());
    }
}
