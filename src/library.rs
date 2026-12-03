//! Speicherorte der Bibliothek (Datenbank + Thumbnail-Cache + Kartenkacheln).
//!
//! Der Ort lässt sich frei wählen (z. B. eine schnelle SSD oder ein großes
//! Datenlaufwerk). Er wird in einer kleinen Datei `location.txt` im
//! Standardordner gespeichert – so findet Phototool die Bibliothek beim Start.
//! Vorrang hat immer `--library` bzw. `PHOTOTOOL_LIBRARY`.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const DB_FILE: &str = "library.sqlite";
const PENDING_IMPORT: &str = "import-pending.sqlite";
const LOCATION_FILE: &str = "location.txt";

/// Woher der aktuelle Speicherort stammt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibSource {
    /// `--library` bzw. Umgebungsvariable `PHOTOTOOL_LIBRARY`
    CommandLine,
    /// Selbst gewählt (in `location.txt` gespeichert)
    Configured,
    /// Standardordner
    Default,
}

#[derive(Debug, Clone)]
pub struct Library {
    pub dir: PathBuf,
    pub source: LibSource,
}

/// Standardordner (Windows: `%LOCALAPPDATA%\Phototool\data`).
pub fn default_dir() -> Result<PathBuf> {
    Ok(directories::ProjectDirs::from("", "", "Phototool")
        .context("Konnte kein Benutzerverzeichnis ermitteln")?
        .data_local_dir()
        .to_path_buf())
}

/// Selbst gewählter Speicherort aus `location.txt` (falls gesetzt).
pub fn configured_dir() -> Option<PathBuf> {
    let s = std::fs::read_to_string(default_dir().ok()?.join(LOCATION_FILE)).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// Speichert den Speicherort für künftige Starts (`None` = Standard).
pub fn set_configured_dir(dir: Option<&Path>) -> Result<()> {
    let base = default_dir()?;
    std::fs::create_dir_all(&base)?;
    let file = base.join(LOCATION_FILE);
    match dir {
        Some(d) => std::fs::write(&file, d.to_string_lossy().as_bytes())
            .with_context(|| format!("Kann {} nicht schreiben", file.display()))?,
        None => {
            if file.exists() {
                std::fs::remove_file(&file)?;
            }
        }
    }
    Ok(())
}

/// Liegt in `dir` bereits eine Phototool-Bibliothek?
pub fn has_library(dir: &Path) -> bool {
    dir.join(DB_FILE).is_file()
}

impl Library {
    /// Nutzt `dir` falls angegeben, sonst den selbst gewählten Ort, sonst das
    /// Standardverzeichnis. Eine vorgemerkte Datenbank (Import) wird dabei eingespielt.
    pub fn resolve(dir: Option<PathBuf>) -> Result<Self> {
        let (dir, source) = match dir {
            Some(d) => (d, LibSource::CommandLine),
            None => match configured_dir() {
                Some(d) => (d, LibSource::Configured),
                None => (default_dir()?, LibSource::Default),
            },
        };
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("Kann Bibliotheksordner {} nicht anlegen", dir.display()))?;
        let lib = Self { dir, source };
        lib.apply_pending_import()?;
        Ok(lib)
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    pub fn thumbs_dir(&self) -> PathBuf {
        self.dir.join("thumbs")
    }

    pub fn tiles_dir(&self) -> PathBuf {
        self.dir.join("tiles")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.dir.join("backups")
    }

    /// Merkt eine geprüfte Datenbank zum Einspielen beim nächsten Start vor.
    /// (Die laufende Datenbank ist geöffnet und kann nicht sofort ersetzt werden.)
    pub fn schedule_import(&self, file: &Path) -> Result<()> {
        let dest = self.dir.join(PENDING_IMPORT);
        std::fs::copy(file, &dest)
            .with_context(|| format!("Kann {} nicht kopieren", file.display()))?;
        Ok(())
    }

    /// Spielt eine vorgemerkte Datenbank ein (vor dem Öffnen der Datenbank aufrufen).
    pub fn apply_pending_import(&self) -> Result<bool> {
        let pending = self.dir.join(PENDING_IMPORT);
        if !pending.is_file() {
            return Ok(false);
        }
        let db = self.db_path();
        for ext in ["-wal", "-shm"] {
            let p = PathBuf::from(format!("{}{ext}", db.display()));
            if p.exists() {
                std::fs::remove_file(&p)
                    .with_context(|| format!("Kann {} nicht entfernen", p.display()))?;
            }
        }
        if db.exists() {
            std::fs::remove_file(&db)
                .with_context(|| format!("Kann {} nicht ersetzen", db.display()))?;
        }
        std::fs::rename(&pending, &db).context("Import konnte nicht eingespielt werden")?;
        Ok(true)
    }
}

/// Fortschritt beim Umzug der Bibliothek.
#[derive(Default)]
pub struct MoveProgress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

/// Kopiert die Bibliothek (Datenbank, Vorschaubilder, Kartenkacheln) nach `to`.
/// Die Datenbank wird konsistent per SQLite-Sicherung übertragen; der alte Ordner
/// bleibt unverändert (kann danach von Hand gelöscht werden).
pub fn copy_library(from: &Library, to: &Path, progress: &MoveProgress) -> Result<()> {
    if same_dir(&from.dir, to) {
        bail!("Das ist bereits der aktuelle Speicherort");
    }
    if to.starts_with(&from.dir) {
        bail!("Der neue Ort darf nicht innerhalb des alten Bibliotheksordners liegen");
    }
    std::fs::create_dir_all(to).with_context(|| format!("Kann {} nicht anlegen", to.display()))?;
    if has_library(to) {
        bail!(
            "In {} liegt bereits eine Bibliothek – „Vorhandene verwenden“ wählen oder anderen Ordner nehmen",
            to.display()
        );
    }
    crate::db::Db::open(&from.db_path())?.backup_to(&to.join(DB_FILE))?;
    for sub in ["thumbs", "tiles"] {
        let src = from.dir.join(sub);
        if src.is_dir() {
            copy_tree(&src, &to.join(sub), progress)?;
        }
    }
    Ok(())
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

fn copy_tree(src: &Path, dst: &Path, progress: &MoveProgress) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        if progress.cancel.load(Ordering::Relaxed) {
            bail!("Abgebrochen");
        }
        let entry = entry?;
        let target = dst.join(entry.file_name());
        let ft = entry.file_type()?;
        if ft.is_dir() {
            copy_tree(&entry.path(), &target, progress)?;
        } else if ft.is_file() {
            let n = std::fs::copy(entry.path(), &target)
                .with_context(|| format!("Kann {} nicht kopieren", entry.path().display()))?;
            progress.files.fetch_add(1, Ordering::Relaxed);
            progress.bytes.fetch_add(n, Ordering::Relaxed);
        }
    }
    Ok(())
}

/// Größe eines Ordners (Dateien, Bytes) – rekursiv.
pub fn dir_size(dir: &Path) -> (u64, u64) {
    let mut files = 0;
    let mut bytes = 0;
    for e in jwalk::WalkDir::new(dir)
        .skip_hidden(false)
        .into_iter()
        .flatten()
    {
        if e.file_type().is_file() {
            files += 1;
            bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    (files, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib_in(dir: &Path) -> Library {
        std::fs::create_dir_all(dir).unwrap();
        Library {
            dir: dir.to_path_buf(),
            source: LibSource::CommandLine,
        }
    }

    #[test]
    fn copy_and_import() {
        let tmp = tempfile::tempdir().unwrap();
        let a = lib_in(&tmp.path().join("a"));
        {
            let db = crate::db::Db::open(&a.db_path()).unwrap();
            db.create_category("Urlaub").unwrap();
        }
        std::fs::create_dir_all(a.thumbs_dir().join("ab")).unwrap();
        std::fs::write(a.thumbs_dir().join("ab").join("x.jpg"), b"123").unwrap();

        // Umzug: Datenbank + Vorschaubilder landen im neuen Ordner
        let to = tmp.path().join("b");
        let p = MoveProgress::default();
        copy_library(&a, &to, &p).unwrap();
        assert_eq!(p.files.load(Ordering::Relaxed), 1);
        assert!(to.join("thumbs").join("ab").join("x.jpg").is_file());
        let b = lib_in(&to);
        assert_eq!(
            crate::db::Db::open(&b.db_path())
                .unwrap()
                .categories()
                .unwrap()
                .len(),
            1
        );
        // Zweimal in denselben Ordner geht nicht, ebenso in sich selbst
        assert!(copy_library(&a, &to, &p).is_err());
        assert!(copy_library(&a, &a.dir, &p).is_err());

        // Import: Datei wird vorgemerkt und beim nächsten Öffnen eingespielt
        let other = tmp.path().join("other.sqlite");
        {
            let db = crate::db::Db::open(&other).unwrap();
            db.create_category("Familie").unwrap();
            db.create_category("Tiere").unwrap();
        }
        crate::db::Db::check_file(&other).unwrap();
        a.schedule_import(&other).unwrap();
        assert!(a.apply_pending_import().unwrap());
        assert!(!a.apply_pending_import().unwrap());
        let db = crate::db::Db::open(&a.db_path()).unwrap();
        assert_eq!(db.categories().unwrap().len(), 2);
    }
}
