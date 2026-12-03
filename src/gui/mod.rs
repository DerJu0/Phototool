//! Desktop-Oberfläche (egui/eframe).
//!
//! Performance-Grundsätze:
//! * Die Ansicht hält nur eine Liste von Foto-IDs (8 Byte je Foto) im Speicher.
//! * Das Raster ist virtualisiert: nur sichtbare Zeilen werden gezeichnet,
//!   Metadaten nur für sichtbare Fotos aus der Datenbank geholt.
//! * Thumbnails werden asynchron geladen; GPU-Texturen werden per LRU begrenzt.

mod loader;

use anyhow::Result;
use eframe::egui::{self, Color32, Key, Modifiers, RichText, Sense, Stroke};
use loader::{Job, JobKind, Loader};
use phototool::db::{Category, CategoryFilter, Db, Filter, Photo, Root, SortOrder};
use phototool::export::{self, ExportMode, ExportProgress, ExportStats};
use phototool::library::Library;
use phototool::scanner::{self, ScanProgress};
use phototool::thumbs::ThumbCache;
use phototool::util::{fmt_count, human_bytes};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MAX_TEXTURES: usize = 2000;
const MAX_META: usize = 50_000;
const PREVIEW_MAX: u32 = 2560;
const SPACING: f32 = 6.0;

const PALETTE: [Color32; 10] = [
    Color32::from_rgb(231, 76, 60),
    Color32::from_rgb(52, 152, 219),
    Color32::from_rgb(46, 204, 113),
    Color32::from_rgb(241, 196, 15),
    Color32::from_rgb(155, 89, 182),
    Color32::from_rgb(230, 126, 34),
    Color32::from_rgb(26, 188, 156),
    Color32::from_rgb(236, 64, 122),
    Color32::from_rgb(149, 165, 166),
    Color32::from_rgb(93, 109, 126),
];

fn cat_color(id: i64) -> Color32 {
    PALETTE[id.rem_euclid(PALETTE.len() as i64) as usize]
}

pub fn run(lib: Library) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Phototool")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Phototool",
        options,
        Box::new(move |cc| {
            App::new(cc, lib)
                .map(|a| Box::new(a) as Box<dyn eframe::App>)
                .map_err(Into::into)
        }),
    )
    .map_err(|e| anyhow::anyhow!("GUI-Fehler: {e}"))
}

struct ScanJob {
    progress: Arc<ScanProgress>,
    handle: Option<JoinHandle<String>>,
    last_refresh: Instant,
    last_processed: u64,
}

struct ExportJob {
    label: String,
    progress: Arc<ExportProgress>,
    handle: Option<JoinHandle<Result<ExportStats, String>>>,
}

struct Preview {
    index: usize,
    tex: Option<(i64, egui::TextureHandle)>,
    error: Option<(i64, String)>,
}

enum Confirm {
    RemoveRoot {
        id: i64,
        path: String,
    },
    DeleteCategory {
        id: i64,
        name: String,
        count: u64,
    },
    Export {
        cat: i64,
        name: String,
        count: u64,
        dest: PathBuf,
        mode: ExportMode,
        by_year: bool,
    },
}

enum Action {
    Filter(CategoryFilter),
    AddRoot,
    Scan(Vec<i64>),
    AskRemoveRoot(i64),
    CreateCategory,
    SetHotkey(i64, Option<u8>),
    AskExport(i64, ExportMode),
    AskDeleteCategory(i64),
    StartRename(i64),
    FinishRename,
    Toggle(i64),
}

struct App {
    lib: Library,
    db: Db,
    loader: Loader,

    filter: Filter,
    search_edit: String,
    ids: Vec<i64>,
    meta: HashMap<i64, Photo>,
    textures: HashMap<i64, (egui::TextureHandle, u64)>,
    failed: HashSet<i64>,
    last_wanted: Vec<i64>,
    frame_no: u64,

    selection: HashSet<i64>,
    cursor: Option<usize>,
    anchor: Option<usize>,

    categories: Vec<Category>,
    years: Vec<(i32, u64)>,
    roots: Vec<Root>,
    total: u64,
    total_bytes: u64,
    uncategorized: u64,

    thumb_px: f32,
    cols: usize,
    scroll_offset: f32,
    viewport_h: f32,
    pending_scroll: Option<f32>,
    auto_advance: bool,

    scan: Option<ScanJob>,
    export: Option<ExportJob>,
    preview: Option<Preview>,
    confirm: Option<Confirm>,
    new_category: String,
    rename: Option<(i64, String)>,
    status: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, lib: Library) -> Result<Self> {
        let db = Db::open(&lib.db_path())?;
        let cache = Arc::new(ThumbCache::new(lib.thumbs_dir()));
        let threads = scanner::default_threads().min(8);
        let loader = Loader::new(cache, cc.egui_ctx.clone(), threads);
        let mut app = Self {
            lib,
            db,
            loader,
            filter: Filter::default(),
            search_edit: String::new(),
            ids: Vec::new(),
            meta: HashMap::new(),
            textures: HashMap::new(),
            failed: HashSet::new(),
            last_wanted: Vec::new(),
            frame_no: 0,
            selection: HashSet::new(),
            cursor: None,
            anchor: None,
            categories: Vec::new(),
            years: Vec::new(),
            roots: Vec::new(),
            total: 0,
            total_bytes: 0,
            uncategorized: 0,
            thumb_px: 170.0,
            cols: 1,
            scroll_offset: 0.0,
            viewport_h: 600.0,
            pending_scroll: None,
            auto_advance: true,
            scan: None,
            export: None,
            preview: None,
            confirm: None,
            new_category: String::new(),
            rename: None,
            status: String::new(),
        };
        app.refresh_all(true);
        Ok(app)
    }

    // ----------------------------------------------------------- Daten

    fn report<T>(&mut self, r: Result<T>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.status = format!("⚠ {e:#}");
                None
            }
        }
    }

    fn refresh_lists(&mut self) {
        let r = (|| -> Result<_> {
            Ok((
                self.db.roots()?,
                self.db.categories()?,
                self.db.years()?,
                self.db.stats()?,
            ))
        })();
        if let Some((roots, cats, years, stats)) = self.report(r) {
            self.roots = roots;
            self.categories = cats;
            self.years = years;
            self.total = stats.photos;
            self.total_bytes = stats.bytes;
            self.uncategorized = stats.uncategorized;
        }
    }

    fn refresh_categories(&mut self) {
        let r = self.db.categories();
        if let Some(c) = self.report(r) {
            self.categories = c;
        }
    }

    fn refresh_ids(&mut self, reset_scroll: bool) {
        let started = Instant::now();
        let r = self.db.query_ids(&self.filter);
        let Some(ids) = self.report(r) else { return };
        let cursor_id = self.cursor.and_then(|c| self.ids.get(c).copied());
        self.ids = ids;
        if !self.selection.is_empty() {
            let set: HashSet<i64> = self.ids.iter().copied().collect();
            self.selection.retain(|id| set.contains(id));
        }
        self.cursor = cursor_id.and_then(|cid| self.ids.iter().position(|&i| i == cid));
        self.anchor = self.cursor;
        if reset_scroll {
            self.pending_scroll = Some(0.0);
        }
        if let Some(p) = &self.preview {
            if p.index >= self.ids.len() {
                self.preview = None;
            }
        }
        self.last_wanted.clear();
        let ms = started.elapsed().as_millis();
        if ms > 300 {
            self.status = format!("Ansicht in {ms} ms geladen");
        }
    }

    fn refresh_all(&mut self, reset_scroll: bool) {
        self.refresh_lists();
        self.refresh_ids(reset_scroll);
    }

    fn set_filter(&mut self, f: Filter) {
        if f != self.filter {
            self.filter = f;
            self.selection.clear();
            self.cursor = None;
            self.anchor = None;
            self.refresh_ids(true);
        }
    }

    fn ensure_meta(&mut self, ids: &[i64]) {
        let missing: Vec<i64> = ids
            .iter()
            .copied()
            .filter(|i| !self.meta.contains_key(i))
            .collect();
        if missing.is_empty() {
            return;
        }
        let r = self.db.get_photos(&missing);
        if let Some(photos) = self.report(r) {
            for p in photos {
                self.meta.insert(p.id, p);
            }
        }
    }

    fn update_wanted(&mut self, wanted: Vec<i64>) {
        if wanted == self.last_wanted {
            return;
        }
        let jobs = wanted
            .iter()
            .filter_map(|id| self.meta.get(id))
            .map(|m| Job {
                id: m.id,
                path: m.path.clone(),
                size: m.size,
                mtime: m.mtime,
                kind: JobKind::Thumb,
            })
            .collect();
        self.loader.set_wanted(jobs);
        self.last_wanted = wanted;
    }

    // ----------------------------------------------------------- Auswahl

    /// Fotos, auf die sich eine Aktion bezieht: Vorschau > Auswahl > Cursor.
    fn targets(&self) -> Vec<i64> {
        if let Some(p) = &self.preview {
            return self.ids.get(p.index).copied().into_iter().collect();
        }
        if !self.selection.is_empty() {
            // In Anzeigereihenfolge (wichtig für Auto-Weiter)
            if self.selection.len() < 10_000 {
                let mut v: Vec<(usize, i64)> = self
                    .selection
                    .iter()
                    .filter_map(|id| self.ids.iter().position(|x| x == id).map(|i| (i, *id)))
                    .collect();
                v.sort();
                return v.into_iter().map(|x| x.1).collect();
            }
            return self.selection.iter().copied().collect();
        }
        self.cursor
            .and_then(|c| self.ids.get(c).copied())
            .into_iter()
            .collect()
    }

    fn click(&mut self, idx: usize, m: Modifiers) {
        let id = self.ids[idx];
        if m.shift {
            let a = self.anchor.unwrap_or(idx);
            if !m.command {
                self.selection.clear();
            }
            for i in a.min(idx)..=a.max(idx) {
                self.selection.insert(self.ids[i]);
            }
        } else if m.command {
            if !self.selection.remove(&id) {
                self.selection.insert(id);
            }
            self.anchor = Some(idx);
        } else {
            self.selection.clear();
            self.selection.insert(id);
            self.anchor = Some(idx);
        }
        self.cursor = Some(idx);
    }

    fn move_cursor(&mut self, delta: isize, extend: bool) {
        if self.ids.is_empty() {
            return;
        }
        let old = self.cursor.unwrap_or(0);
        let new = (old as isize + delta).clamp(0, self.ids.len() as isize - 1) as usize;
        self.set_cursor(new, extend);
    }

    fn set_cursor(&mut self, new: usize, extend: bool) {
        let old = self.cursor.unwrap_or(new);
        self.cursor = Some(new);
        if extend {
            let a = self.anchor.unwrap_or(old);
            self.selection.clear();
            for i in a.min(new)..=a.max(new) {
                self.selection.insert(self.ids[i]);
            }
        } else {
            self.selection.clear();
            self.selection.insert(self.ids[new]);
            self.anchor = Some(new);
        }
        self.ensure_visible(new);
        if let Some(p) = &mut self.preview {
            if p.index != new {
                p.index = new;
                self.request_preview();
            }
        }
    }

    fn ensure_visible(&mut self, idx: usize) {
        let row = (idx / self.cols.max(1)) as f32;
        let top = row * (self.thumb_px + SPACING);
        let bottom = top + self.thumb_px;
        if top < self.scroll_offset {
            self.pending_scroll = Some(top);
        } else if bottom > self.scroll_offset + self.viewport_h {
            self.pending_scroll = Some((bottom - self.viewport_h).max(0.0));
        }
    }

    // ----------------------------------------------------------- Kategorien

    fn toggle_category(&mut self, cat_id: i64) {
        let targets = self.targets();
        if targets.is_empty() {
            self.status = "Kein Foto ausgewählt".into();
            return;
        }
        let r = self.db.toggle_category(&targets, cat_id);
        let Some(added) = self.report(r) else { return };
        for id in &targets {
            self.meta.remove(id);
        }
        let name = self
            .categories
            .iter()
            .find(|c| c.id == cat_id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        self.status = format!(
            "{} Foto(s) {} „{name}“",
            fmt_count(targets.len() as u64),
            if added {
                "hinzugefügt zu"
            } else {
                "entfernt aus"
            }
        );
        self.refresh_categories();
        self.after_assign(targets.len());
    }

    fn clear_categories(&mut self) {
        let targets = self.targets();
        if targets.is_empty() {
            return;
        }
        let r = self.db.clear_categories(&targets);
        if self.report(r).is_some() {
            for id in &targets {
                self.meta.remove(id);
            }
            self.status = format!(
                "Kategorien von {} Foto(s) entfernt",
                fmt_count(targets.len() as u64)
            );
            self.refresh_categories();
            self.after_assign(targets.len());
        }
    }

    fn after_assign(&mut self, n: usize) {
        if self.auto_advance && n == 1 {
            if let Some(c) = self.cursor {
                if c + 1 < self.ids.len() {
                    self.set_cursor(c + 1, false);
                }
            }
        }
    }

    // ----------------------------------------------------------- Vorschau

    fn open_preview(&mut self, idx: usize) {
        self.cursor = Some(idx);
        self.selection.clear();
        self.selection.insert(self.ids[idx]);
        self.anchor = Some(idx);
        self.preview = Some(Preview {
            index: idx,
            tex: None,
            error: None,
        });
        self.request_preview();
    }

    fn request_preview(&mut self) {
        let Some(idx) = self.preview.as_ref().map(|p| p.index) else {
            return;
        };
        let Some(&id) = self.ids.get(idx) else { return };
        self.ensure_meta(&[id]);
        if let Some(m) = self.meta.get(&id) {
            self.loader.request_preview(Job {
                id,
                path: m.path.clone(),
                size: m.size,
                mtime: m.mtime,
                kind: JobKind::Preview(PREVIEW_MAX),
            });
        }
    }

    // ----------------------------------------------------------- Jobs

    fn start_scan(&mut self, root_ids: Vec<i64>) {
        if self.scan.is_some() {
            self.status = "Es läuft bereits ein Scan".into();
            return;
        }
        let roots: Vec<Root> = self
            .roots
            .iter()
            .filter(|r| root_ids.contains(&r.id))
            .cloned()
            .collect();
        if roots.is_empty() {
            return;
        }
        let progress = Arc::new(ScanProgress::default());
        let p = progress.clone();
        let db_path = self.lib.db_path();
        let handle = std::thread::spawn(move || {
            let mut db = match Db::open(&db_path) {
                Ok(db) => db,
                Err(e) => return format!("⚠ {e:#}"),
            };
            let threads = scanner::default_threads();
            let mut msgs = Vec::new();
            for r in roots {
                match scanner::scan_root(&mut db, &r, threads, &p) {
                    Ok(s) => msgs.push(format!(
                        "{}: {} Fotos, {} neu/geändert, {} entfernt{}",
                        r.path,
                        fmt_count(s.found),
                        fmt_count(s.new_or_changed),
                        fmt_count(s.removed),
                        if s.errors > 0 {
                            format!(", {} Lesefehler", s.errors)
                        } else {
                            String::new()
                        }
                    )),
                    Err(e) => msgs.push(format!("⚠ {}: {e:#}", r.path)),
                }
                if p.cancelled() {
                    break;
                }
            }
            format!("Scan fertig – {}", msgs.join(" · "))
        });
        self.scan = Some(ScanJob {
            progress,
            handle: Some(handle),
            last_refresh: Instant::now(),
            last_processed: 0,
        });
    }

    fn start_export(&mut self, cat: i64, dest: PathBuf, mode: ExportMode, by_year: bool) {
        if self.export.is_some() {
            self.status = "Es läuft bereits ein Export".into();
            return;
        }
        let name = self
            .categories
            .iter()
            .find(|c| c.id == cat)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let progress = Arc::new(ExportProgress::default());
        let p = progress.clone();
        let db_path = self.lib.db_path();
        let handle = std::thread::spawn(move || {
            let mut db = Db::open(&db_path).map_err(|e| format!("{e:#}"))?;
            export::export_category(&mut db, cat, &dest, mode, by_year, &p)
                .map_err(|e| format!("{e:#}"))
        });
        let verb = if mode == ExportMode::Move {
            "Verschiebe"
        } else {
            "Kopiere"
        };
        self.export = Some(ExportJob {
            label: format!("{verb} „{name}“"),
            progress,
            handle: Some(handle),
        });
    }

    fn poll_jobs(&mut self, ctx: &egui::Context) {
        let mut scan_done = None;
        let mut periodic = false;
        if let Some(job) = &mut self.scan {
            if job.handle.as_ref().is_some_and(|h| h.is_finished()) {
                scan_done = job.handle.take().map(|h| h.join());
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
                // Bei kleineren Bibliotheken neue Fotos schon während des Scans zeigen
                let processed = job.progress.processed.load(Ordering::Relaxed);
                if self.ids.len() < 200_000
                    && processed != job.last_processed
                    && job.last_refresh.elapsed() > Duration::from_secs(4)
                {
                    job.last_processed = processed;
                    job.last_refresh = Instant::now();
                    periodic = true;
                }
            }
        }
        if periodic {
            self.refresh_all(false);
        }
        if let Some(res) = scan_done {
            self.scan = None;
            self.status = res.unwrap_or_else(|_| "⚠ Scan-Thread abgestürzt".into());
            self.meta.clear();
            self.textures.clear();
            self.failed.clear();
            self.refresh_all(false);
        }

        let mut export_done = None;
        if let Some(job) = &mut self.export {
            if job.handle.as_ref().is_some_and(|h| h.is_finished()) {
                export_done = job.handle.take().map(|h| h.join());
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        if let Some(res) = export_done {
            self.export = None;
            self.status = match res {
                Ok(Ok(s)) => {
                    let mut msg = format!(
                        "Export fertig: {} übertragen, {} übersprungen",
                        fmt_count(s.transferred),
                        fmt_count(s.skipped)
                    );
                    if !s.errors.is_empty() {
                        msg.push_str(&format!(
                            ", {} Fehler (z. B. {})",
                            s.errors.len(),
                            s.errors[0]
                        ));
                    }
                    msg
                }
                Ok(Err(e)) => format!("⚠ Export: {e}"),
                Err(_) => "⚠ Export-Thread abgestürzt".into(),
            };
            self.meta.clear();
            self.refresh_all(false);
        }
    }

    fn receive_images(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.loader.rx.try_recv() {
            match msg.image {
                Ok(img) if msg.preview => {
                    if let Some(p) = &mut self.preview {
                        if self.ids.get(p.index) == Some(&msg.id) {
                            let tex = ctx.load_texture(
                                format!("preview-{}", msg.id),
                                img,
                                egui::TextureOptions::LINEAR,
                            );
                            p.tex = Some((msg.id, tex));
                        }
                    }
                }
                Ok(img) => {
                    let tex =
                        ctx.load_texture(format!("t{}", msg.id), img, egui::TextureOptions::LINEAR);
                    self.textures.insert(msg.id, (tex, self.frame_no));
                }
                Err(e) if msg.preview => {
                    if let Some(p) = &mut self.preview {
                        p.error = Some((msg.id, e));
                    }
                }
                Err(_) => {
                    self.failed.insert(msg.id);
                }
            }
        }
    }

    fn evict(&mut self) {
        if self.textures.len() > MAX_TEXTURES {
            let mut v: Vec<(i64, u64)> = self.textures.iter().map(|(k, (_, u))| (*k, *u)).collect();
            v.sort_by_key(|x| x.1);
            let remove = self.textures.len() - MAX_TEXTURES * 3 / 4;
            for (k, used) in v.into_iter().take(remove) {
                if used + 1 >= self.frame_no {
                    break;
                }
                self.textures.remove(&k);
            }
        }
        if self.meta.len() > MAX_META {
            self.meta.clear();
        }
    }

    // ----------------------------------------------------------- Tastatur

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() || self.confirm.is_some() {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for ev in events {
            if let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = ev
            {
                self.on_key(key, modifiers);
            }
        }
    }

    fn on_key(&mut self, key: Key, m: Modifiers) {
        let digit = match key {
            Key::Num0 => Some(0u8),
            Key::Num1 => Some(1),
            Key::Num2 => Some(2),
            Key::Num3 => Some(3),
            Key::Num4 => Some(4),
            Key::Num5 => Some(5),
            Key::Num6 => Some(6),
            Key::Num7 => Some(7),
            Key::Num8 => Some(8),
            Key::Num9 => Some(9),
            _ => None,
        };
        if let Some(d) = digit {
            if d == 0 {
                self.clear_categories();
            } else if let Some(c) = self.categories.iter().find(|c| c.hotkey == Some(d)) {
                let id = c.id;
                self.toggle_category(id);
            } else {
                self.status = format!("Taste {d} ist keiner Kategorie zugewiesen");
            }
            return;
        }
        let cols = self.cols.max(1) as isize;
        let page = ((self.viewport_h / (self.thumb_px + SPACING))
            .floor()
            .max(1.0) as isize)
            * cols;
        let in_preview = self.preview.is_some();
        match key {
            Key::F5 => self.refresh_all(false),
            Key::Escape if in_preview => self.preview = None,
            Key::Escape => {
                self.selection.clear();
            }
            Key::Enter | Key::Space if in_preview => self.preview = None,
            Key::Enter | Key::Space => {
                if let Some(c) = self.cursor.or((!self.ids.is_empty()).then_some(0)) {
                    self.open_preview(c);
                }
            }
            Key::ArrowLeft => self.move_cursor(-1, m.shift && !in_preview),
            Key::ArrowRight => self.move_cursor(1, m.shift && !in_preview),
            Key::ArrowUp if !in_preview => self.move_cursor(-cols, m.shift),
            Key::ArrowDown if !in_preview => self.move_cursor(cols, m.shift),
            Key::PageUp => {
                self.move_cursor(if in_preview { -1 } else { -page }, m.shift && !in_preview)
            }
            Key::PageDown => {
                self.move_cursor(if in_preview { 1 } else { page }, m.shift && !in_preview)
            }
            Key::Home if !self.ids.is_empty() => self.set_cursor(0, m.shift && !in_preview),
            Key::End if !self.ids.is_empty() => {
                self.set_cursor(self.ids.len() - 1, m.shift && !in_preview)
            }
            Key::A if m.command && !in_preview => {
                self.selection = self.ids.iter().copied().collect();
            }
            _ => {}
        }
    }

    // ----------------------------------------------------------- UI: Panels

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("📷 Phototool");
                ui.separator();
                ui.label(format!(
                    "{} Fotos in Ansicht",
                    fmt_count(self.ids.len() as u64)
                ));
                if !self.selection.is_empty() {
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "{} ausgewählt",
                            fmt_count(self.selection.len() as u64)
                        ))
                        .strong(),
                    );
                    if ui.small_button("Auswahl aufheben").clicked() {
                        self.selection.clear();
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("🔄 Aktualisieren (F5)").clicked() {
                        self.refresh_all(false);
                    }
                    ui.add(
                        egui::Slider::new(&mut self.thumb_px, 80.0..=400.0)
                            .show_value(false)
                            .text("Größe"),
                    );
                });
            });
        });
    }

    fn bottom_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("bottom").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(job) = &self.scan {
                    let p = &job.progress;
                    let root = p.current_root.lock().map(|s| s.clone()).unwrap_or_default();
                    match p.phase.load(Ordering::Relaxed) {
                        scanner::PHASE_WALK => {
                            ui.spinner();
                            ui.label(format!(
                                "Durchsuche {root} … {} Fotos gefunden",
                                fmt_count(p.found.load(Ordering::Relaxed))
                            ));
                        }
                        scanner::PHASE_ANALYZE => {
                            let total = p.to_process.load(Ordering::Relaxed);
                            let done = p.processed.load(Ordering::Relaxed);
                            ui.add(
                                egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                                    .desired_width(260.0)
                                    .text(format!(
                                        "Analysiere {} / {}",
                                        fmt_count(done),
                                        fmt_count(total)
                                    )),
                            );
                        }
                        _ => {
                            ui.spinner();
                            ui.label("Aktualisiere Index …");
                        }
                    }
                    if ui.button("Abbrechen").clicked() {
                        p.cancel.store(true, Ordering::Relaxed);
                    }
                    ui.separator();
                }
                if let Some(job) = &self.export {
                    let total = job.progress.total.load(Ordering::Relaxed);
                    let done = job.progress.done.load(Ordering::Relaxed);
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                            .desired_width(220.0)
                            .text(format!(
                                "{}: {} / {}",
                                job.label,
                                fmt_count(done),
                                fmt_count(total)
                            )),
                    );
                    if ui.button("Abbrechen").clicked() {
                        job.progress.cancel.store(true, Ordering::Relaxed);
                    }
                    ui.separator();
                }
                ui.label(&self.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(format!(
                        "Bibliothek: {} Fotos · {}",
                        fmt_count(self.total),
                        human_bytes(self.total_bytes)
                    ));
                });
            });
        });
    }

    fn side_panel(&mut self, ctx: &egui::Context) {
        let mut actions: Vec<Action> = Vec::new();
        egui::SidePanel::left("side")
            .resizable(true)
            .default_width(290.0)
            .width_range(220.0..=500.0)
            .show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                self.side_roots(ui, &mut actions);
                ui.separator();
                self.side_categories(ui, &mut actions);
                ui.separator();
                self.side_filters(ui);
                ui.separator();
                ui.checkbox(&mut self.auto_advance, "Nach Zuweisung zum nächsten Foto")
                    .on_hover_text("Gilt, wenn genau ein Foto ausgewählt ist bzw. in der Einzelansicht");
                egui::CollapsingHeader::new("⌨ Tastenkürzel").default_open(false).show(ui, |ui| {
                    egui::Grid::new("keys").num_columns(2).striped(true).show(ui, |ui| {
                        for (k, v) in [
                            ("1 – 9", "Kategorie umschalten"),
                            ("0", "Alle Kategorien entfernen"),
                            ("Pfeiltasten", "Navigieren"),
                            ("Umschalt + Pfeile", "Auswahl erweitern"),
                            ("Strg + Klick", "Einzeln (ab)wählen"),
                            ("Strg + A", "Alles auswählen"),
                            ("Enter / Leertaste", "Einzelansicht"),
                            ("Esc", "Zurück / Auswahl aufheben"),
                            ("F5", "Ansicht aktualisieren"),
                        ] {
                            ui.strong(k);
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                });
            });
        });
        for a in actions {
            self.run_action(a);
        }
    }

    fn side_roots(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.heading("📁 Fotoordner");
        if self.roots.is_empty() {
            ui.weak("Noch keine Ordner – füge einen hinzu.");
        }
        let scanning = self.scan.is_some();
        for r in &self.roots {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!scanning, |ui| {
                    if ui
                        .small_button("🔄")
                        .on_hover_text("Ordner neu scannen")
                        .clicked()
                    {
                        actions.push(Action::Scan(vec![r.id]));
                    }
                });
                if ui
                    .small_button("✖")
                    .on_hover_text("Aus Bibliothek entfernen (Dateien bleiben erhalten)")
                    .clicked()
                {
                    actions.push(Action::AskRemoveRoot(r.id));
                }
                let reachable = std::path::Path::new(&r.path).is_dir();
                let mut text = RichText::new(format!("{} ({})", r.path, fmt_count(r.count)));
                if !reachable {
                    text = text.color(ui.visuals().warn_fg_color);
                }
                ui.add(egui::Label::new(text).truncate()).on_hover_text(
                    match (&r.last_scan, reachable) {
                        (_, false) => format!("{}\nNicht erreichbar – Laufwerk getrennt?", r.path),
                        (Some(s), _) => format!("{}\nZuletzt gescannt: {s} (UTC)", r.path),
                        (None, _) => format!("{}\nNoch nie gescannt", r.path),
                    },
                );
            });
        }
        ui.horizontal(|ui| {
            if ui.button("➕ Ordner hinzufügen …").clicked() {
                actions.push(Action::AddRoot);
            }
            if ui
                .add_enabled(
                    !scanning && !self.roots.is_empty(),
                    egui::Button::new("🔄 Alle scannen"),
                )
                .clicked()
            {
                actions.push(Action::Scan(self.roots.iter().map(|r| r.id).collect()));
            }
        });
    }

    fn side_categories(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.heading("🏷 Kategorien");
        let cur = self.filter.category;
        if ui
            .selectable_label(
                cur == CategoryFilter::All,
                format!("Alle Fotos ({})", fmt_count(self.total)),
            )
            .clicked()
        {
            actions.push(Action::Filter(CategoryFilter::All));
        }
        if ui
            .selectable_label(
                cur == CategoryFilter::Uncategorized,
                format!("Unkategorisiert ({})", fmt_count(self.uncategorized)),
            )
            .clicked()
        {
            actions.push(Action::Filter(CategoryFilter::Uncategorized));
        }
        for c in &self.categories {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 5.0, cat_color(c.id));

                if let Some((rid, text)) = &mut self.rename {
                    if *rid == c.id {
                        let resp = ui.text_edit_singleline(text);
                        resp.request_focus();
                        if resp.lost_focus() {
                            actions.push(Action::FinishRename);
                        }
                        return;
                    }
                }
                let key = c.hotkey.map(|k| format!("[{k}] ")).unwrap_or_default();
                let resp = ui.selectable_label(
                    cur == CategoryFilter::Category(c.id),
                    format!("{key}{} ({})", c.name, fmt_count(c.count)),
                );
                if resp.clicked() {
                    actions.push(Action::Filter(CategoryFilter::Category(c.id)));
                }
                resp.on_hover_text("Rechtsklick für weitere Aktionen")
                    .context_menu(|ui| {
                        if ui.button("Auswahl zuweisen/entfernen").clicked() {
                            actions.push(Action::Toggle(c.id));
                            ui.close_menu();
                        }
                        ui.menu_button("Tastenkürzel", |ui| {
                            for k in 1..=9u8 {
                                if ui.button(k.to_string()).clicked() {
                                    actions.push(Action::SetHotkey(c.id, Some(k)));
                                    ui.close_menu();
                                }
                            }
                            if ui.button("keins").clicked() {
                                actions.push(Action::SetHotkey(c.id, None));
                                ui.close_menu();
                            }
                        });
                        if ui.button("Umbenennen").clicked() {
                            actions.push(Action::StartRename(c.id));
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("📤 Exportieren (kopieren) …").clicked() {
                            actions.push(Action::AskExport(c.id, ExportMode::Copy));
                            ui.close_menu();
                        }
                        if ui.button("📦 Exportieren (verschieben) …").clicked() {
                            actions.push(Action::AskExport(c.id, ExportMode::Move));
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("🗑 Kategorie löschen").clicked() {
                            actions.push(Action::AskDeleteCategory(c.id));
                            ui.close_menu();
                        }
                    });
            });
        }
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.new_category)
                    .hint_text("Neue Kategorie …")
                    .desired_width(170.0),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if ui.button("➕").clicked() || enter {
                actions.push(Action::CreateCategory);
            }
        });
    }

    fn side_filters(&mut self, ui: &mut egui::Ui) {
        ui.heading("🔍 Filter");
        let mut f = self.filter.clone();
        egui::Grid::new("filters")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label("Jahr");
                egui::ComboBox::from_id_salt("year")
                    .selected_text(
                        f.year
                            .map(|y| y.to_string())
                            .unwrap_or_else(|| "Alle".into()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut f.year, None, "Alle");
                        for (y, n) in &self.years {
                            ui.selectable_value(
                                &mut f.year,
                                Some(*y),
                                format!("{y} ({})", fmt_count(*n)),
                            );
                        }
                    });
                ui.end_row();

                ui.label("Ordner");
                let root_name = f
                    .root
                    .and_then(|id| self.roots.iter().find(|r| r.id == id))
                    .map(|r| r.path.clone())
                    .unwrap_or_else(|| "Alle".into());
                egui::ComboBox::from_id_salt("root")
                    .selected_text(root_name)
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut f.root, None, "Alle");
                        for r in &self.roots {
                            ui.selectable_value(&mut f.root, Some(r.id), &r.path);
                        }
                    });
                ui.end_row();

                ui.label("Sortierung");
                egui::ComboBox::from_id_salt("sort")
                    .selected_text(match f.sort {
                        SortOrder::DateAsc => "Älteste zuerst",
                        SortOrder::DateDesc => "Neueste zuerst",
                        SortOrder::Path => "Pfad",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut f.sort, SortOrder::DateAsc, "Älteste zuerst");
                        ui.selectable_value(&mut f.sort, SortOrder::DateDesc, "Neueste zuerst");
                        ui.selectable_value(&mut f.sort, SortOrder::Path, "Pfad");
                    });
                ui.end_row();

                ui.label("Pfad enthält");
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.search_edit)
                            .hint_text("z. B. Urlaub")
                            .desired_width(140.0),
                    );
                    if resp.lost_focus() {
                        f.search = self.search_edit.clone();
                    }
                    if !self.search_edit.is_empty() && ui.small_button("✖").clicked() {
                        self.search_edit.clear();
                        f.search.clear();
                    }
                });
                ui.end_row();
            });
        if f != self.filter {
            self.set_filter(f);
        }
    }

    fn run_action(&mut self, a: Action) {
        match a {
            Action::Filter(c) => {
                let f = Filter {
                    category: c,
                    ..self.filter.clone()
                };
                self.set_filter(f);
            }
            Action::AddRoot => {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title("Fotoordner wählen")
                    .pick_folder()
                {
                    let r = self.db.add_root(&dir);
                    if let Some(id) = self.report(r) {
                        self.refresh_lists();
                        self.start_scan(vec![id]);
                    }
                }
            }
            Action::Scan(ids) => self.start_scan(ids),
            Action::AskRemoveRoot(id) => {
                if let Some(r) = self.roots.iter().find(|r| r.id == id) {
                    self.confirm = Some(Confirm::RemoveRoot {
                        id,
                        path: r.path.clone(),
                    });
                }
            }
            Action::CreateCategory => {
                let name = self.new_category.trim().to_string();
                if name.is_empty() {
                    return;
                }
                let r = self.db.create_category(&name);
                if self.report(r).is_some() {
                    self.new_category.clear();
                    self.refresh_categories();
                    self.status = format!("Kategorie „{name}“ angelegt");
                }
            }
            Action::SetHotkey(id, k) => {
                let r = self.db.set_hotkey(id, k);
                self.report(r);
                self.refresh_categories();
            }
            Action::AskExport(cat, mode) => {
                let Some(c) = self.categories.iter().find(|c| c.id == cat).cloned() else {
                    return;
                };
                if c.count == 0 {
                    self.status = format!("„{}“ enthält keine Fotos", c.name);
                    return;
                }
                if let Some(dest) = rfd::FileDialog::new()
                    .set_title("Zielordner wählen")
                    .pick_folder()
                {
                    self.confirm = Some(Confirm::Export {
                        cat,
                        name: c.name,
                        count: c.count,
                        dest,
                        mode,
                        by_year: true,
                    });
                }
            }
            Action::AskDeleteCategory(id) => {
                if let Some(c) = self.categories.iter().find(|c| c.id == id) {
                    self.confirm = Some(Confirm::DeleteCategory {
                        id,
                        name: c.name.clone(),
                        count: c.count,
                    });
                }
            }
            Action::StartRename(id) => {
                if let Some(c) = self.categories.iter().find(|c| c.id == id) {
                    self.rename = Some((id, c.name.clone()));
                }
            }
            Action::FinishRename => {
                if let Some((id, name)) = self.rename.take() {
                    let r = self.db.rename_category(id, &name);
                    self.report(r);
                    self.refresh_categories();
                }
            }
            Action::Toggle(id) => self.toggle_category(id),
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut c) = self.confirm.take() else {
            return;
        };
        let mut decision: Option<bool> = None;
        egui::Window::new("Bitte bestätigen")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                match &mut c {
                    Confirm::RemoveRoot { path, .. } => {
                        ui.label(format!("Ordner „{path}“ aus der Bibliothek entfernen?"));
                        ui.label("Die Dateien bleiben unangetastet, aber die Kategorie-Zuordnungen dieser Fotos gehen verloren.");
                    }
                    Confirm::DeleteCategory { name, count, .. } => {
                        ui.label(format!("Kategorie „{name}“ löschen?"));
                        ui.label(format!("{} Foto-Zuordnungen werden entfernt. Die Dateien bleiben erhalten.", fmt_count(*count)));
                    }
                    Confirm::Export { name, count, dest, mode, by_year, .. } => {
                        let verb = if *mode == ExportMode::Move { "verschieben" } else { "kopieren" };
                        ui.label(format!("{} Fotos aus „{name}“ {verb} nach:", fmt_count(*count)));
                        ui.monospace(dest.join(phototool::util::sanitize_filename(name)).display().to_string());
                        ui.checkbox(by_year, "Unterordner pro Jahr anlegen");
                        if *mode == ExportMode::Move {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "Die Originaldateien werden verschoben. Der Zielordner wird automatisch \
                                 in die Bibliothek aufgenommen, damit Kategorien erhalten bleiben.",
                            );
                        }
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Ja, ausführen").clicked() {
                        decision = Some(true);
                    }
                    if ui.button("Abbrechen").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        decision = Some(false);
                    }
                });
            });
        match decision {
            None => self.confirm = Some(c),
            Some(false) => {}
            Some(true) => match c {
                Confirm::RemoveRoot { id, .. } => {
                    let r = self.db.remove_root(id);
                    if self.report(r).is_some() {
                        if self.filter.root == Some(id) {
                            self.filter.root = None;
                        }
                        self.meta.clear();
                        self.refresh_all(false);
                    }
                }
                Confirm::DeleteCategory { id, .. } => {
                    let r = self.db.delete_category(id);
                    if self.report(r).is_some() {
                        if self.filter.category == CategoryFilter::Category(id) {
                            self.filter.category = CategoryFilter::All;
                        }
                        self.meta.clear();
                        self.refresh_all(false);
                    }
                }
                Confirm::Export {
                    cat,
                    dest,
                    mode,
                    by_year,
                    ..
                } => self.start_export(cat, dest, mode, by_year),
            },
        }
    }

    // ----------------------------------------------------------- UI: Raster

    fn grid(&mut self, ui: &mut egui::Ui) {
        let n = self.ids.len();
        if n == 0 {
            ui.centered_and_justified(|ui| {
                ui.label(if self.roots.is_empty() {
                    "Füge links einen Fotoordner hinzu – der Scan startet automatisch."
                } else if self.scan.is_some() {
                    "Scan läuft …"
                } else {
                    "Keine Fotos für diesen Filter."
                });
            });
            return;
        }
        ui.spacing_mut().item_spacing = egui::vec2(SPACING, SPACING);
        let cell = self.thumb_px;
        let cols = ((ui.available_width() + SPACING) / (cell + SPACING))
            .floor()
            .max(1.0) as usize;
        self.cols = cols;
        let rows = n.div_ceil(cols);

        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(off) = self.pending_scroll.take() {
            area = area.vertical_scroll_offset(off);
        }
        let out = area.show_rows(ui, cell, rows, |ui, range| {
            let first = range.start * cols;
            let visible_end = (range.end * cols).min(n);
            // Zwei Zeilen Vorlauf in Scrollrichtung
            let prefetch_end = ((range.end + 2) * cols).min(n);
            let ids: Vec<i64> = self.ids[first..prefetch_end].to_vec();
            self.ensure_meta(&ids);
            let wanted: Vec<i64> = ids
                .iter()
                .copied()
                .filter(|id| !self.textures.contains_key(id) && !self.failed.contains(id))
                .collect();
            self.update_wanted(wanted);

            for row in range {
                ui.horizontal(|ui| {
                    for c in 0..cols {
                        let idx = row * cols + c;
                        if idx >= visible_end {
                            break;
                        }
                        self.cell(ui, idx, cell);
                    }
                });
            }
        });
        self.scroll_offset = out.state.offset.y;
        self.viewport_h = out.inner_rect.height();
    }

    fn cell(&mut self, ui: &mut egui::Ui, idx: usize, size: f32) {
        let id = self.ids[idx];
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let visuals = ui.visuals();
            painter.rect_filled(rect, 4.0, visuals.extreme_bg_color);
            if let Some((tex, used)) = self.textures.get_mut(&id) {
                *used = self.frame_no;
                let ts = tex.size_vec2();
                let scale = (size / ts.x).min(size / ts.y);
                let r = egui::Rect::from_center_size(rect.center(), ts * scale);
                painter.image(
                    tex.id(),
                    r,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                let label = if self.failed.contains(&id) {
                    self.meta
                        .get(&id)
                        .and_then(|m| {
                            std::path::Path::new(&m.name)
                                .extension()
                                .map(|e| e.to_string_lossy().to_uppercase())
                        })
                        .unwrap_or_else(|| "?".into())
                } else {
                    "…".to_string()
                };
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(16.0),
                    visuals.weak_text_color(),
                );
            }
            if let Some(m) = self.meta.get(&id) {
                let mut x = rect.left() + 9.0;
                for cid in &m.categories {
                    let p = egui::pos2(x, rect.bottom() - 9.0);
                    painter.circle_filled(p, 6.0, cat_color(*cid));
                    painter.circle_stroke(
                        p,
                        6.0,
                        Stroke::new(1.5_f32, Color32::from_black_alpha(160)),
                    );
                    x += 14.0;
                }
            }
            let accent = visuals.selection.bg_fill;
            if self.selection.contains(&id) {
                painter.rect_filled(rect, 4.0, accent.linear_multiply(0.25));
                painter.rect_stroke(
                    rect,
                    4.0,
                    Stroke::new(3.0_f32, accent),
                    egui::StrokeKind::Inside,
                );
            } else if self.cursor == Some(idx) {
                painter.rect_stroke(
                    rect,
                    4.0,
                    Stroke::new(1.5_f32, accent),
                    egui::StrokeKind::Inside,
                );
            }
        }

        if resp.double_clicked() {
            self.open_preview(idx);
        } else if resp.clicked() {
            let m = ui.input(|i| i.modifiers);
            self.click(idx, m);
        }
        if let Some(m) = self.meta.get(&id) {
            let cats: Vec<String> = m
                .categories
                .iter()
                .filter_map(|c| {
                    self.categories
                        .iter()
                        .find(|x| x.id == *c)
                        .map(|x| x.name.clone())
                })
                .collect();
            resp.on_hover_ui_at_pointer(|ui| {
                ui.strong(&m.name);
                ui.label(format!(
                    "{}{}",
                    m.date,
                    if m.date_exif { "" } else { " (Dateidatum)" }
                ));
                if let Some(c) = &m.camera {
                    ui.label(c);
                }
                if let (Some(w), Some(h)) = (m.width, m.height) {
                    ui.label(format!("{w} × {h} px · {}", human_bytes(m.size)));
                } else {
                    ui.label(human_bytes(m.size));
                }
                ui.weak(&m.dir);
                if !cats.is_empty() {
                    ui.label(format!("🏷 {}", cats.join(", ")));
                }
            });
        }
    }

    // ----------------------------------------------------------- UI: Vorschau

    fn preview_view(&mut self, ui: &mut egui::Ui) {
        let Some(idx) = self.preview.as_ref().map(|p| p.index) else {
            return;
        };
        let Some(&id) = self.ids.get(idx) else {
            self.preview = None;
            return;
        };
        self.ensure_meta(&[id]);
        let meta = self.meta.get(&id).cloned();
        let n = self.ids.len();

        let mut nav: Option<isize> = None;
        let mut close = false;
        let mut toggle: Option<i64> = None;
        ui.horizontal(|ui| {
            if ui.button("⬅ Übersicht (Esc)").clicked() {
                close = true;
            }
            if ui.add_enabled(idx > 0, egui::Button::new("◀")).clicked() {
                nav = Some(-1);
            }
            if ui
                .add_enabled(idx + 1 < n, egui::Button::new("▶"))
                .clicked()
            {
                nav = Some(1);
            }
            ui.label(format!(
                "{} / {}",
                fmt_count(idx as u64 + 1),
                fmt_count(n as u64)
            ));
            if let Some(m) = &meta {
                ui.separator();
                ui.strong(&m.name);
                ui.label(&m.date);
                if let Some(c) = &m.camera {
                    ui.weak(c);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for c in &self.categories {
                let on = meta.as_ref().is_some_and(|m| m.categories.contains(&c.id));
                let key = c.hotkey.map(|k| format!("{k} · ")).unwrap_or_default();
                let text = RichText::new(format!("{key}{}", c.name)).color(if on {
                    Color32::WHITE
                } else {
                    cat_color(c.id)
                });
                let btn = egui::Button::new(text)
                    .fill(if on {
                        cat_color(c.id)
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(Stroke::new(1.0_f32, cat_color(c.id)));
                if ui.add(btn).clicked() {
                    toggle = Some(c.id);
                }
            }
            if self.categories.is_empty() {
                ui.weak("Lege links Kategorien an, um Fotos per Taste 1–9 zuzuordnen.");
            }
        });
        ui.separator();

        let avail = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(avail, Sense::click());
        let p = self.preview.as_ref().unwrap();
        let tex = p
            .tex
            .as_ref()
            .filter(|(tid, _)| *tid == id)
            .map(|(_, t)| t)
            .or_else(|| self.textures.get(&id).map(|(t, _)| t));
        if let Some(tex) = tex {
            let ts = tex.size_vec2();
            let scale = (avail.width() / ts.x).min(avail.height() / ts.y);
            let r = egui::Rect::from_center_size(avail.center(), ts * scale);
            ui.painter().image(
                tex.id(),
                r,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let loading = p.tex.as_ref().is_none_or(|(tid, _)| *tid != id);
        if let Some((eid, err)) = &p.error {
            if *eid == id && tex.is_none() {
                ui.painter().text(
                    avail.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("Vorschau nicht möglich:\n{err}"),
                    egui::FontId::proportional(16.0),
                    ui.visuals().warn_fg_color,
                );
            }
        } else if loading {
            ui.put(
                egui::Rect::from_center_size(avail.center(), egui::vec2(32.0, 32.0)),
                egui::Spinner::new(),
            );
        }
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let rel = (pos.x - avail.left()) / avail.width();
                if rel < 0.33 {
                    nav = Some(-1);
                } else if rel > 0.67 {
                    nav = Some(1);
                }
            }
        }

        if let Some(c) = toggle {
            self.toggle_category(c);
        }
        if let Some(d) = nav {
            self.move_cursor(d, false);
        }
        if close {
            self.preview = None;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame_no += 1;
        self.receive_images(ctx);
        self.poll_jobs(ctx);
        self.handle_keys(ctx);
        self.top_bar(ctx);
        self.bottom_bar(ctx);
        self.side_panel(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.preview.is_some() {
                self.preview_view(ui);
            } else {
                self.grid(ui);
            }
        });
        self.dialogs(ctx);
        self.evict();
    }
}
