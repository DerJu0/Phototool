//! RAW-Dateien zu Fotos finden und zum Bearbeiten öffnen.
//!
//! Zu einem JPG/PNG wird die RAW-Datei mit demselben Dateinamen gesucht –
//! direkt daneben im selben Ordner und in den verknüpften RAW-Ordnern
//! (samt Unterordnern). Gibt es mehrere Treffer, gewinnt die Datei, deren
//! Ordnerstruktur am besten zum Foto passt (z. B. `…\2025\Urlaub\IMG_1.jpg`
//! ↔ `RAW\2025\Urlaub\IMG_1.CR3`). Exportnamen wie `IMG_1-bearbeitet.jpg`
//! oder `IMG_1 (2).jpg` werden ebenfalls erkannt.

use crate::util::{is_ignored_dir, RAW_EXT};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Verzeichnis aller RAW-Dateien in den verknüpften Ordnern.
#[derive(Debug, Default, Clone)]
pub struct RawIndex {
    /// Dateiname ohne Endung (klein) → Pfade
    by_stem: HashMap<String, Vec<PathBuf>>,
    files: usize,
}

pub fn is_raw(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RAW_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

fn stem_key(path: &Path) -> Option<String> {
    Some(path.file_stem()?.to_string_lossy().to_lowercase())
}

/// Mögliche Original-Namen eines (exportierten) Fotos: `IMG_1-bearbeitet` → `IMG_1`.
/// Die Schreibweise bleibt erhalten (Vergleiche erfolgen ohne Groß/klein).
fn stem_candidates(stem: &str) -> Vec<String> {
    let s = stem.trim();
    let mut out = vec![s.to_string()];
    let mut base = s;
    // „ (2)“ am Ende
    if let Some(i) = base.rfind(" (") {
        let rest = &base[i + 2..];
        if rest.ends_with(')') && rest[..rest.len() - 1].bytes().all(|b| b.is_ascii_digit()) {
            base = base[..i].trim_end();
        }
    }
    // Endungen ohne Groß/klein erkennen (ASCII: Byte-Längen bleiben gleich)
    let lower = base.to_ascii_lowercase();
    for suf in [
        "-bearbeitet",
        "_bearbeitet",
        " bearbeitet",
        "-edit",
        "_edit",
        " edit",
        "-edited",
        "_edited",
        "-export",
        "_export",
        "-hdr",
        "-pano",
        "-enhanced-nr",
        "-enhanced",
    ] {
        if lower.ends_with(suf) {
            base = &base[..base.len() - suf.len()];
            break;
        }
    }
    // „-2“ (Kopie, z. B. aus Lightroom) am Ende – nur wenn davor noch etwas steht
    let trimmed = base
        .rsplit_once('-')
        .filter(|(a, n)| {
            !a.is_empty() && (1..=2).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())
        })
        .map(|(a, _)| a);
    for c in [Some(base), trimmed].into_iter().flatten() {
        if !c.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(c)) {
            out.push(c.to_string());
        }
    }
    out
}

/// Wie viele Ordnernamen (von hinten) stimmen überein?
fn dir_affinity(photo: &Path, raw: &Path) -> usize {
    let a: Vec<String> = photo
        .parent()
        .map(|p| {
            p.iter()
                .map(|c| c.to_string_lossy().to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let b: Vec<String> = raw
        .parent()
        .map(|p| {
            p.iter()
                .map(|c| c.to_string_lossy().to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

impl RawIndex {
    /// Liest alle RAW-Dateien in den Ordnern ein (Unterordner eingeschlossen).
    pub fn build(dirs: &[PathBuf]) -> Self {
        let mut idx = RawIndex::default();
        // Ordner, die in einem anderen verknüpften Ordner liegen, nicht doppelt einlesen
        let low = |p: &PathBuf| PathBuf::from(p.to_string_lossy().to_lowercase());
        let lows: Vec<PathBuf> = dirs.iter().map(low).collect();
        let outer: Vec<&PathBuf> =
            dirs.iter()
                .enumerate()
                .filter(|(i, _)| {
                    !lows.iter().enumerate().any(|(j, o)| {
                        j != *i && lows[*i].starts_with(o) && (lows[*i] != *o || j < *i)
                    })
                })
                .map(|(_, d)| d)
                .collect();
        for dir in outer {
            let walker = jwalk::WalkDir::new(dir)
                .skip_hidden(false)
                .follow_links(false)
                .process_read_dir(|depth, _, _, children| {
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
            for e in walker.into_iter().flatten() {
                if e.file_type().is_file() {
                    let p = e.path();
                    if is_raw(&p) {
                        if let Some(k) = stem_key(&p) {
                            idx.by_stem.entry(k).or_default().push(p);
                            idx.files += 1;
                        }
                    }
                }
            }
        }
        idx
    }

    /// Anzahl gefundener RAW-Dateien.
    pub fn len(&self) -> usize {
        self.files
    }

    pub fn is_empty(&self) -> bool {
        self.files == 0
    }

    /// Passende RAW-Datei zu einem Foto. Ist das Foto selbst eine RAW-Datei,
    /// wird es selbst geliefert.
    pub fn find(&self, photo: &Path) -> Option<PathBuf> {
        self.find_preferring(photo, &[])
    }

    /// Wie [`find`](Self::find), aber Treffer in `prefer` (den RAW-Ordnern, die
    /// dem Bibliotheksordner des Fotos zugeordnet sind) haben Vorrang.
    pub fn find_preferring(&self, photo: &Path, prefer: &[PathBuf]) -> Option<PathBuf> {
        if is_raw(photo) {
            return Some(photo.to_path_buf());
        }
        let stem = photo.file_stem()?.to_string_lossy().to_string();
        for cand in stem_candidates(&stem) {
            // 1. Direkt daneben im selben Ordner
            if let Some(dir) = photo.parent() {
                if let Some(p) = sibling_raw(dir, &cand) {
                    return Some(p);
                }
            }
            // 2. In den verknüpften RAW-Ordnern
            if let Some(list) = self.by_stem.get(&cand.to_lowercase()) {
                let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
                let prefer: Vec<PathBuf> = prefer.iter().map(|d| low(d)).collect();
                let preferred = |p: &PathBuf| prefer.iter().any(|d| low(p).starts_with(d));
                let best = list.iter().max_by(|a, b| {
                    preferred(a)
                        .cmp(&preferred(b))
                        .then_with(|| dir_affinity(photo, a).cmp(&dir_affinity(photo, b)))
                        // gleich gut: kürzerer Pfad, dann alphabetisch (stabil)
                        .then_with(|| b.as_os_str().len().cmp(&a.as_os_str().len()))
                        .then_with(|| b.cmp(a))
                });
                if let Some(b) = best {
                    return Some(b.clone());
                }
            }
        }
        None
    }
}

/// RAW-Datei `stem.<raw>` im Ordner (Groß-/Kleinschreibung egal).
fn sibling_raw(dir: &Path, stem: &str) -> Option<PathBuf> {
    // Schnell: übliche Schreibweisen direkt prüfen
    for ext in RAW_EXT {
        for e in [ext.to_string(), ext.to_uppercase()] {
            let p = dir.join(format!("{stem}.{e}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    // Unter Windows ist das Dateisystem ohnehin unempfindlich; sonst Ordner durchsehen
    if cfg!(windows) {
        return None;
    }
    let key = stem.to_lowercase();
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| is_raw(p) && stem_key(p).as_deref() == Some(key.as_str()))
}

/// Öffnet die RAW-Datei – mit dem gewählten Programm oder dem Standardprogramm.
pub fn open(raw: &Path, editor: Option<&Path>) -> Result<()> {
    use std::process::{Command, Stdio};
    // Eigenständig starten: keine Konsolen-Ein-/Ausgabe erben, sonst wartet
    // z. B. eine Shell-Pipeline, bis das Bearbeitungsprogramm geschlossen wird.
    let detach = |mut c: Command| {
        c.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        c
    };
    match editor {
        Some(exe) => {
            let mut c = Command::new(exe);
            c.arg(raw);
            detach(c)
                .spawn()
                .with_context(|| format!("{} lässt sich nicht starten", exe.display()))?;
        }
        None => {
            #[cfg(windows)]
            let prog = "explorer";
            #[cfg(target_os = "macos")]
            let prog = "open";
            #[cfg(all(unix, not(target_os = "macos")))]
            let prog = "xdg-open";
            let mut c = Command::new(prog);
            c.arg(raw);
            detach(c)
                .spawn()
                .context("Standardprogramm lässt sich nicht starten")?;
        }
    }
    Ok(())
}

/// Verknüpfter RAW-Ordner – gehört zu einem Bibliotheksordner (`root`)
/// oder gilt für alle (`None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawLink {
    pub root: Option<i64>,
    pub dir: PathBuf,
}

/// Gespeicherte Einstellung → Verknüpfungen. Eine Zeile je Ordner:
/// `<Ordner-ID>\t<Pfad>` oder nur `<Pfad>` (für alle Ordner).
pub fn parse_links(s: &str) -> Vec<RawLink> {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| match l.split_once('\t') {
            Some((id, p)) if id.parse::<i64>().is_ok() => RawLink {
                root: id.parse().ok(),
                dir: PathBuf::from(p),
            },
            _ => RawLink {
                root: None,
                dir: PathBuf::from(l),
            },
        })
        .collect()
}

pub fn join_links(links: &[RawLink]) -> String {
    links
        .iter()
        .map(|l| match l.root {
            Some(r) => format!("{r}\t{}", l.dir.display()),
            None => l.dir.display().to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Alle verknüpften Ordner (ohne Doppelte) – zum Einlesen.
pub fn link_dirs(links: &[RawLink]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for l in links {
        let k = l.dir.to_string_lossy().to_lowercase();
        if !out.iter().any(|d| d.to_string_lossy().to_lowercase() == k) {
            out.push(l.dir.clone());
        }
    }
    out
}

/// Die RAW-Ordner, die einem Bibliotheksordner zugeordnet sind.
pub fn dirs_for_root(links: &[RawLink], root: i64) -> Vec<PathBuf> {
    links
        .iter()
        .filter(|l| l.root == Some(root))
        .map(|l| l.dir.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates() {
        assert_eq!(stem_candidates("IMG_1234"), vec!["IMG_1234"]);
        assert_eq!(
            stem_candidates("IMG_1234-Bearbeitet"),
            vec!["IMG_1234-Bearbeitet", "IMG_1234"]
        );
        assert_eq!(
            stem_candidates("DSC0001 (2)"),
            vec!["DSC0001 (2)", "DSC0001"]
        );
        assert_eq!(
            stem_candidates("_MG_7781-2"),
            vec!["_MG_7781-2", "_MG_7781"]
        );
        // Kameranummern bleiben ganz
        assert_eq!(stem_candidates("P1000123"), vec!["P1000123"]);
        assert_eq!(stem_candidates("DSC_01"), vec!["DSC_01"]);
        assert_eq!(stem_candidates("IMG_1234").len(), 1);
    }

    #[test]
    fn find_and_rank() {
        let tmp = std::env::temp_dir().join(format!("phototool-raw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let photos = tmp.join("fotos").join("2025").join("urlaub");
        let raw_a = tmp.join("raw").join("2025").join("urlaub");
        let raw_b = tmp.join("raw").join("2024").join("sonstiges");
        for d in [&photos, &raw_a, &raw_b] {
            std::fs::create_dir_all(d).unwrap();
        }
        let touch = |p: PathBuf| {
            std::fs::write(&p, b"x").unwrap();
            p
        };
        let jpg = touch(photos.join("IMG_1.jpg"));
        let a = touch(raw_a.join("IMG_1.CR3"));
        touch(raw_b.join("img_1.nef"));
        let other = touch(photos.join("IMG_2-bearbeitet.jpg"));
        let b2 = touch(raw_b.join("IMG_2.ARW"));
        let side = touch(photos.join("IMG_3.jpg"));
        let side_raw = touch(photos.join("IMG_3.dng"));
        let none = touch(photos.join("IMG_4.jpg"));
        touch(raw_b.join("notiz.txt"));

        let idx = RawIndex::build(&[tmp.join("raw")]);
        assert_eq!(idx.len(), 3);
        // Verschachtelte oder doppelte Ordner zählen nicht doppelt
        assert_eq!(
            RawIndex::build(&[raw_a.clone(), tmp.join("raw"), tmp.join("RAW")]).len(),
            3
        );
        // Passende Ordnerstruktur gewinnt
        assert_eq!(idx.find(&jpg), Some(a.clone()));
        // Exportname → Original
        assert_eq!(idx.find(&other), Some(b2));
        // Direkt daneben, auch ohne verknüpften Ordner
        assert_eq!(RawIndex::default().find(&side), Some(side_raw));
        assert_eq!(idx.find(&none), None);
        // RAW selbst
        assert_eq!(idx.find(&a), Some(a.clone()));

        // Dem Bibliotheksordner zugeordneter RAW-Ordner hat Vorrang
        assert_eq!(
            idx.find_preferring(&jpg, &[tmp.join("raw").join("2024")]),
            Some(raw_b.join("img_1.nef"))
        );

        let links = vec![
            RawLink {
                root: Some(3),
                dir: tmp.join("raw"),
            },
            RawLink {
                root: None,
                dir: raw_a.clone(),
            },
            RawLink {
                root: Some(5),
                dir: tmp.join("RAW"),
            },
        ];
        assert_eq!(parse_links(&join_links(&links)), links);
        assert_eq!(link_dirs(&links).len(), 2); // RAW = raw (doppelt)
        assert_eq!(dirs_for_root(&links, 3), vec![tmp.join("raw")]);
        // Alte Einstellung (nur Pfade) bleibt lesbar
        assert_eq!(parse_links("D:\\RAW")[0].root, None);
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
