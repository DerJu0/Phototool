//! Speicherorte der Bibliothek (Datenbank + Thumbnail-Cache).

use anyhow::{Context, Result};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Library {
    pub dir: PathBuf,
}

impl Library {
    /// Nutzt `dir` falls angegeben, sonst das Standardverzeichnis
    /// (Windows: `%LOCALAPPDATA%\Phototool\data`).
    pub fn resolve(dir: Option<PathBuf>) -> Result<Self> {
        let dir = match dir {
            Some(d) => d,
            None => directories::ProjectDirs::from("", "", "Phototool")
                .context("Konnte kein Benutzerverzeichnis ermitteln")?
                .data_local_dir()
                .to_path_buf(),
        };
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("Kann Bibliotheksordner {} nicht anlegen", dir.display()))?;
        Ok(Self { dir })
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join("library.sqlite")
    }

    pub fn thumbs_dir(&self) -> PathBuf {
        self.dir.join("thumbs")
    }
}
