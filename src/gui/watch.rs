//! Automatische Ordner-Beobachtung: Änderungen in den Fotoordnern (neue,
//! geänderte, gelöschte oder verschobene Dateien) werden gesammelt und nach
//! kurzer Ruhepause gebündelt in den Index übernommen – ohne kompletten Neuscan.

use notify::{RecursiveMode, Watcher as _};
use phototool::db::{Db, Root};
use phototool::scanner::{self, ChangeStats};
use phototool::util::file_kind;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Wartezeit nach dem letzten Ereignis (Kopiervorgänge sollen erst fertig werden).
const QUIET: Duration = Duration::from_secs(2);

pub struct Watcher {
    enabled: bool,
    inner: Option<notify::RecommendedWatcher>,
    tx: crossbeam_channel::Sender<notify::Result<notify::Event>>,
    rx: crossbeam_channel::Receiver<notify::Result<notify::Event>>,
    watched: Vec<String>,
    pending: HashSet<PathBuf>,
    last_event: Option<Instant>,
    job: Option<JoinHandle<Result<ChangeStats, String>>>,
    ctx: eframe::egui::Context,
    /// Ordner, die nicht beobachtet werden können (z. B. getrennte Laufwerke)
    pub failed: Vec<String>,
}

impl Watcher {
    pub fn new(ctx: eframe::egui::Context, enabled: bool) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        Self {
            enabled,
            inner: None,
            tx,
            rx,
            watched: Vec::new(),
            pending: HashSet::new(),
            last_event: None,
            job: None,
            ctx,
            failed: Vec::new(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Anzahl tatsächlich beobachteter Ordner.
    pub fn active(&self) -> usize {
        if self.enabled {
            self.watched.len()
        } else {
            0
        }
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.inner = None;
            self.watched.clear();
            self.pending.clear();
        }
    }

    /// Hält die beobachteten Ordner mit der Bibliothek synchron.
    pub fn sync(&mut self, roots: &[Root]) {
        if !self.enabled {
            return;
        }
        if self.inner.is_none() {
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            match notify::recommended_watcher(move |res| {
                let _ = tx.send(res);
                ctx.request_repaint();
            }) {
                Ok(w) => self.inner = Some(w),
                Err(_) => return,
            }
            self.watched.clear();
        }
        let Some(w) = self.inner.as_mut() else { return };
        let wanted: Vec<String> = roots
            .iter()
            .map(|r| r.path.clone())
            .filter(|p| Path::new(p).is_dir())
            .collect();
        for p in self.watched.clone() {
            if !wanted.contains(&p) {
                let _ = w.unwatch(Path::new(&p));
                self.watched.retain(|x| x != &p);
            }
        }
        for p in wanted {
            if !self.watched.contains(&p) && !self.failed.contains(&p) {
                match w.watch(Path::new(&p), RecursiveMode::Recursive) {
                    Ok(()) => self.watched.push(p),
                    Err(_) => self.failed.push(p),
                }
            }
        }
    }

    /// Sammelt Ereignisse und spielt sie nach einer Ruhepause im Hintergrund ein.
    /// Liefert das Ergebnis, sobald ein Durchgang fertig ist.
    pub fn poll(
        &mut self,
        db_path: &Path,
        ignore: &Path,
        busy: bool,
    ) -> Option<Result<ChangeStats, String>> {
        let ignore_s = ignore.to_string_lossy().to_string();
        while let Ok(ev) = self.rx.try_recv() {
            let Ok(ev) = ev else { continue };
            for p in ev.paths {
                let s = p.to_string_lossy();
                if phototool::db::path_within(&s, &ignore_s) {
                    continue;
                }
                // Nur Fotos oder mögliche Ordner (ohne Endung) interessieren
                if file_kind(&p).is_some() || p.extension().is_none() {
                    self.pending.insert(p);
                    self.last_event = Some(Instant::now());
                }
            }
        }
        if let Some(h) = &self.job {
            if h.is_finished() {
                let h = self.job.take().expect("vorhanden");
                return Some(
                    h.join()
                        .unwrap_or_else(|_| Err("Beobachtung abgestürzt".into())),
                );
            }
            return None;
        }
        if !self.pending.is_empty() {
            let quiet = self.last_event.is_none_or(|t| t.elapsed() >= QUIET);
            if quiet && !busy {
                let paths: Vec<PathBuf> = self.pending.drain().collect();
                let (db_path, ignore) = (db_path.to_path_buf(), ignore.to_path_buf());
                self.job = Some(std::thread::spawn(move || {
                    let mut db = Db::open(&db_path).map_err(|e| format!("{e:#}"))?;
                    scanner::apply_changes(&mut db, &paths, &ignore).map_err(|e| format!("{e:#}"))
                }));
            } else {
                self.ctx.request_repaint_after(QUIET);
            }
        }
        None
    }
}
