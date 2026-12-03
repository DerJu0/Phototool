//! Export einer Kategorie in eine Ordnerstruktur:
//! `<Ziel>/<Kategorie>/<Jahr>/<Datei>` (Jahresordner optional).

use crate::db::Db;
use crate::util::sanitize_filename;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportMode {
    Copy,
    Move,
}

#[derive(Default)]
pub struct ExportProgress {
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Debug, Default, Clone)]
pub struct ExportStats {
    pub transferred: u64,
    pub skipped: u64,
    pub errors: Vec<String>,
}

/// Freier Dateiname im Zielordner (`foto.jpg`, `foto_1.jpg`, …).
pub fn unique_target(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = p
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    (1..)
        .map(|i| dir.join(format!("{stem}_{i}{ext}")))
        .find(|c| !c.exists())
        .expect("unendlicher Iterator")
}

fn move_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        // Anderes Laufwerk: kopieren und danach löschen
        Err(_) => {
            std::fs::copy(src, dst)?;
            std::fs::remove_file(src)
        }
    }
}

/// Was exportiert wird: eine Kategorie, ein Tag oder frei ausgewählte Fotos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportSource {
    /// Ziel: <Ziel>/<Kategorie>/[Jahr/]
    Category(i64),
    /// Ziel: <Ziel>/<Tag>/[Jahr/]
    Tag(i64),
    /// Ausgewählte Fotos – direkt in <Ziel>/[Jahr/]
    Photos(Vec<i64>),
}

impl ExportSource {
    /// Legt der Export einen Unterordner mit dem Namen der Kategorie/des Tags an?
    pub fn uses_subfolder(&self) -> bool {
        !matches!(self, ExportSource::Photos(_))
    }
}

pub fn export_category(
    db: &mut Db,
    category_id: i64,
    dest: &Path,
    mode: ExportMode,
    by_year: bool,
    progress: &ExportProgress,
) -> Result<ExportStats> {
    export(
        db,
        ExportSource::Category(category_id),
        dest,
        mode,
        by_year,
        progress,
    )
}

pub fn export(
    db: &mut Db,
    source: ExportSource,
    dest: &Path,
    mode: ExportMode,
    by_year: bool,
    progress: &ExportProgress,
) -> Result<ExportStats> {
    let subfolder = source.uses_subfolder();
    let (name, photos) = match source {
        ExportSource::Category(id) => (
            db.category(id)?.context("Kategorie existiert nicht")?.name,
            db.photos_in_category(id)?,
        ),
        ExportSource::Tag(id) => {
            let t = db.tag(id)?.context("Unterkategorie existiert nicht")?;
            // Unterkategorie landet unter ihrer Hauptkategorie: Ziel/Tiere/Katze/
            let name = match t.parent.and_then(|p| db.category(p).ok().flatten()) {
                Some(parent) => format!(
                    "{}{}{}",
                    sanitize_filename(&parent.name),
                    std::path::MAIN_SEPARATOR,
                    sanitize_filename(&t.name)
                ),
                None => sanitize_filename(&t.name),
            };
            (name, db.photos_with_tag(id)?)
        }
        ExportSource::Photos(ids) => {
            let mut photos = db.get_photos(&ids)?;
            // Reihenfolge der Auswahl beibehalten
            let order: std::collections::HashMap<i64, usize> =
                ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
            photos.sort_by_key(|p| order.get(&p.id).copied().unwrap_or(usize::MAX));
            (String::new(), photos)
        }
    };
    progress.total.store(photos.len() as u64, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);

    let base = if subfolder {
        // Bereits bereinigte Pfadteile (Haupt\Unter) nicht erneut zusammenfassen
        name.split(std::path::MAIN_SEPARATOR)
            .fold(dest.to_path_buf(), |p, part| {
                p.join(sanitize_filename(part))
            })
    } else {
        dest.to_path_buf()
    };
    std::fs::create_dir_all(&base)
        .with_context(|| format!("Kann {} nicht anlegen", base.display()))?;

    // Beim Verschieben muss das Ziel Teil der Bibliothek sein, sonst würde der
    // nächste Scan die Fotos (samt Kategorien) als gelöscht betrachten.
    let target_root = if mode == ExportMode::Move {
        let base_str = crate::db::normalize_root(&base);
        Some(match db.root_containing(&base_str)? {
            Some(r) => r.id,
            None => db.add_root(dest).context(
                "Zielordner kann nicht in die Bibliothek aufgenommen werden – \
                 bitte einen Ordner wählen, der keinen Bibliotheksordner enthält",
            )?,
        })
    } else {
        None
    };

    let mut stats = ExportStats::default();
    for p in photos {
        if progress.cancel.load(Ordering::Relaxed) {
            bail!("Export abgebrochen");
        }
        let dir = if by_year && p.date.len() >= 4 {
            base.join(&p.date[..4])
        } else {
            base.clone()
        };
        let src = PathBuf::from(&p.path);
        let result = (|| -> Result<bool> {
            if src.parent() == Some(dir.as_path()) {
                return Ok(false); // liegt bereits am Ziel
            }
            std::fs::create_dir_all(&dir)?;
            let dst = unique_target(&dir, &p.name);
            match mode {
                ExportMode::Copy => {
                    std::fs::copy(&src, &dst)?;
                }
                ExportMode::Move => {
                    move_file(&src, &dst)?;
                    db.move_photo(p.id, target_root.unwrap_or(p.root_id), &dst)?;
                }
            }
            Ok(true)
        })();
        match result {
            Ok(true) => stats.transferred += 1,
            Ok(false) => stats.skipped += 1,
            Err(e) => stats.errors.push(format!("{}: {e:#}", p.path)),
        }
        progress.done.fetch_add(1, Ordering::Relaxed);
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Filter;
    use crate::scanner::{scan_root, ScanProgress};

    #[test]
    fn copy_and_move() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("quelle");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        let img = image::RgbImage::new(8, 8);
        img.save(src.join("x.jpg")).unwrap();
        img.save(src.join("sub/x.jpg")).unwrap();

        let mut db = Db::open_in_memory().unwrap();
        let rid = db.add_root(&src).unwrap();
        let root = db
            .roots()
            .unwrap()
            .into_iter()
            .find(|r| r.id == rid)
            .unwrap();
        scan_root(&mut db, &root, 2, &ScanProgress::default()).unwrap();
        let ids = db.query_ids(&Filter::default()).unwrap();
        let cat = db.create_category("Best of: 2024").unwrap();
        db.toggle_category(&ids, cat).unwrap();

        // Kopieren mit Namenskollision
        let out = dir.path().join("export");
        let s = export_category(
            &mut db,
            cat,
            &out,
            ExportMode::Copy,
            false,
            &ExportProgress::default(),
        )
        .unwrap();
        assert_eq!(s.transferred, 2);
        assert!(out.join("Best of_ 2024/x.jpg").exists());
        assert!(out.join("Best of_ 2024/x_1.jpg").exists());

        // Verschieben: Index zeigt auf neue Pfade, Kategorien bleiben
        let moved = dir.path().join("sortiert");
        let s = export_category(
            &mut db,
            cat,
            &moved,
            ExportMode::Move,
            true,
            &ExportProgress::default(),
        )
        .unwrap();
        assert_eq!(s.transferred, 2, "{:?}", s.errors);
        assert!(!src.join("x.jpg").exists());
        let photos = db.photos_in_category(cat).unwrap();
        assert_eq!(photos.len(), 2);
        assert!(photos.iter().all(|p| Path::new(&p.path).exists()));
        assert_eq!(db.roots().unwrap().len(), 2);
    }

    #[test]
    fn copy_selection() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("quelle");
        std::fs::create_dir_all(src.join("a")).unwrap();
        let img = image::RgbImage::new(8, 8);
        for n in ["a/1.jpg", "2.jpg", "3.jpg"] {
            img.save(src.join(n)).unwrap();
        }
        let mut db = Db::open_in_memory().unwrap();
        let rid = db.add_root(&src).unwrap();
        let root = db
            .roots()
            .unwrap()
            .into_iter()
            .find(|r| r.id == rid)
            .unwrap();
        scan_root(&mut db, &root, 2, &ScanProgress::default()).unwrap();
        let ids = db.query_ids(&Filter::default()).unwrap();
        let out = dir.path().join("ziel");
        // Ziel existiert bereits mit gleichnamiger Datei -> Suffix
        std::fs::create_dir_all(&out).unwrap();
        img.save(out.join("2.jpg")).unwrap();
        let s = export(
            &mut db,
            ExportSource::Photos(ids[..2].to_vec()),
            &out,
            ExportMode::Copy,
            false,
            &ExportProgress::default(),
        )
        .unwrap();
        assert_eq!(s.transferred, 2, "{:?}", s.errors);
        let files = std::fs::read_dir(&out).unwrap().count();
        assert_eq!(files, 3);
        // Originale unverändert
        assert!(src.join("2.jpg").exists());
    }
}
