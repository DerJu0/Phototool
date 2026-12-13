//! Desktop-Oberfläche (egui/eframe).
//!
//! Performance-Grundsätze:
//! * Die Ansicht hält nur eine Liste von Foto-IDs (8 Byte je Foto) im Speicher.
//! * Das Raster ist virtualisiert: nur sichtbare Zeilen werden gezeichnet,
//!   Metadaten nur für sichtbare Fotos aus der Datenbank geholt.
//! * Thumbnails werden asynchron geladen; GPU-Texturen werden per LRU begrenzt.
//!
//! Aufteilung: `mod.rs` = Zustand und Logik, `views.rs` = Darstellung,
//! `theme.rs` = Erscheinungsbild und Widgets, `loader.rs` = Hintergrund-Lader.

mod calendar;
mod catpick;
mod compare;
mod data;
mod dups;
mod loader;
mod map;
mod menus;
mod places;
mod props;
mod rawedit;
mod stats;
mod syncui;
mod theme;
mod updater;
mod views;
mod watch;

use anyhow::Result;
use eframe::egui::{self, Key, Modifiers};
use loader::{Job, JobKind, Loader};
use phototool::db::{
    Category, CategoryFilter, Db, Facet, Filter, Photo, Root, SortOrder, Stats, Tag,
};
use phototool::export::{self, ExportMode, ExportProgress, ExportSource, ExportStats};
use phototool::library::Library;
use phototool::scanner::{self, ScanProgress};
use phototool::search::SearchScope;
use phototool::thumbs::ThumbCache;
use phototool::util::fmt_count;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use theme::Toast;

/// Hintergrundaufgabe: Meldung + betroffene Foto-IDs
type BgHandle = JoinHandle<Result<(String, Vec<i64>), String>>;

/// (Auswahl-Generation, Vorschau-Index, Cursor)
type TargetKey = (u64, Option<usize>, Option<usize>);

const MAX_TEXTURES: usize = 2000;
/// Höchstzahl großer Rasterbilder (768 px, je ~2 MB Grafikspeicher inkl. Mipmaps).
const MAX_HIRES: usize = 150;
const MAX_META: usize = 50_000;
/// Bis zu dieser Auswahlgröße zeigt der Info-Bereich Kategorien/Tags je Foto an.
const INSPECT_LIMIT: usize = 5000;
const PREVIEW_MAX: u32 = 2560;
const SPACING: f32 = 8.0;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(350);

pub fn run(lib: Library) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Phototool")
            .with_icon(Arc::new(theme::icon_data()))
            .with_inner_size([1280.0, 800.0])
            .with_maximized(true)
            .with_min_inner_size([900.0, 560.0]),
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
    /// Zoom relativ zur eingepassten Größe (1 = ganzes Bild sichtbar)
    zoom: f32,
    /// Verschiebung des Bildmittelpunkts (Bildschirmpunkte)
    pan: egui::Vec2,
    /// Volle Auflösung wurde bereits angefordert
    hires_requested: bool,
    /// Zoomwert, bei dem ein Bildpunkt einem Bildschirmpunkt entspricht (100 %)
    one_to_one: f32,
}

impl Preview {
    fn new(index: usize) -> Self {
        Self {
            index,
            tex: None,
            error: None,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            hires_requested: false,
            one_to_one: 1.0,
        }
    }

    /// Zoomt um `factor` um den Punkt `anchor` (relativ zur Bildflächen-Mitte).
    fn zoom_by(&mut self, factor: f32, anchor: egui::Vec2, max_zoom: f32) {
        let new = (self.zoom * factor).clamp(1.0, max_zoom.max(1.0));
        let f = new / self.zoom;
        // Der Bildpunkt unter `anchor` bleibt an Ort und Stelle
        self.pan = anchor - (anchor - self.pan) * f;
        self.zoom = new;
        if self.zoom <= 1.0001 {
            self.pan = egui::Vec2::ZERO;
        }
    }

    fn reset_zoom(&mut self) {
        self.zoom = 1.0;
        self.pan = egui::Vec2::ZERO;
    }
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
    DeleteTag {
        id: i64,
        name: String,
        count: u64,
    },
    Trash {
        ids: Vec<i64>,
        bytes: u64,
    },
    Export {
        source: ExportSource,
        name: String,
        count: u64,
        dest: PathBuf,
        mode: ExportMode,
        by_year: bool,
    },
}

#[derive(Clone)]
enum Rename {
    Category(i64, String),
    Tag(i64, String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThemeChoice {
    System,
    Dark,
    Light,
}

/// Vorschlag in der Suchleiste.
#[derive(Clone)]
struct Suggestion {
    scope: SearchScope,
    value: String,
    count: u64,
}

enum Action {
    CategoryFilter(CategoryFilter),
    /// Filter „Ohne Ort“ ein/aus
    ToggleNoLocation,
    ToggleTagFilter(i64),
    /// Hauptkategorie aus den Ergebnissen ausschließen / wieder einbeziehen
    ToggleExcludeCategory(i64),
    /// Unterkategorie aus den Ergebnissen ausschließen / wieder einbeziehen
    ToggleExcludeTag(i64),
    /// RAW-Dateien der gewählten Fotos im Bearbeitungsprogramm öffnen
    OpenRaw,
    /// Fenster „RAW-Dateien“ öffnen
    OpenRawWindow,
    /// Fenster „Synchronisierung“ öffnen
    OpenSyncWindow,
    /// RAW-Ordner wählen und verknüpfen (für einen Bibliotheksordner oder alle)
    LinkRaw(Option<i64>),
    /// Verknüpfung eines RAW-Ordners lösen (Index)
    UnlinkRaw(usize),
    ToggleYear(i32),
    ToggleRoot(i64),
    ResetFilters,
    SetFilter(Filter),
    AddRoot,
    Scan(Vec<i64>),
    AskRemoveRoot(i64),
    Reveal(String),
    CreateCategory,
    /// Eingabefeld für eine neue Unterkategorie unter dieser Hauptkategorie öffnen
    StartNewSub(i64),
    CreateSub,
    /// Unterkategorie einer anderen (oder keiner) Hauptkategorie zuordnen
    SetSubParent(i64, Option<i64>),
    SetHotkey(i64, Option<u8>),
    AskExport(ExportSource, ExportMode),
    /// Ausgewählte Fotos in einen Ordner kopieren/verschieben
    AskCopySelection(ExportMode),
    AskDeleteCategory(i64),
    AskDeleteTag(i64),
    StartRename(Rename),
    FinishRename,
    CancelRename,
    ToggleCategory(i64),
    ClearCategories,
    AddTag(String),
    /// Tag für die Auswahl umschalten (alle haben ihn → entfernen, sonst hinzufügen)
    ToggleTag(i64),
    FocusTagInput,
    OpenPreview(usize),
    OpenExternal(String),
    OpenProps(i64),
    ShowOnMap(i64),
    SetView(ViewMode),
    ShowArea([f64; 4]),
    ToggleSidebar,
    /// Datumsfilter setzen (Wert in Such-Syntax, z. B. 01.01.2026) oder entfernen
    SetDate(Option<String>),
    /// Einzelansicht: zwischen „Einpassen“ und 100 % wechseln
    ToggleZoom,
    /// Suchbegriff eines Bereichs setzen/entfernen (z. B. Sterne, Farbe)
    SetScopeTerm(SearchScope, Option<String>),
    SetRating(u8),
    SetLabel(u8),
    OpenCompare,
    StartDuplicateSearch,
    /// Fotos in den Papierkorb (nach Bestätigung)
    AskTrash(Vec<i64>),
    TagPhotos(Vec<i64>, String),
    OpenStats,
    ClearSelection,
    /// Ort-Dialog: (bearbeiteter Ort), vorbelegte Koordinaten, Auswahl zuweisen
    OpenPlaceDialog(Option<(i64, String, f64, f64)>, Option<(f64, f64)>, bool),
    AssignPlace(i64),
    /// Ausgewählte Fotos an diese Position setzen (ohne gespeicherten Ort)
    SetLocation(f64, f64),
    ClearLocation,
    DeletePlace(i64),
    ShowPlace(i64),
    /// Nur einen Hinweis anzeigen
    Hint(String),
    /// Fenster „Daten & Speicherort“
    OpenDataWindow,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Grid,
    Map,
    Duplicates,
}

struct App {
    lib: Library,
    db: Db,
    loader: Loader,
    logo: egui::TextureHandle,

    // Filter & Suche
    filter: Filter,
    search_text: String,
    search_dirty: Option<Instant>,
    search_sel: usize,
    search_nav: bool,
    search_popup_closed: bool,
    focus_search: bool,

    // Ansicht
    ids: Vec<i64>,
    meta: HashMap<i64, Photo>,
    textures: HashMap<i64, (egui::TextureHandle, u64)>,
    failed: HashSet<i64>,
    /// Fotos, deren große Rasterstufe geladen (oder versucht) wurde
    hires: HashSet<i64>,
    last_wanted: Vec<(i64, u32)>,
    frame_no: u64,

    selection: HashSet<i64>,
    cursor: Option<usize>,
    anchor: Option<usize>,
    /// Wird bei jeder Änderung von Auswahl/Ansicht erhöht (für den Ziel-Cache)
    sel_gen: u64,
    targets_cache: RefCell<Option<(TargetKey, Rc<Vec<i64>>)>>,

    // Karte, Eigenschaften, Kontextmenü
    view: ViewMode,
    map: map::MapView,
    map_dirty: bool,
    props: Option<props::PropsWindow>,
    deferred: Vec<Action>,
    sidebar_collapsed: bool,
    /// Ausgeblendete Bereiche der Seitenleiste (Schlüssel aus `views::SIDE_SECTIONS`)
    side_hidden: HashSet<String>,
    /// Reihenfolge der Seitenleisten-Bereiche (Schlüssel aus `views::SIDE_SECTIONS`)
    side_order: Vec<String>,
    /// Eingeklappte Seitenleisten-Bereiche
    side_collapsed: HashSet<String>,
    /// Bereich, dessen Überschrift gerade gezogen wird
    side_drag: Option<String>,
    /// Breite der rechten Werkzeugleisten-Gruppe (vom letzten Frame)
    toolbar_right_w: f32,
    /// Akzentfarbe geändert, aber noch nicht gespeichert (Farbwähler wird gezogen)
    accent_unsaved: bool,
    // Bibliotheksdaten
    categories: Vec<Category>,
    tags: Vec<Tag>,
    years: Vec<(i32, u64)>,
    roots: Vec<Root>,
    cameras: Vec<(String, u64)>,
    lenses: Vec<(String, u64)>,
    /// Fotos je Aufnahmetag (YYYY-MM-DD) – für Kalender und Datumsvorschläge
    day_counts: BTreeMap<String, u64>,
    /// Im Kalender angezeigter Monat (Jahr, Monat)
    cal_month: Option<(i32, u32)>,
    stats: Stats,
    /// Gespeicherte Orte
    places: Vec<phototool::db::Place>,
    /// Fotos je Format: Quer, Hoch, Quadratisch
    shape_counts: [u64; 3],

    // Layout & Einstellungen
    thumb_px: f32,
    /// Tatsächliche Kachelgröße (auf Breite verteilt)
    cell_px: f32,
    crop_tiles: bool,
    cols: usize,
    scroll_offset: f32,
    viewport_h: f32,
    pending_scroll: Option<f32>,
    auto_advance: bool,
    show_inspector: bool,
    show_help: bool,
    theme: ThemeChoice,

    // Eingaben
    new_category: String,
    /// Aufgeklappte Hauptkategorien in der Seitenleiste (nach dem Start alle zu)
    expanded: HashSet<i64>,
    /// Offenes Eingabefeld „neue Unterkategorie“: (Hauptkategorie, Text)
    new_sub: Option<(i64, String)>,
    focus_new_sub: bool,
    tag_input: String,
    focus_tag: bool,
    rename: Option<Rename>,
    focus_rename: bool,

    // Hintergrundaufgaben & Dialoge
    scan: Option<ScanJob>,
    export: Option<ExportJob>,
    preview: Option<Preview>,
    compare: Option<compare::Compare>,
    dups: dups::DupState,
    watcher: watch::Watcher,
    stats_window: Option<stats::StatsWindow>,
    /// Allgemeine Hintergrundaufgabe (z. B. Papierkorb): Beschriftung + Ergebnis
    bg_job: Option<(String, BgHandle)>,
    confirm: Option<Confirm>,
    place_dialog: Option<places::PlaceDialog>,
    data_win: Option<data::DataWindow>,
    /// Verknüpfte RAW-Ordner, Bearbeitungsprogramm, RAW-Index
    raw: rawedit::RawState,
    /// Synchronisierung über MariaDB/MySQL (optional)
    sync: syncui::SyncState,
    /// Kategorie-Schnellsuche (Strg+F in der Einzel-/Vergleichsansicht)
    catpick: Option<catpick::CatPick>,
    /// Beim Start auf GitHub nach neuen Versionen suchen
    update_check: bool,
    /// Gefundenes neueres Release
    update: Option<phototool::update::Release>,
    update_job: Option<updater::UpdateJob>,
    toasts: Vec<Toast>,
    /// Hinweis-Einblendungen: 0 = alle, 1 = nur Fehler, 2 = aus
    toast_mode: u8,
    status: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, lib: Library) -> Result<Self> {
        let db = Db::open(&lib.db_path())?;
        // Akzentfarbe vor dem Erzeugen der Styles setzen
        if let Some(c) = db.setting("accent").and_then(|s| theme::parse_hex(&s)) {
            theme::set_accent(c);
        }
        theme::install(&cc.egui_ctx);
        let cache = Arc::new(ThumbCache::new(lib.thumbs_dir()));
        let loader = Loader::new(
            cache,
            cc.egui_ctx.clone(),
            scanner::default_threads().min(8),
        );
        let setting = |k: &str| db.setting(k);
        let theme = match setting("theme").as_deref() {
            Some("dark") => ThemeChoice::Dark,
            Some("system") => ThemeChoice::System,
            // Standard: helles Industrie-Design
            _ => ThemeChoice::Light,
        };
        let thumb_px = setting("thumb_px")
            .and_then(|s| s.parse().ok())
            .unwrap_or(180.0);
        let show_inspector = setting("inspector").map(|s| s == "1").unwrap_or(true);
        let toast_mode: u8 = setting("toasts")
            .and_then(|s| s.parse().ok())
            .filter(|m| *m <= 2)
            .unwrap_or(0);
        // Standard: aus – nach dem Zuordnen bleibt das aktuelle Foto ausgewählt.
        // Gespeichert unter neuem Schlüssel, damit der alte Standard („an“) nicht nachwirkt.
        let auto_advance = setting("auto_advance_v2").is_some_and(|s| s == "1");
        let update_check = setting("update_check").map(|s| s == "1").unwrap_or(true);
        let watch_enabled = setting("watch").map(|s| s == "1").unwrap_or(true);
        let crop_tiles = setting("crop").map(|s| s == "1").unwrap_or(true);
        let sidebar_collapsed = setting("sidebar_collapsed").is_some_and(|s| s == "1");
        let side_hidden: HashSet<String> = setting("side_hidden")
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let side_order = views::side_order_from(&setting("side_order").unwrap_or_default());
        let side_collapsed: HashSet<String> = setting("side_collapsed")
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let map = map::MapView::new(lib.dir.join("tiles"), cc.egui_ctx.clone());
        let raw = rawedit::RawState::load(&db, &cc.egui_ctx);
        let sync = syncui::SyncState::load(&db, &cc.egui_ctx);
        let sort = match setting("sort").as_deref() {
            Some("desc") => SortOrder::DateDesc,
            Some("name") => SortOrder::Name,
            Some("path") => SortOrder::Path,
            _ => SortOrder::DateAsc,
        };
        let mut app = Self {
            logo: theme::load_logo(&cc.egui_ctx),
            lib,
            db,
            loader,
            filter: Filter {
                sort,
                ..Default::default()
            },
            search_text: String::new(),
            search_dirty: None,
            search_sel: 0,
            search_nav: false,
            search_popup_closed: false,
            focus_search: false,
            ids: Vec::new(),
            meta: HashMap::new(),
            textures: HashMap::new(),
            failed: HashSet::new(),
            last_wanted: Vec::new(),
            hires: HashSet::new(),
            frame_no: 0,
            selection: HashSet::new(),
            cursor: None,
            anchor: None,
            sel_gen: 0,
            targets_cache: RefCell::new(None),
            view: ViewMode::Grid,
            map,
            map_dirty: true,
            props: None,
            deferred: Vec::new(),
            sidebar_collapsed,
            side_hidden,
            side_order,
            side_collapsed,
            side_drag: None,
            toolbar_right_w: 480.0,
            accent_unsaved: false,
            categories: Vec::new(),
            tags: Vec::new(),
            years: Vec::new(),
            roots: Vec::new(),
            cameras: Vec::new(),
            lenses: Vec::new(),
            day_counts: BTreeMap::new(),
            cal_month: None,
            stats: Stats::default(),
            thumb_px,
            cell_px: thumb_px,
            crop_tiles,
            cols: 1,
            scroll_offset: 0.0,
            viewport_h: 600.0,
            pending_scroll: None,
            auto_advance,
            show_inspector,
            show_help: false,
            theme,
            new_category: String::new(),
            expanded: HashSet::new(),
            new_sub: None,
            focus_new_sub: false,
            tag_input: String::new(),
            focus_tag: false,
            rename: None,
            focus_rename: false,
            scan: None,
            export: None,
            preview: None,
            compare: None,
            dups: dups::DupState::default(),
            watcher: watch::Watcher::new(cc.egui_ctx.clone(), watch_enabled),
            stats_window: None,
            bg_job: None,
            confirm: None,
            place_dialog: None,
            data_win: None,
            raw,
            sync,
            catpick: None,
            update_check,
            update: None,
            update_job: None,
            places: Vec::new(),
            shape_counts: [0; 3],
            toasts: Vec::new(),
            toast_mode,
            status: String::new(),
        };
        app.apply_theme(&cc.egui_ctx);
        app.refresh_all(true);
        app.raw.reindex();
        if app.update_check {
            app.start_update_check(&cc.egui_ctx, false);
        }
        Ok(app)
    }

    // ----------------------------------------------------------- Allgemein

    fn notify(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.status = text.clone();
        if self.toast_mode == 0 {
            self.push_toast(text, false);
        }
    }

    fn notify_err(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.status = format!("⚠ {text}");
        if self.toast_mode <= 1 {
            self.push_toast(text, true);
        }
    }

    /// Hinweis einblenden. Gleiche Texte werden zusammengefasst und es bleiben
    /// höchstens drei gleichzeitig stehen, damit sich nichts auftürmt.
    fn push_toast(&mut self, text: String, error: bool) {
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast {
            text,
            error,
            at: Instant::now(),
        });
        let n = self.toasts.len();
        if n > 3 {
            self.toasts.drain(..n - 3);
        }
    }

    fn report<T>(&mut self, r: Result<T>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.notify_err(format!("{e:#}"));
                None
            }
        }
    }

    fn save_setting(&mut self, key: &str, value: &str) {
        let r = self.db.set_setting(key, value);
        self.report(r);
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_theme(match self.theme {
            ThemeChoice::System => egui::ThemePreference::System,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
            ThemeChoice::Light => egui::ThemePreference::Light,
        });
    }

    /// Neue Akzentfarbe anwenden; save schreibt sie in die Einstellungen.
    fn set_accent(&mut self, ctx: &egui::Context, c: egui::Color32, save: bool) {
        theme::set_accent(c);
        theme::install(ctx);
        if save {
            self.save_setting("accent", &theme::accent_hex(c));
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, t: ThemeChoice) {
        self.theme = t;
        self.apply_theme(ctx);
        let v = match self.theme {
            ThemeChoice::System => "system",
            ThemeChoice::Dark => "dark",
            ThemeChoice::Light => "light",
        };
        self.save_setting("theme", v);
    }

    // ----------------------------------------------------------- Daten

    fn refresh_lists(&mut self) {
        let r = (|| -> Result<_> {
            Ok((
                self.db.roots()?,
                self.db.categories()?,
                self.db.tags()?,
                self.db.years()?,
                self.db.stats()?,
                self.db.facet_values(Facet::Camera)?,
                self.db.facet_values(Facet::Lens)?,
                self.db.day_counts()?,
            ))
        })();
        if let Some((roots, cats, tags, years, stats, cameras, lenses, days)) = self.report(r) {
            self.day_counts = days.into_iter().collect();
            self.roots = roots;
            self.categories = cats;
            self.tags = tags;
            self.years = years;
            self.stats = stats;
            self.cameras = cameras;
            self.lenses = lenses;
        }
        self.refresh_places();
    }

    fn refresh_categories(&mut self) {
        let r = self.db.categories();
        if let Some(c) = self.report(r) {
            self.categories = c;
        }
        let r = self.db.stats();
        if let Some(s) = self.report(r) {
            self.stats = s;
        }
    }

    fn refresh_tags(&mut self) {
        let r = self.db.tags();
        if let Some(t) = self.report(r) {
            self.tags = t;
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
        self.sel_gen += 1;
        self.map_dirty = true;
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
        // Neu angelegte RAW-Dateien neben den Fotos wieder finden
        self.raw.forget();
        self.refresh_ids(reset_scroll);
    }

    fn set_filter(&mut self, f: Filter) {
        if f != self.filter {
            if f.sort != self.filter.sort {
                let v = match f.sort {
                    SortOrder::DateAsc => "asc",
                    SortOrder::DateDesc => "desc",
                    SortOrder::Name => "name",
                    SortOrder::Path => "path",
                };
                self.save_setting("sort", v);
            }
            // Kalender springt zum gesuchten Datum
            let new_range = date_range_of(&f);
            if let Some(r) = new_range.filter(|r| Some(*r) != date_range_of(&self.filter)) {
                let (y, m, _) = r.start;
                self.cal_month = Some((y, m));
            }
            self.search_text = f.query.clone();
            self.search_dirty = None;
            self.filter = f;
            self.selection.clear();
            self.cursor = None;
            self.anchor = None;
            self.refresh_ids(true);
        }
    }

    fn apply_search(&mut self) {
        self.search_dirty = None;
        let f = Filter {
            query: self.search_text.clone(),
            ..self.filter.clone()
        };
        self.set_filter(f);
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

    /// Gewünschte Rasterbilder als (Foto, Stufe); Reihenfolge = Priorität.
    fn update_wanted(&mut self, wanted: Vec<(i64, u32)>) {
        if wanted == self.last_wanted {
            return;
        }
        let jobs = wanted
            .iter()
            .filter_map(|&(id, px)| self.meta.get(&id).map(|m| (m, px)))
            .map(|(m, px)| Job {
                id: m.id,
                path: m.path.clone(),
                size: m.size,
                mtime: m.mtime,
                kind: JobKind::Thumb(px),
            })
            .collect();
        self.loader.set_wanted(jobs);
        self.last_wanted = wanted;
    }

    fn category_name(&self, id: i64) -> String {
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
            .unwrap_or_default()
    }

    fn tag_name(&self, id: i64) -> String {
        self.tags
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.name.clone())
            .unwrap_or_default()
    }

    // ----------------------------------------------------------- Suche

    fn suggestions(&self) -> Vec<Suggestion> {
        let (_, word) = phototool::search::current_word(&self.search_text);
        let word = word.strip_prefix('-').unwrap_or(word);
        let (restrict, partial) = if let Some(rest) = word.strip_prefix('#') {
            (Some(SearchScope::Tag), rest)
        } else if let Some((k, v)) = word.split_once(':') {
            match SearchScope::from_key(k) {
                Some(s) => (Some(s), v),
                None => (None, word),
            }
        } else {
            (None, word)
        };
        let partial = partial.trim_matches('"').to_lowercase();
        if partial.is_empty() && restrict.is_none() {
            return Vec::new();
        }
        let mut out: Vec<Suggestion> = Vec::new();
        let date_word = word.split_once(':').map_or(word, |(_, v)| v);
        if restrict.is_none_or(|r| r == SearchScope::Date) {
            if let Some(r) = phototool::search::parse_date_range(date_word, restrict.is_some()) {
                let count = self.photos_in_range(&r);
                out.push(Suggestion {
                    scope: SearchScope::Date,
                    value: date_word.to_string(),
                    count,
                });
            }
        }
        let dates = out.len();
        let mut push = |scope: SearchScope, value: &str, count: u64| {
            if restrict.is_none_or(|r| r == scope) && value.to_lowercase().contains(&partial) {
                out.push(Suggestion {
                    scope,
                    value: value.to_string(),
                    count,
                });
            }
        };
        for c in &self.categories {
            push(SearchScope::Category, &c.name, c.count);
        }
        for t in &self.tags {
            push(SearchScope::Tag, &t.name, t.count);
        }
        for (c, n) in &self.cameras {
            push(SearchScope::Camera, c, *n);
        }
        for (l, n) in &self.lenses {
            push(SearchScope::Lens, l, *n);
        }
        out[dates..].sort_by(|a, b| {
            let ap = a.value.to_lowercase().starts_with(&partial);
            let bp = b.value.to_lowercase().starts_with(&partial);
            bp.cmp(&ap).then(b.count.cmp(&a.count))
        });
        out.truncate(8);
        out
    }

    /// Ersetzt das gerade getippte Wort durch den Vorschlag.
    fn apply_suggestion(&mut self, ctx: &egui::Context, s: &Suggestion) {
        let (start, word) = phototool::search::current_word(&self.search_text);
        let negate = word.starts_with('-');
        let term = phototool::search::Term {
            scope: s.scope,
            value: s.value.clone(),
            negate,
        };
        self.search_text.truncate(start);
        self.search_text.push_str(&term.to_query());
        self.search_text.push(' ');
        self.search_sel = 0;
        self.search_nav = false;
        self.apply_search();
        // Fokus und Cursor ans Ende, damit direkt weitergetippt werden kann
        let id = egui::Id::new("search");
        ctx.memory_mut(|m| m.request_focus(id));
        if let Some(mut st) = egui::text_edit::TextEditState::load(ctx, id) {
            let n = self.search_text.chars().count();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(n),
            )));
            st.store(ctx, id);
        }
    }

    /// Anzahl Fotos in einem Zeitraum (aus der Tagesstatistik, ohne Datenbankzugriff).
    fn photos_in_range(&self, r: &phototool::search::DateRange) -> u64 {
        use phototool::search::ymd_key;
        self.day_counts
            .range(ymd_key(r.start)..ymd_key(r.end))
            .map(|(_, n)| n)
            .sum()
    }

    /// Ersetzt alle Datumsbegriffe der Suche durch `value` (oder entfernt sie).
    fn set_date_term(&mut self, value: Option<String>) {
        self.set_scope_term(SearchScope::Date, value);
    }

    /// Ersetzt alle Suchbegriffe eines Bereichs durch `value` (oder entfernt sie).
    fn set_scope_term(&mut self, scope: SearchScope, value: Option<String>) {
        let mut terms: Vec<phototool::search::Term> =
            phototool::search::parse(&self.filter.query, self.filter.scope)
                .into_iter()
                .filter(|t| t.scope != scope)
                .collect();
        if let Some(v) = value {
            terms.push(phototool::search::Term {
                scope,
                value: v,
                negate: false,
            });
        }
        self.search_text = self.query_from_terms(&terms);
        self.apply_search();
    }

    /// Entfernt den i-ten Suchbegriff.
    fn remove_search_term(&mut self, index: usize) {
        let terms: Vec<phototool::search::Term> =
            phototool::search::parse(&self.filter.query, self.filter.scope)
                .into_iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(_, t)| t)
                .collect();
        self.search_text = self.query_from_terms(&terms);
        self.apply_search();
    }

    /// Kehrt einen Suchbegriff um: `kategorie:x` ↔ `-kategorie:x`.
    fn invert_search_term(&mut self, index: usize) {
        let mut terms = phototool::search::parse(&self.filter.query, self.filter.scope);
        if let Some(t) = terms.get_mut(index) {
            t.negate = !t.negate;
        }
        self.search_text = self.query_from_terms(&terms);
        self.apply_search();
    }

    fn query_from_terms(&self, terms: &[phototool::search::Term]) -> String {
        let rest: Vec<String> = terms
            .iter()
            .map(|t| {
                if t.scope == self.filter.scope && !t.negate {
                    if t.value.contains(char::is_whitespace) {
                        format!("\"{}\"", t.value)
                    } else {
                        t.value.clone()
                    }
                } else {
                    t.to_query()
                }
            })
            .collect();
        rest.join(" ")
    }

    // ----------------------------------------------------------- Auswahl

    /// Fotos, auf die sich eine Aktion bezieht: Vorschau > Auswahl > Cursor.
    /// Ergebnis wird zwischengespeichert, weil der Info-Bereich es in jedem Frame braucht.
    fn targets(&self) -> Rc<Vec<i64>> {
        let key = (
            self.sel_gen,
            self.preview.as_ref().map(|p| p.index),
            self.cursor,
        );
        if let Some((k, v)) = &*self.targets_cache.borrow() {
            if *k == key {
                return v.clone();
            }
        }
        let v: Vec<i64> = if let Some(c) = &self.compare {
            c.ids.get(c.focus).copied().into_iter().collect()
        } else if let Some(p) = &self.preview {
            self.ids.get(p.index).copied().into_iter().collect()
        } else if self.selection.len() == 1 {
            self.selection.iter().copied().collect()
        } else if !self.selection.is_empty() {
            // Ein Durchlauf über alle IDs – liefert die Anzeigereihenfolge, O(n)
            self.ids
                .iter()
                .copied()
                .filter(|id| self.selection.contains(id))
                .collect()
        } else {
            self.cursor
                .and_then(|c| self.ids.get(c).copied())
                .into_iter()
                .collect()
        };
        let v = Rc::new(v);
        *self.targets_cache.borrow_mut() = Some((key, v.clone()));
        v
    }

    fn clear_selection(&mut self) {
        self.selection.clear();
        self.sel_gen += 1;
    }

    /// Mausklick auf eine Kachel – wie im Windows-Explorer:
    /// Klick = nur dieses Foto, Strg+Klick = hinzufügen/entfernen,
    /// Umschalt+Klick = Bereich vom Ankerfoto bis hier (Strg+Umschalt ergänzt).
    fn click(&mut self, idx: usize, m: Modifiers) {
        let id = self.ids[idx];
        self.sel_gen += 1;
        if m.shift {
            let a = self
                .anchor
                .or(self.cursor)
                .unwrap_or(idx)
                .min(self.ids.len() - 1);
            self.anchor = Some(a);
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
        self.sel_gen += 1;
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
                *p = Preview::new(new);
                self.request_preview();
            }
        }
    }

    fn ensure_visible(&mut self, idx: usize) {
        let row = (idx / self.cols.max(1)) as f32;
        let top = row * (self.cell_px + SPACING);
        let bottom = top + self.cell_px;
        if top < self.scroll_offset {
            self.pending_scroll = Some(top);
        } else if bottom > self.scroll_offset + self.viewport_h {
            self.pending_scroll = Some((bottom - self.viewport_h).max(0.0));
        }
    }

    // ----------------------------------------------------------- Kategorien & Tags

    fn invalidate(&mut self, ids: &[i64]) {
        for id in ids {
            self.meta.remove(id);
        }
    }

    fn toggle_category(&mut self, cat_id: i64) {
        let targets = self.targets();
        if targets.is_empty() {
            self.notify_err("Kein Foto ausgewählt");
            return;
        }
        let r = self.db.toggle_category(&targets, cat_id);
        let Some(added) = self.report(r) else { return };
        self.invalidate(&targets);
        let name = self.category_name(cat_id);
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
            self.invalidate(&targets);
            self.status = format!(
                "Kategorien von {} Foto(s) entfernt",
                fmt_count(targets.len() as u64)
            );
            self.refresh_categories();
            self.after_assign(targets.len());
        }
    }

    fn add_tag(&mut self, name: &str) {
        let name = name.trim().trim_start_matches('#').trim().to_string();
        if name.is_empty() {
            return;
        }
        let targets = self.targets();
        if targets.is_empty() {
            self.notify_err("Kein Foto ausgewählt");
            return;
        }
        // Vorhandener Name gewinnt (auch „Katze/n“), sonst „Tiere/Katze“ aufteilen
        let r = self.db.resolve_subcategory(&name);
        let Some(res) = self.report(r) else { return };
        let tag = res.id;
        if res.created && res.parent.is_none() {
            self.notify(format!(
                "„{name}“ wurde ohne Hauptkategorie angelegt – Rechtsklick in der Seitenleiste → Hauptkategorie"
            ));
        }
        let r = self.db.set_tag(&targets, tag, true);
        if self.report(r).is_some() {
            self.invalidate(&targets);
            self.refresh_categories();
            self.refresh_tags();
            let label = self.sub_label(tag);
            self.notify(format!(
                "{label} → {} Foto(s)",
                fmt_count(targets.len() as u64)
            ));
            self.after_assign(targets.len());
        }
    }

    /// Anzeigename einer Unterkategorie mit Hauptkategorie, z. B. „Tiere › Katze“.
    fn sub_label(&self, id: i64) -> String {
        let Some(t) = self.tags.iter().find(|t| t.id == id) else {
            return String::new();
        };
        match t.parent {
            Some(p) => format!("{} › {}", self.category_name(p), t.name),
            None => t.name.clone(),
        }
    }

    fn remove_tag(&mut self, tag: i64) {
        let targets = self.targets();
        let r = self.db.set_tag(&targets, tag, false);
        if self.report(r).is_some() {
            self.invalidate(&targets);
            self.refresh_tags();
            self.status = format!(
                "{} von {} Foto(s) entfernt",
                self.sub_label(tag),
                fmt_count(targets.len() as u64)
            );
            self.after_assign(targets.len());
        }
    }

    /// Springt nach einer Zuordnung (Kategorie, Unterkategorie, Sterne, Farbe – per
    /// Klick oder Taste) zum nächsten Foto und wählt es aus, falls unter ⚙ eingeschaltet.
    /// Gilt nur, wenn genau ein Foto bearbeitet wurde.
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
        self.sel_gen += 1;
        self.anchor = Some(idx);
        self.preview = Some(Preview::new(idx));
        self.request_preview();
    }

    /// Einzelansicht: Einpassen ↔ 100 % (bei kleinen Bildern 2×), um `anchor` herum.
    fn toggle_zoom(&mut self, anchor: Option<egui::Vec2>) {
        if let Some(p) = &mut self.preview {
            if p.zoom > 1.001 {
                p.reset_zoom();
            } else {
                let target = if p.one_to_one > 1.05 {
                    p.one_to_one
                } else {
                    2.0
                };
                p.zoom_by(target, anchor.unwrap_or_default(), 32.0);
            }
        }
    }

    /// Lädt das aktuelle Foto in voller Auflösung (für starkes Hineinzoomen).
    fn request_hires_preview(&mut self, max_side: u32) {
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        if p.hires_requested {
            return;
        }
        p.hires_requested = true;
        let Some(&id) = self.ids.get(p.index) else {
            return;
        };
        if let Some(m) = self.meta.get(&id) {
            self.loader.request_preview(Job {
                id,
                path: m.path.clone(),
                size: m.size,
                mtime: m.mtime,
                kind: JobKind::Preview(max_side),
            });
        }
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
            self.notify_err("Es läuft bereits ein Scan");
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
                        "{} Fotos, {} neu/geändert, {} entfernt{}",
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

    fn start_export(
        &mut self,
        source: ExportSource,
        dest: PathBuf,
        mode: ExportMode,
        by_year: bool,
    ) {
        if self.export.is_some() {
            self.notify_err("Es läuft bereits ein Export");
            return;
        }
        let name = match &source {
            ExportSource::Category(id) => self.category_name(*id),
            ExportSource::Tag(id) => format!("#{}", self.tag_name(*id)),
            ExportSource::Photos(ids) => format!("{} Fotos", fmt_count(ids.len() as u64)),
        };
        let progress = Arc::new(ExportProgress::default());
        let p = progress.clone();
        let db_path = self.lib.db_path();
        let handle = std::thread::spawn(move || {
            let mut db = Db::open(&db_path).map_err(|e| format!("{e:#}"))?;
            export::export(&mut db, source, &dest, mode, by_year, &p).map_err(|e| format!("{e:#}"))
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
            match res {
                Ok(s) if s.starts_with('⚠') => self.notify_err(s.trim_start_matches('⚠').trim()),
                Ok(s) => self.notify(s),
                Err(_) => self.notify_err("Scan-Thread abgestürzt"),
            }
            self.meta.clear();
            self.textures.clear();
            self.hires.clear();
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
            match res {
                Ok(Ok(s)) => {
                    let mut msg = format!(
                        "Export fertig: {} übertragen, {} übersprungen",
                        fmt_count(s.transferred),
                        fmt_count(s.skipped)
                    );
                    if s.errors.is_empty() {
                        self.notify(msg);
                    } else {
                        msg.push_str(&format!(
                            ", {} Fehler (z. B. {})",
                            s.errors.len(),
                            s.errors[0]
                        ));
                        self.notify_err(msg);
                    }
                }
                Ok(Err(e)) => self.notify_err(format!("Export: {e}")),
                Err(_) => self.notify_err("Export-Thread abgestürzt"),
            }
            self.meta.clear();
            self.refresh_all(false);
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        let done = self.bg_job.as_ref().is_some_and(|(_, h)| h.is_finished());
        if !done {
            if self.bg_job.is_some() {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
            return;
        }
        let (_, h) = self.bg_job.take().expect("vorhanden");
        match h.join() {
            Ok(Ok((msg, removed))) => {
                self.notify(msg);
                let set: HashSet<i64> = removed.into_iter().collect();
                self.dup_forget(&set);
                self.meta.clear();
                self.refresh_all(false);
            }
            Ok(Err(e)) => self.notify_err(e),
            Err(_) => self.notify_err("Hintergrundaufgabe abgestürzt"),
        }
    }

    fn receive_images(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.loader.rx.try_recv() {
            match msg.image {
                Ok(img)
                    if msg.preview
                        && self
                            .compare
                            .as_ref()
                            .is_some_and(|c| c.ids.contains(&msg.id)) =>
                {
                    let tex = ctx.load_texture(
                        format!("cmp-{}", msg.id),
                        img,
                        egui::TextureOptions::LINEAR,
                    );
                    if let Some(c) = &mut self.compare {
                        c.tex.insert(msg.id, tex);
                    }
                }
                Ok(img) if msg.preview => {
                    if let Some(p) = &mut self.preview {
                        // Eine bereits größere Version (volle Auflösung) nicht überschreiben
                        let bigger = p.tex.as_ref().is_some_and(|(tid, t)| {
                            *tid == msg.id && t.size()[0] * t.size()[1] >= img.size[0] * img.size[1]
                        });
                        if self.ids.get(p.index) == Some(&msg.id) && !bigger {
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
                    let large = msg.px > phototool::thumbs::THUMB_SIZE;
                    // Kleine Stufe nicht über eine schon geladene große legen
                    if !large && self.hires.contains(&msg.id) && self.textures.contains_key(&msg.id)
                    {
                        continue;
                    }
                    if large {
                        self.hires.insert(msg.id);
                    }
                    // Mipmaps: auch verkleinert dargestellt scharf statt flimmernd
                    let opts = egui::TextureOptions::LINEAR
                        .with_mipmap_mode(Some(egui::TextureFilter::Linear));
                    let tex = ctx.load_texture(format!("t{}", msg.id), img, opts);
                    self.textures.insert(msg.id, (tex, self.frame_no));
                }
                Err(_) if msg.px > phototool::thumbs::THUMB_SIZE => {
                    // Große Stufe fehlgeschlagen: kleine behalten, nicht erneut versuchen
                    self.hires.insert(msg.id);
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
                self.hires.remove(&k);
            }
        }
        // Große Bilder zusätzlich begrenzen (Grafikspeicher)
        let big: Vec<(i64, u64)> = self
            .hires
            .iter()
            .filter_map(|id| self.textures.get(id).map(|(t, u)| (*id, *u, t.size())))
            .filter(|(_, _, s)| s[0].max(s[1]) > phototool::thumbs::THUMB_SIZE as usize)
            .map(|(id, u, _)| (id, u))
            .collect();
        if big.len() > MAX_HIRES {
            let mut big = big;
            big.sort_by_key(|x| x.1);
            let remove = big.len() - MAX_HIRES * 3 / 4;
            for (k, used) in big.into_iter().take(remove) {
                if used + 1 >= self.frame_no {
                    break;
                }
                self.textures.remove(&k);
                self.hires.remove(&k);
            }
        }
        if self.meta.len() > MAX_META {
            self.meta.clear();
        }
    }

    // ----------------------------------------------------------- Tastatur

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() {
            return;
        }
        // Beides funktioniert auch aus Textfeldern heraus
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.catpick = None;
            self.focus_search = true;
            return;
        }
        // Strg+K: Kategorie-Schnellsuche für die gewählten Fotos
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            self.toggle_cat_picker();
            return;
        }
        if ctx.wants_keyboard_input() {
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
                self.on_key(ctx, key, modifiers);
            }
        }
    }

    fn on_key(&mut self, ctx: &egui::Context, key: Key, m: Modifiers) {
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
        if let (Some(d), true) = (digit, m.command && !m.shift) {
            if d <= 5 {
                self.deferred.push(Action::SetRating(d));
            }
            return;
        }
        if let (Some(d), true) = (digit, m.alt) {
            if d <= 5 {
                self.deferred.push(Action::SetLabel(d));
            }
            return;
        }
        if self.compare.is_some() && matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::Escape) {
            if let Some(c) = &mut self.compare {
                match key {
                    Key::ArrowLeft => c.focus = c.focus.saturating_sub(1),
                    Key::ArrowRight => c.focus = (c.focus + 1).min(c.ids.len().saturating_sub(1)),
                    _ => self.compare = None,
                }
            }
            self.sel_gen += 1;
            return;
        }
        if let Some(d) = digit {
            if d == 0 {
                self.clear_categories();
            } else if let Some(c) = self.categories.iter().find(|c| c.hotkey == Some(d)) {
                let id = c.id;
                self.toggle_category(id);
            } else {
                self.notify_err(format!("Taste {d} ist keiner Kategorie zugewiesen"));
            }
            return;
        }
        let cols = self.cols.max(1) as isize;
        let page = ((self.viewport_h / (self.cell_px + SPACING))
            .floor()
            .max(1.0) as isize)
            * cols;
        let pv = self.preview.is_some();
        let ext = m.shift && !pv;
        match key {
            Key::F5 => self.refresh_all(false),
            Key::Enter if m.alt => {
                if let Some(&id) = self.targets().first() {
                    self.deferred.push(Action::OpenProps(id));
                }
            }
            Key::Slash => self.focus_search = true,
            Key::T => {
                self.show_inspector = true;
                self.focus_tag = true;
            }
            Key::I => {
                self.show_inspector = !self.show_inspector;
                let v = if self.show_inspector { "1" } else { "0" };
                self.save_setting("inspector", v);
            }
            Key::F1 => self.show_help = !self.show_help,
            Key::Escape if pv => {
                // Erst Zoom zurücksetzen, dann schließen
                match &mut self.preview {
                    Some(p) if p.zoom > 1.001 => p.reset_zoom(),
                    _ => self.preview = None,
                }
            }
            Key::Plus | Key::Equals if pv => {
                if let Some(p) = &mut self.preview {
                    p.zoom_by(1.25, egui::Vec2::ZERO, 32.0);
                }
            }
            Key::Minus if pv => {
                if let Some(p) = &mut self.preview {
                    p.zoom_by(0.8, egui::Vec2::ZERO, 32.0);
                }
            }
            Key::Z if pv => self.deferred.push(Action::ToggleZoom),
            Key::E if !m.command => self.deferred.push(Action::OpenRaw),
            Key::Escape if self.view != ViewMode::Grid => self.view = ViewMode::Grid,
            Key::C if !m.command && !pv => self.deferred.push(Action::OpenCompare),
            Key::Escape => self.clear_selection(),
            Key::Enter | Key::Space if pv => self.preview = None,
            Key::Enter | Key::Space => {
                if let Some(c) = self.cursor.or((!self.ids.is_empty()).then_some(0)) {
                    self.open_preview(c);
                }
            }
            Key::ArrowLeft => self.move_cursor(-1, ext),
            Key::ArrowRight => self.move_cursor(1, ext),
            Key::ArrowUp if !pv => self.move_cursor(-cols, m.shift),
            Key::ArrowDown if !pv => self.move_cursor(cols, m.shift),
            Key::PageUp => self.move_cursor(if pv { -1 } else { -page }, ext),
            Key::PageDown => self.move_cursor(if pv { 1 } else { page }, ext),
            Key::Home if !self.ids.is_empty() => self.set_cursor(0, ext),
            Key::End if !self.ids.is_empty() => self.set_cursor(self.ids.len() - 1, ext),
            Key::A if m.command && !pv => {
                self.selection = self.ids.iter().copied().collect();
                self.sel_gen += 1;
            }
            Key::B if m.command => self.deferred.push(Action::ToggleSidebar),
            Key::C if m.command && m.shift => self
                .deferred
                .push(Action::AskCopySelection(ExportMode::Copy)),
            Key::M if !pv => {
                let v = if self.view == ViewMode::Map {
                    ViewMode::Grid
                } else {
                    ViewMode::Map
                };
                self.deferred.push(Action::SetView(v));
            }
            _ => {}
        }
        let _ = ctx;
    }

    // ----------------------------------------------------------- Aktionen

    fn run_action(&mut self, a: Action) {
        match a {
            Action::CategoryFilter(c) => {
                let mut f = Filter {
                    category: c,
                    ..self.filter.clone()
                };
                if let CategoryFilter::Category(id) = c {
                    f.exclude_categories.retain(|x| *x != id);
                }
                self.set_filter(f);
            }
            Action::ToggleNoLocation => {
                let f = Filter {
                    no_location: !self.filter.no_location,
                    ..self.filter.clone()
                };
                self.set_filter(f);
            }
            Action::ToggleTagFilter(t) => {
                let tag = if self.filter.tag == Some(t) {
                    None
                } else {
                    Some(t)
                };
                let mut f = Filter {
                    tag,
                    ..self.filter.clone()
                };
                f.exclude_tags.retain(|x| Some(*x) != tag);
                self.set_filter(f);
            }
            Action::ToggleExcludeCategory(c) => {
                let mut f = self.filter.clone();
                if let Some(i) = f.exclude_categories.iter().position(|x| *x == c) {
                    f.exclude_categories.remove(i);
                } else {
                    f.exclude_categories.push(c);
                    // Gleichzeitig filtern und ausschließen ergibt nichts
                    if f.category == CategoryFilter::Category(c) {
                        f.category = CategoryFilter::All;
                    }
                }
                self.set_filter(f);
            }
            Action::ToggleExcludeTag(t) => {
                let mut f = self.filter.clone();
                if let Some(i) = f.exclude_tags.iter().position(|x| *x == t) {
                    f.exclude_tags.remove(i);
                } else {
                    f.exclude_tags.push(t);
                    if f.tag == Some(t) {
                        f.tag = None;
                    }
                }
                self.set_filter(f);
            }
            Action::ToggleYear(y) => {
                let year = if self.filter.year == Some(y) {
                    None
                } else {
                    Some(y)
                };
                self.set_filter(Filter {
                    year,
                    ..self.filter.clone()
                });
            }
            Action::ToggleRoot(r) => {
                let root = if self.filter.root == Some(r) {
                    None
                } else {
                    Some(r)
                };
                self.set_filter(Filter {
                    root,
                    ..self.filter.clone()
                });
            }
            Action::ResetFilters => {
                let f = Filter {
                    sort: self.filter.sort,
                    scope: self.filter.scope,
                    ..Default::default()
                };
                self.set_filter(f);
            }
            Action::SetFilter(f) => self.set_filter(f),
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
            Action::Reveal(path) => self.reveal(&path),
            Action::CreateCategory => {
                let name = self.new_category.trim().to_string();
                if name.is_empty() {
                    return;
                }
                // „Tiere/Katze“ legt eine Unterkategorie an (Hauptkategorie bei Bedarf mit)
                if name.contains(['/', '›']) {
                    if let Ok(Some(t)) = self.db.tag_by_name(&name) {
                        self.notify_err(format!("Unterkategorie „{}“ gibt es bereits", t.name));
                        return;
                    }
                    let r = self.db.resolve_subcategory(&name);
                    if let Some(res) = self.report(r) {
                        self.new_category.clear();
                        if let Some(pid) = res.parent {
                            self.expanded.insert(pid);
                        }
                        self.refresh_categories();
                        self.refresh_tags();
                        let label = self.sub_label(res.id);
                        self.notify(format!("Unterkategorie „{label}“ angelegt"));
                    }
                    return;
                }
                let r = self.db.create_category(&name);
                if self.report(r).is_some() {
                    self.new_category.clear();
                    self.refresh_categories();
                    self.notify(format!("Kategorie „{name}“ angelegt"));
                }
            }
            Action::StartNewSub(pid) => {
                self.expanded.insert(pid);
                self.new_sub = Some((pid, String::new()));
                self.focus_new_sub = true;
            }
            Action::CreateSub => {
                let Some((pid, name)) = self.new_sub.take() else {
                    return;
                };
                let name = name.trim().to_string();
                if name.is_empty() {
                    return;
                }
                let r = self.db.create_subcategory(pid, &name);
                if self.report(r).is_some() {
                    self.refresh_categories();
                    self.refresh_tags();
                    let parent = self.category_name(pid);
                    self.notify(format!("Unterkategorie „{parent} › {name}“ angelegt"));
                    // Direkt die nächste eingeben können
                    self.new_sub = Some((pid, String::new()));
                    self.focus_new_sub = true;
                }
            }
            Action::SetSubParent(tag, parent) => {
                let r = self.db.set_tag_parent(tag, parent);
                if self.report(r).is_some() {
                    self.meta.clear();
                    self.refresh_categories();
                    self.refresh_tags();
                }
            }
            Action::SetHotkey(id, k) => {
                let r = self.db.set_hotkey(id, k);
                self.report(r);
                self.refresh_categories();
            }
            Action::AskExport(source, mode) => {
                let (name, count) = match &source {
                    ExportSource::Category(id) => self
                        .categories
                        .iter()
                        .find(|c| c.id == *id)
                        .map(|c| (c.name.clone(), c.count))
                        .unwrap_or_default(),
                    ExportSource::Tag(id) => self
                        .tags
                        .iter()
                        .find(|t| t.id == *id)
                        .map(|t| (t.name.clone(), t.count))
                        .unwrap_or_default(),
                    ExportSource::Photos(ids) => ("Auswahl".to_string(), ids.len() as u64),
                };
                let by_year = source.uses_subfolder();
                if count == 0 {
                    self.notify_err(format!("„{name}“ enthält keine Fotos"));
                    return;
                }
                if let Some(dest) = rfd::FileDialog::new()
                    .set_title("Zielordner wählen")
                    .pick_folder()
                {
                    self.confirm = Some(Confirm::Export {
                        source,
                        name,
                        count,
                        dest,
                        mode,
                        by_year,
                    });
                }
            }
            Action::AskCopySelection(mode) => {
                let targets = self.targets();
                if targets.is_empty() {
                    self.notify_err("Kein Foto ausgewählt");
                } else {
                    self.run_action(Action::AskExport(
                        ExportSource::Photos(targets.to_vec()),
                        mode,
                    ));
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
            Action::AskDeleteTag(id) => {
                if let Some(t) = self.tags.iter().find(|t| t.id == id) {
                    let count = t.count;
                    self.confirm = Some(Confirm::DeleteTag {
                        id,
                        name: self.sub_label(id),
                        count,
                    });
                }
            }
            Action::StartRename(r) => {
                self.rename = Some(r);
                self.focus_rename = true;
            }
            Action::CancelRename => self.rename = None,
            Action::FinishRename => {
                let r = match self.rename.take() {
                    Some(Rename::Category(id, name)) => self.db.rename_category(id, &name),
                    Some(Rename::Tag(id, name)) => self.db.rename_tag(id, &name),
                    None => Ok(()),
                };
                if self.report(r).is_some() {
                    self.meta.clear();
                }
                self.refresh_categories();
                self.refresh_tags();
            }
            Action::ToggleCategory(id) => self.toggle_category(id),
            Action::ClearCategories => self.clear_categories(),
            Action::AddTag(name) => self.add_tag(&name),
            Action::ToggleTag(id) => {
                let targets = self.targets();
                self.ensure_meta(&targets);
                let all = targets
                    .iter()
                    .all(|t| self.meta.get(t).is_some_and(|m| m.tags.contains(&id)));
                if all {
                    self.remove_tag(id);
                } else {
                    let name = self.tag_name(id);
                    self.add_tag(&name);
                }
            }
            Action::FocusTagInput => {
                self.show_inspector = true;
                self.focus_tag = true;
            }
            Action::OpenPreview(idx) => {
                if idx < self.ids.len() {
                    self.open_preview(idx);
                }
            }
            Action::OpenExternal(path) => self.open_external(&path),
            Action::OpenProps(id) => {
                self.ensure_meta(&[id]);
                if let Some(m) = self.meta.get(&id) {
                    self.props = Some(props::PropsWindow::load(m));
                }
            }
            Action::ShowOnMap(id) => {
                self.ensure_meta(&[id]);
                if let Some((lat, lon)) = self.meta.get(&id).and_then(|m| m.gps) {
                    self.preview = None;
                    self.view = ViewMode::Map;
                    self.map.focus(lat, lon);
                } else {
                    self.notify_err("Dieses Foto hat keine GPS-Daten");
                }
            }
            Action::SetView(v) => {
                self.view = v;
                if v == ViewMode::Map {
                    self.preview = None;
                }
            }
            Action::ShowArea(b) => {
                self.view = ViewMode::Grid;
                let f = Filter {
                    geo: Some(b),
                    ..self.filter.clone()
                };
                self.set_filter(f);
            }
            Action::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
                let v = if self.sidebar_collapsed { "1" } else { "0" };
                self.save_setting("sidebar_collapsed", v);
            }
            Action::ClearSelection => self.clear_selection(),
            Action::OpenPlaceDialog(edit, pos, assign) => {
                let assign = assign && !self.targets().is_empty();
                self.place_dialog = Some(places::PlaceDialog::new(edit, pos, assign));
            }
            Action::AssignPlace(id) => self.assign_place(id),
            Action::SetLocation(lat, lon) => self.set_location(lat, lon),
            Action::ClearLocation => self.clear_location(),
            Action::DeletePlace(id) => {
                let name = self
                    .places
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                let r = self.db.delete_place(id);
                if self.report(r).is_some() {
                    self.meta.clear();
                    self.refresh_places();
                    self.notify(format!(
                        "Ort „{name}“ gelöscht – die Fotos behalten ihre Position"
                    ));
                }
            }
            Action::ShowPlace(id) => {
                if let Some(p) = self.places.iter().find(|p| p.id == id) {
                    let (lat, lon) = (p.lat, p.lon);
                    self.preview = None;
                    self.view = ViewMode::Map;
                    self.map.focus(lat, lon);
                }
            }
            Action::Hint(text) => self.notify(text),
            Action::OpenRaw => self.open_raw_targets(),
            Action::OpenRawWindow => self.raw.window = true,
            Action::OpenSyncWindow => self.sync.window = true,
            Action::LinkRaw(root) => self.link_raw_dir(root),
            Action::UnlinkRaw(i) => self.unlink_raw_dir(i),
            Action::OpenDataWindow => {
                if self.data_win.is_none() {
                    self.data_win = Some(data::DataWindow::new(&self.lib));
                }
            }
            Action::SetScopeTerm(s, v) => self.set_scope_term(s, v),
            Action::SetRating(r) => {
                let targets = self.targets();
                if targets.is_empty() {
                    return;
                }
                let res = self.db.set_rating(&targets, r);
                if self.report(res).is_some() {
                    self.invalidate(&targets);
                    self.status =
                        format!("{} Foto(s): {} Sterne", fmt_count(targets.len() as u64), r);
                    if self.compare.is_none() {
                        self.after_assign(targets.len());
                    }
                }
            }
            Action::SetLabel(l) => {
                let targets = self.targets();
                if targets.is_empty() {
                    return;
                }
                let res = self.db.set_label(&targets, l);
                if self.report(res).is_some() {
                    self.invalidate(&targets);
                    let name = phototool::db::LABELS
                        .iter()
                        .find(|x| x.0 == l)
                        .map(|x| x.1)
                        .unwrap_or("keine");
                    self.status =
                        format!("{} Foto(s): Farbe {name}", fmt_count(targets.len() as u64));
                    if self.compare.is_none() {
                        self.after_assign(targets.len());
                    }
                }
            }
            Action::OpenCompare => self.open_compare(),
            Action::StartDuplicateSearch => self.start_duplicate_search(),
            Action::AskTrash(ids) => {
                self.ensure_meta(&ids);
                let bytes = ids
                    .iter()
                    .filter_map(|i| self.meta.get(i))
                    .map(|m| m.size)
                    .sum();
                self.confirm = Some(Confirm::Trash { ids, bytes });
            }
            Action::TagPhotos(ids, name) => {
                let r = self
                    .db
                    .get_or_create_tag(&name)
                    .and_then(|t| self.db.set_tag(&ids, t, true));
                if self.report(r).is_some() {
                    self.invalidate(&ids);
                    self.refresh_tags();
                    self.notify(format!("#{name} → {} Foto(s)", fmt_count(ids.len() as u64)));
                }
            }
            Action::OpenStats => {
                let r = self.db.detailed_stats();
                if let Some(s) = self.report(r) {
                    self.stats_window = Some(stats::StatsWindow::new(s));
                }
            }
            Action::SetDate(v) => self.set_date_term(v),
            Action::ToggleZoom => self.toggle_zoom(None),
        }
    }

    fn confirm_yes(&mut self, c: Confirm) {
        match c {
            Confirm::Trash { ids, .. } => {
                self.ensure_meta(&ids);
                let files: Vec<(i64, String)> = ids
                    .iter()
                    .filter_map(|i| self.meta.get(i))
                    .map(|m| (m.id, m.path.clone()))
                    .collect();
                let db_path = self.lib.db_path();
                let n = files.len();
                let handle = std::thread::spawn(move || {
                    // In Blöcken in den Papierkorb; schlägt ein Block fehl, einzeln versuchen
                    let mut done: Vec<i64> = Vec::new();
                    let mut failed = 0usize;
                    // Nur Dateien auf Laufwerken mit Papierkorb – sonst würde endgültig gelöscht
                    let (files, skipped): (Vec<_>, Vec<_>) =
                        files.into_iter().partition(|f| has_recycle_bin(&f.1));
                    failed += skipped.len();
                    for chunk in files.chunks(100) {
                        let paths: Vec<&str> = chunk.iter().map(|f| f.1.as_str()).collect();
                        if trash::delete_all(&paths).is_ok() {
                            done.extend(chunk.iter().map(|f| f.0));
                        } else {
                            for (id, p) in chunk {
                                if trash::delete(p).is_ok() || !std::path::Path::new(p).exists() {
                                    done.push(*id);
                                } else {
                                    failed += 1;
                                }
                            }
                        }
                    }
                    let mut db = Db::open(&db_path).map_err(|e| format!("{e:#}"))?;
                    db.delete_photos(&done).map_err(|e| format!("{e:#}"))?;
                    let mut msg = format!(
                        "{} Fotos in den Papierkorb verschoben",
                        fmt_count(done.len() as u64)
                    );
                    if failed > 0 {
                        msg.push_str(&format!(" · {failed} nicht möglich (Netz- oder Wechsellaufwerk ohne Papierkorb)"));
                    }
                    Ok((msg, done))
                });
                self.bg_job = Some((format!("Papierkorb: {} Fotos", fmt_count(n as u64)), handle));
            }
            Confirm::RemoveRoot { id, .. } => {
                let r = self.db.remove_root(id);
                if self.report(r).is_some() {
                    if self.filter.root == Some(id) {
                        self.filter.root = None;
                    }
                    self.drop_raw_links_of(id);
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
            Confirm::DeleteTag { id, .. } => {
                let r = self.db.delete_tag(id);
                if self.report(r).is_some() {
                    if self.filter.tag == Some(id) {
                        self.filter.tag = None;
                    }
                    self.meta.clear();
                    self.refresh_all(false);
                }
            }
            Confirm::Export {
                source,
                dest,
                mode,
                by_year,
                ..
            } => self.start_export(source, dest, mode, by_year),
        }
    }
}

/// Aktiver (nicht ausgeschlossener) Datumsbereich der Suche.
fn date_range_of(f: &Filter) -> Option<phototool::search::DateRange> {
    phototool::search::parse(&f.query, f.scope)
        .into_iter()
        .filter(|t| t.scope == SearchScope::Date && !t.negate)
        .find_map(|t| phototool::search::parse_date_range(&t.value, true))
}

/// Hat das Laufwerk einer Datei einen Papierkorb? Unter Windows nur lokale
/// Festplatten – Netzlaufwerke und USB-Sticks würden endgültig löschen.
fn has_recycle_bin(path: &str) -> bool {
    #[cfg(windows)]
    {
        if path.starts_with(r"\\") {
            return false;
        }
        let root: Vec<u16> = match path.get(..3) {
            Some(r) if r.ends_with(":\\") => r.encode_utf16().chain(std::iter::once(0)).collect(),
            _ => return false,
        };
        // 3 = DRIVE_FIXED
        unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) == 3 }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        true
    }
}

impl App {
    /// Öffnet eine Datei mit dem Standardprogramm (Fehler als Meldung).
    fn open_external(&mut self, path: &str) {
        if let Err(e) = phototool::shell::open(std::path::Path::new(path)) {
            self.notify_err(format!("Öffnen fehlgeschlagen: {e:#}"));
        }
    }

    /// Zeigt eine Datei markiert im Explorer bzw. öffnet einen Ordner.
    fn reveal(&mut self, path: &str) {
        use phototool::shell::{reveal, Revealed};
        match reveal(std::path::Path::new(path)) {
            Ok(Revealed::Exact) => {}
            Ok(Revealed::Parent(dir)) => self.notify_err(format!(
                "Datei nicht mehr vorhanden – Ordner geöffnet: {}",
                dir.display()
            )),
            Err(e) => self.notify_err(format!("Explorer: {e:#}")),
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame_no += 1;
        self.receive_images(ctx);
        self.poll_jobs(ctx);
        self.poll_dups(ctx);
        self.poll_background(ctx);
        let roots = self.roots.clone();
        self.watcher.sync(&roots);
        let busy = self.scan.is_some() || self.export.is_some();
        if let Some(res) = self.watcher.poll(&self.lib.db_path(), &self.lib.dir, busy) {
            match res {
                Ok(s) if s.added + s.updated + s.removed > 0 => {
                    let mut parts = Vec::new();
                    if s.added > 0 {
                        parts.push(format!("{} neu", fmt_count(s.added)));
                    }
                    if s.updated > 0 {
                        parts.push(format!("{} geändert", fmt_count(s.updated)));
                    }
                    if s.removed > 0 {
                        parts.push(format!("{} entfernt", fmt_count(s.removed)));
                    }
                    self.notify(format!("Ordner-Beobachtung: {}", parts.join(", ")));
                    self.meta.clear();
                    self.refresh_all(false);
                }
                Ok(_) => {}
                Err(e) => self.notify_err(format!("Ordner-Beobachtung: {e}")),
            }
        }
        if let Some(t) = self.search_dirty {
            if t.elapsed() >= SEARCH_DEBOUNCE {
                self.apply_search();
            } else {
                ctx.request_repaint_after(SEARCH_DEBOUNCE);
            }
        }
        self.handle_keys(ctx);
        self.poll_update_check();
        self.poll_raw_index();
        self.poll_sync(ctx);
        if self.accent_unsaved && !ctx.input(|i| i.pointer.any_down()) {
            self.accent_unsaved = false;
            self.save_setting("accent", &theme::accent_hex(theme::accent()));
        }

        let mut actions = Vec::new();
        self.toolbar(ctx, &mut actions);
        self.status_bar(ctx, &mut actions);
        if self.sidebar_collapsed {
            self.sidebar_mini(ctx, &mut actions);
        } else {
            self.sidebar(ctx, &mut actions);
        }
        if self.show_inspector {
            self.inspector(ctx, &mut actions);
        }
        let canvas = theme::canvas(&ctx.style().visuals);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(canvas)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                if self.compare.is_some() {
                    self.compare_view(ui, &mut actions);
                } else if self.preview.is_some() {
                    self.preview_view(ui, &mut actions);
                } else if self.view == ViewMode::Duplicates {
                    self.dup_view(ui, &mut actions);
                } else if self.view == ViewMode::Map {
                    if self.map_dirty {
                        self.map_dirty = false;
                        let f = Filter {
                            geo: None,
                            ..self.filter.clone()
                        };
                        let r = self.db.geo_points(&f);
                        if let Some(points) = self.report(r) {
                            self.map.set_points(points);
                        }
                    }
                    let pins: Vec<map::PlacePin> = self
                        .places
                        .iter()
                        .map(|p| (p.id, p.name.clone(), p.lat, p.lon))
                        .collect();
                    let selected = self.targets().len();
                    match self.map.show(ui, &pins, selected) {
                        Some(map::MapEvent::ShowArea(b)) => actions.push(Action::ShowArea(b)),
                        Some(map::MapEvent::LocateHere(lat, lon)) => {
                            actions.push(Action::SetLocation(lat, lon))
                        }
                        Some(map::MapEvent::NewPlaceHere(lat, lon)) => actions.push(
                            Action::OpenPlaceDialog(None, Some((lat, lon)), selected > 0),
                        ),
                        Some(map::MapEvent::AssignPlace(id)) => {
                            actions.push(Action::AssignPlace(id))
                        }
                        None => {}
                    }
                } else if self.ids.is_empty() {
                    self.empty_state(ui, &mut actions);
                } else {
                    self.selection_bar(ui, &mut actions);
                    self.grid(ui);
                }
            });
        self.cat_picker(ctx, &mut actions);
        actions.append(&mut self.deferred);
        for a in actions {
            self.run_action(a);
        }
        self.dialogs(ctx);
        self.place_dialog(ctx);
        self.data_window(ctx);
        self.raw_window(ctx);
        self.sync_window(ctx);
        self.props_window(ctx);
        self.stats_window(ctx);
        self.help_window(ctx);
        theme::show_toasts(ctx, &mut self.toasts);
        self.evict();
    }
}
