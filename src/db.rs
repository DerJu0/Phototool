//! SQLite-Index aller Fotos, Ordner, Kategorien und Tags.
//!
//! * WAL-Modus: GUI liest, während Scanner/Export im Hintergrund schreiben.
//! * Alle Massenoperationen laufen in Transaktionen und in Blöcken,
//!   damit auch Millionen von Einträgen zügig verarbeitet werden.
//!
//! **Kategorien** sind die festen „Ablagefächer“ mit Tastenkürzel 1–9 und
//! können als Ordnerstruktur exportiert werden. **Tags** sind freie
//! Schlagwörter (z. B. „Natur“, „Oma“, „Sonnenuntergang“) in beliebiger Zahl.

use crate::search::{self, SearchScope, Term};
use anyhow::{bail, Context, Result};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

/// Version der Metadaten-Auswertung. Fotos mit kleinerer Version werden beim
/// nächsten Scan neu ausgewertet (z. B. um das Objektiv nachzutragen).
pub const META_VERSION: i64 = 3;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS roots (
    id        INTEGER PRIMARY KEY,
    path      TEXT NOT NULL UNIQUE,
    last_scan TEXT
);
CREATE TABLE IF NOT EXISTS photos (
    id           INTEGER PRIMARY KEY,
    root_id      INTEGER NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
    path         TEXT NOT NULL UNIQUE,
    dir          TEXT NOT NULL,
    name         TEXT NOT NULL,
    size         INTEGER NOT NULL,
    mtime        INTEGER NOT NULL,
    date         TEXT NOT NULL,
    date_exif    INTEGER NOT NULL DEFAULT 0,
    camera       TEXT,
    width        INTEGER,
    height       INTEGER,
    orientation  INTEGER NOT NULL DEFAULT 1,
    lens         TEXT,
    meta_version INTEGER NOT NULL DEFAULT 0,
    gps_lat      REAL,
    gps_lon      REAL,
    rating       INTEGER NOT NULL DEFAULT 0,
    label        INTEGER NOT NULL DEFAULT 0,
    phash        INTEGER,
    fhash        INTEGER,
    -- Manuell gesetzter Ort (gespeicherter Ort, optional) und ob die GPS-Position
    -- von Hand stammt – dann überschreibt ein neuer Scan sie nicht.
    place_id     INTEGER REFERENCES places(id) ON DELETE SET NULL,
    gps_manual   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_photos_size ON photos(size);
CREATE INDEX IF NOT EXISTS idx_photos_date ON photos(date);
CREATE INDEX IF NOT EXISTS idx_photos_root ON photos(root_id);
CREATE TABLE IF NOT EXISTS categories (
    id     INTEGER PRIMARY KEY,
    name   TEXT NOT NULL UNIQUE COLLATE NOCASE,
    hotkey INTEGER
);
CREATE TABLE IF NOT EXISTS photo_categories (
    photo_id    INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    PRIMARY KEY (photo_id, category_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_pc_category ON photo_categories(category_id, photo_id);
CREATE TABLE IF NOT EXISTS tags (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL UNIQUE COLLATE NOCASE,
    -- Hauptkategorie (Tags sind Unterkategorien); NULL = ohne Hauptkategorie
    parent_id INTEGER REFERENCES categories(id) ON DELETE SET NULL
);
CREATE TABLE IF NOT EXISTS photo_tags (
    photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
    tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (photo_id, tag_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_pt_tag ON photo_tags(tag_id, photo_id);
CREATE TABLE IF NOT EXISTS places (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    lat  REAL NOT NULL,
    lon  REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
-- Synchronisierung: Stand (Hash) jedes Eintrags beim letzten Abgleich
CREATE TABLE IF NOT EXISTS sync_state (
    id   TEXT PRIMARY KEY,
    hash INTEGER NOT NULL
) WITHOUT ROWID;
"#;

/// (id, Pfad, Größe, Inhalts-Hash)
pub type SizeRow = (i64, String, u64, Option<i64>);
/// (id, Pfad, Größe, mtime, Bild-Hash)
pub type HashRow = (i64, String, u64, i64, Option<i64>);

/// Maximale Anzahl SQL-Parameter pro Anweisung.
const CHUNK: usize = 900;

#[derive(Debug, Clone)]
pub struct Root {
    pub id: i64,
    pub path: String,
    pub last_scan: Option<String>,
    pub count: u64,
}

#[derive(Debug, Clone)]
pub struct NewPhoto {
    pub path: String,
    pub dir: String,
    pub name: String,
    pub size: u64,
    pub mtime: i64,
    /// Aufnahmedatum (EXIF) oder ersatzweise Änderungsdatum, `YYYY-MM-DD HH:MM:SS`.
    pub date: String,
    pub date_exif: bool,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u8,
    /// GPS-Position (Breite, Länge)
    pub gps: Option<(f64, f64)>,
}

#[derive(Debug, Clone)]
pub struct Photo {
    pub id: i64,
    pub root_id: i64,
    pub path: String,
    pub dir: String,
    pub name: String,
    pub size: u64,
    pub mtime: i64,
    pub date: String,
    pub date_exif: bool,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u8,
    pub gps: Option<(f64, f64)>,
    /// Sterne 0–5
    pub rating: u8,
    /// Farbmarke 0 = keine, 1–5 siehe [LABELS]
    pub label: u8,
    /// Gespeicherter Ort (manuell zugewiesen)
    pub place: Option<i64>,
    /// GPS-Position wurde von Hand gesetzt (nicht aus EXIF)
    pub gps_manual: bool,
    pub categories: Vec<i64>,
    pub tags: Vec<i64>,
}

/// Bildformat nach Drehung laut EXIF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    Landscape,
    Portrait,
    Square,
}

impl Shape {
    pub const ALL: [Shape; 3] = [Shape::Landscape, Shape::Portrait, Shape::Square];

    pub fn label(self) -> &'static str {
        match self {
            Shape::Landscape => "Querformat",
            Shape::Portrait => "Hochformat",
            Shape::Square => "Quadratisch",
        }
    }

    /// Wert für die Suche (`format:quer`).
    pub fn key(self) -> &'static str {
        match self {
            Shape::Landscape => "quer",
            Shape::Portrait => "hoch",
            Shape::Square => "quadrat",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_lowercase();
        if s.is_empty() {
            return None;
        }
        [
            (Shape::Landscape, ["quer", "querformat", "landscape", "q"]),
            (
                Shape::Portrait,
                ["hoch", "hochformat", "hochkant", "portrait"],
            ),
            (Shape::Square, ["quadrat", "quadratisch", "square", "1:1"]),
        ]
        .into_iter()
        .find(|(_, names)| {
            names
                .iter()
                .any(|n| *n == s || (s.len() >= 3 && n.starts_with(&s)))
        })
        .map(|(sh, _)| sh)
    }

    /// Format aus Pixelmaßen und EXIF-Ausrichtung (5–8 = um 90° gedreht).
    /// Bis 3 % Unterschied gilt als quadratisch.
    pub fn of(width: Option<u32>, height: Option<u32>, orientation: u8) -> Option<Self> {
        let (w, h) = (width? as u64, height? as u64);
        if w == 0 || h == 0 {
            return None;
        }
        let (w, h) = if (5..=8).contains(&orientation) {
            (h, w)
        } else {
            (w, h)
        };
        Some(if w * 100 > h * 103 {
            Shape::Landscape
        } else if h * 100 > w * 103 {
            Shape::Portrait
        } else {
            Shape::Square
        })
    }
}

/// SQL-Ausdrücke für Breite/Höhe nach EXIF-Drehung.
const EFF_W: &str = "(CASE WHEN p.orientation BETWEEN 5 AND 8 THEN p.height ELSE p.width END)";
const EFF_H: &str = "(CASE WHEN p.orientation BETWEEN 5 AND 8 THEN p.width ELSE p.height END)";

fn shape_sql(s: Shape) -> String {
    match s {
        Shape::Landscape => format!("({EFF_W} * 100 > {EFF_H} * 103)"),
        Shape::Portrait => format!("({EFF_H} * 100 > {EFF_W} * 103)"),
        Shape::Square => format!(
            "(p.width > 0 AND p.height > 0 AND NOT ({EFF_W} * 100 > {EFF_H} * 103) \
             AND NOT ({EFF_H} * 100 > {EFF_W} * 103))"
        ),
    }
}

/// Inhalt einer Datenbank-Datei (vor dem Import angezeigt).
#[derive(Debug, Clone, Copy, Default)]
pub struct ImportInfo {
    pub photos: u64,
    pub categories: u64,
    pub subcategories: u64,
    pub places: u64,
    pub roots: u64,
}

/// Gespeicherter Ort, z. B. „Nürburgring“.
#[derive(Debug, Clone)]
pub struct Place {
    pub id: i64,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub count: u64,
}

/// Liest Koordinaten wie „50.3356, 6.9475“ (Kopie aus Google Maps/OSM),
/// „50,3356 6,9475“, „50.3356; 6.9475“ oder „50.3356° N, 6.9475° O“.
pub fn parse_coords(s: &str) -> Option<(f64, f64)> {
    let up = s.trim().to_uppercase().replace('°', " ");
    let south = up.contains('S');
    let west = up.contains('W');
    let t = up.replace(['N', 'S', 'E', 'O', 'W'], " ");
    let parts: Vec<String> = if t.contains(';') {
        t.split(';').map(|x| x.trim().replace(',', ".")).collect()
    } else if t.contains('.') {
        // Dezimalpunkt → Komma/Leerzeichen trennen die beiden Zahlen
        t.split([',', ' '])
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        // Nur Leerzeichen trennen, Komma ist Dezimaltrenner
        t.split_whitespace().map(|x| x.replace(',', ".")).collect()
    };
    if parts.len() != 2 {
        return None;
    }
    let mut lat: f64 = parts[0].parse().ok()?;
    let mut lon: f64 = parts[1].parse().ok()?;
    if south {
        lat = -lat.abs();
    }
    if west {
        lon = -lon.abs();
    }
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

#[derive(Debug, Clone)]
pub struct Category {
    pub id: i64,
    pub name: String,
    /// Tastenkürzel 1–9
    pub hotkey: Option<u8>,
    pub count: u64,
}

#[derive(Debug, Clone)]
/// Unterkategorie (intern „Tag“). Gehört optional zu einer Hauptkategorie.
pub struct Tag {
    pub id: i64,
    pub name: String,
    pub count: u64,
    /// Hauptkategorie; `None` = ohne Hauptkategorie
    pub parent: Option<i64>,
}

/// Ergebnis von [`Db::resolve_subcategory`].
#[derive(Debug, Clone, Copy)]
pub struct ResolvedSub {
    pub id: i64,
    pub parent: Option<i64>,
    /// Neu angelegt (statt vorhanden)
    pub created: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct IndexEntry {
    pub id: i64,
    pub size: u64,
    pub mtime: i64,
    pub meta_version: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CategoryFilter {
    #[default]
    All,
    Uncategorized,
    Category(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    DateAsc,
    DateDesc,
    Name,
    Path,
}

/// Spalten mit Auswahllisten (für Vorschläge in der Suche).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Facet {
    Camera,
    Lens,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub category: CategoryFilter,
    pub tag: Option<i64>,
    /// Ausgeschlossene Hauptkategorien (samt ihrer Unterkategorien)
    pub exclude_categories: Vec<i64>,
    /// Ausgeschlossene Unterkategorien
    pub exclude_tags: Vec<i64>,
    pub year: Option<i32>,
    pub root: Option<i64>,
    /// Suchtext in [`crate::search`]-Syntax
    pub query: String,
    /// Bereich für freie Suchwörter
    pub scope: SearchScope,
    pub sort: SortOrder,
    /// Kartenausschnitt: (min. Breite, min. Länge, max. Breite, max. Länge)
    pub geo: Option<[f64; 4]>,
    /// Nur Fotos ohne Standort (keine Koordinaten, also auch kein gespeicherter Ort)
    pub no_location: bool,
}

impl Filter {
    pub fn is_default(&self) -> bool {
        Filter {
            sort: self.sort,
            scope: self.scope,
            ..Default::default()
        } == *self
            && self.query.trim().is_empty()
    }
}

/// Zuordnungen eines Fotos, wie sie synchronisiert werden (siehe `crate::sync`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncPhoto {
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub rating: u8,
    pub label: u8,
    /// Gespeicherter Ort (Name)
    pub place: Option<String>,
    /// Von Hand gesetzte Position (EXIF-Positionen werden nicht übertragen)
    pub pos: Option<(f64, f64)>,
}

/// (id, Dateiname, Größe, Datum, Zuordnungen)
pub type SyncRow = (i64, String, u64, String, SyncPhoto);

impl SyncPhoto {
    pub fn is_empty(&self) -> bool {
        *self == SyncPhoto::default()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub photos: u64,
    pub bytes: u64,
    pub uncategorized: u64,
    /// Fotos ohne Standort
    pub no_location: u64,
    pub with_exif_date: u64,
    /// Fotos, die mit einer älteren Metadaten-Version indiziert wurden
    pub outdated: u64,
}

/// Farbmarken (Nummer, Name, Farbe als RGB).
pub const LABELS: [(u8, &str, [u8; 3]); 5] = [
    (1, "Rot", [230, 50, 50]),
    (2, "Gelb", [245, 200, 0]),
    (3, "Grün", [40, 180, 80]),
    (4, "Blau", [30, 120, 240]),
    (5, "Violett", [150, 80, 230]),
];

/// Farbmarke aus Name oder Nummer („rot“, „2“, „keine“).
pub fn label_from_str(s: &str) -> Option<u8> {
    let s = s.trim().to_lowercase();
    if let Ok(n) = s.parse::<u8>() {
        return (n <= 5).then_some(n);
    }
    if matches!(s.as_str(), "keine" | "ohne" | "none") {
        return Some(0);
    }
    let s = s.replace("ü", "u");
    LABELS
        .iter()
        .find(|(_, n, _)| n.to_lowercase().replace("ü", "u").starts_with(&s) && !s.is_empty())
        .map(|(i, _, _)| *i)
        .or(match s.as_str() {
            "red" => Some(1),
            "yellow" => Some(2),
            "green" | "gruen" => Some(3),
            "blue" => Some(4),
            "purple" | "lila" => Some(5),
            _ => None,
        })
}

/// Ausführliche Kennzahlen für das Statistik-Fenster.
#[derive(Debug, Clone, Default)]
pub struct DetailedStats {
    pub photos: u64,
    pub bytes: u64,
    pub with_exif_date: u64,
    pub with_gps: u64,
    pub with_camera: u64,
    pub categorized: u64,
    pub tagged: u64,
    pub rating_counts: [u64; 6],
    pub label_counts: [u64; 6],
    /// Dateiendung (klein) → Anzahl, Bytes
    pub extensions: Vec<(String, u64, u64)>,
    pub years: Vec<(i32, u64)>,
    /// Anzahl je Monat (Jan = 0) über alle Jahre
    pub months: [u64; 12],
    /// Anzahl je Wochentag (Mo = 0) – nur Fotos mit EXIF-Datum
    pub weekdays: [u64; 7],
    /// Anzahl je Stunde – nur Fotos mit EXIF-Datum
    pub hours: [u64; 24],
    pub cameras: Vec<(String, u64)>,
    pub lenses: Vec<(String, u64)>,
    /// Größte Ordner: Pfad, Anzahl, Bytes
    pub folders: Vec<(String, u64, u64)>,
    pub first_date: Option<String>,
    pub last_date: Option<String>,
    pub busiest_day: Option<(String, u64)>,
}

pub struct Db {
    conn: Connection,
}

fn placeholders(n: usize) -> String {
    let mut s = String::with_capacity(n * 2);
    for i in 0..n {
        if i > 0 {
            s.push(',');
        }
        s.push('?');
    }
    s
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Normalisiert einen Ordnerpfad (ohne abschließenden Trenner, außer bei Laufwerken).
pub fn normalize_root(p: &Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let s = abs.to_string_lossy().to_string();
    let t = s.trim_end_matches(['/', '\\']);
    if t.is_empty() {
        s
    } else if t.ends_with(':') {
        format!("{t}\\")
    } else {
        t.to_string()
    }
}

fn path_key(s: &str) -> String {
    let mut k = s.trim_end_matches(['/', '\\']).to_string();
    if cfg!(windows) {
        k = k.replace('/', "\\").to_lowercase();
    }
    k.push(std::path::MAIN_SEPARATOR);
    k
}

/// `true`, wenn `inner` gleich `outer` ist oder darin liegt.
pub fn path_within(inner: &str, outer: &str) -> bool {
    path_key(inner).starts_with(&path_key(outer))
}

const LIKE: &str = " LIKE ? ESCAPE '\\'";

/// SQL-Bedingung „Foto hat keinen Standort“ (Tabellenalias `p`).
const NO_LOCATION: &str = "(p.gps_lat IS NULL OR p.gps_lon IS NULL)";

/// SQL-Bedingung für einen Suchbegriff.
fn term_sql(t: &Term, sql: &mut String, args: &mut Vec<Value>) {
    if matches!(t.scope, SearchScope::Rating | SearchScope::Label) {
        sql.push_str(if t.negate { " AND NOT " } else { " AND " });
        let v = t.value.trim();
        match t.scope {
            // sterne:3 = mindestens 3 · sterne:=3 = genau 3 · sterne:0 = unbewertet
            SearchScope::Rating => {
                let (exact, num) = match v.strip_prefix('=') {
                    Some(n) => (true, n),
                    None => (false, v),
                };
                let n = num
                    .trim_end_matches(['+', '*', '★'])
                    .parse::<i64>()
                    .ok()
                    .or_else(|| {
                        let stars = num.chars().filter(|c| *c == '*' || *c == '★').count();
                        (stars > 0).then_some(stars as i64)
                    });
                match n {
                    Some(0) => sql.push_str("(p.rating = 0)"),
                    Some(n) if exact => {
                        sql.push_str("(p.rating = ?)");
                        args.push(Value::Integer(n));
                    }
                    Some(n) => {
                        sql.push_str("(p.rating >= ?)");
                        args.push(Value::Integer(n));
                    }
                    None => sql.push_str("(0 = 1)"),
                }
            }
            _ => match label_from_str(v) {
                Some(l) => {
                    sql.push_str("(p.label = ?)");
                    args.push(Value::Integer(l as i64));
                }
                None => sql.push_str("(0 = 1)"),
            },
        }
        return;
    }
    if t.scope == SearchScope::Format {
        sql.push_str(if t.negate { " AND NOT " } else { " AND " });
        match Shape::parse(&t.value) {
            Some(s) => sql.push_str(&shape_sql(s)),
            None => sql.push_str("(0 = 1)"),
        }
        return;
    }
    if t.scope == SearchScope::Date {
        sql.push_str(if t.negate { " AND NOT " } else { " AND " });
        // Bereichsabfrage auf der indizierten Datumsspalte
        match search::parse_date_range(&t.value, true) {
            Some(r) => {
                sql.push_str("(p.date >= ? AND p.date < ?)");
                args.push(Value::Text(search::ymd_key(r.start)));
                args.push(Value::Text(search::ymd_key(r.end)));
            }
            None => sql.push_str("(0 = 1)"),
        }
        return;
    }
    // `ort:keiner` = ohne Standort, `-ort:keiner` = mit Standort
    if t.scope == SearchScope::Place && search::is_no_place(&t.value) {
        sql.push_str(if t.negate { " AND NOT " } else { " AND " });
        sql.push_str(NO_LOCATION);
        return;
    }
    let pat = Value::Text(format!("%{}%", escape_like(&t.value)));
    let cat = format!(
        "EXISTS (SELECT 1 FROM photo_categories pc JOIN categories c ON c.id = pc.category_id \
         WHERE pc.photo_id = p.id AND c.name{LIKE})"
    );
    let tag = format!(
        "EXISTS (SELECT 1 FROM photo_tags pt JOIN tags t ON t.id = pt.tag_id \
         WHERE pt.photo_id = p.id AND t.name{LIKE})"
    );
    let place =
        format!("EXISTS (SELECT 1 FROM places pl WHERE pl.id = p.place_id AND pl.name{LIKE})");
    let (cond, n) = match t.scope {
        SearchScope::Place => (place, 1),
        SearchScope::Name => (format!("p.name{LIKE}"), 1),
        SearchScope::Camera => (format!("COALESCE(p.camera, ''){LIKE}"), 1),
        SearchScope::Lens => (format!("COALESCE(p.lens, ''){LIKE}"), 1),
        SearchScope::Path => (format!("p.path{LIKE}"), 1),
        // Haupt- und Unterkategorien; `-kategorie:motorsport` schließt auch die
        // Unterkategorien von „Motorsport“ aus
        SearchScope::Category => (
            format!(
                "({cat} OR {tag} OR EXISTS (SELECT 1 FROM photo_tags pt JOIN tags t ON t.id = pt.tag_id \
                 JOIN categories c ON c.id = t.parent_id WHERE pt.photo_id = p.id AND c.name{LIKE}))"
            ),
            3,
        ),
        SearchScope::Tag => (tag, 1),
        SearchScope::Date | SearchScope::Rating | SearchScope::Label | SearchScope::Format => {
            unreachable!()
        }
        SearchScope::All => (
            format!(
                "(p.path{LIKE} OR COALESCE(p.camera, ''){LIKE} OR COALESCE(p.lens, ''){LIKE} \
                 OR {cat} OR {tag} OR {place})"
            ),
            6,
        ),
    };
    sql.push_str(if t.negate { " AND NOT " } else { " AND " });
    sql.push_str(&cond);
    for _ in 0..n {
        args.push(pat.clone());
    }
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("Kann Datenbank {} nicht öffnen", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(30))?;
        conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
        conn.execute_batch(
            "PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-65536;",
        )?;
        conn.execute_batch(SCHEMA)?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    /// Ergänzt Spalten älterer Datenbanken.
    fn migrate(&self) -> Result<()> {
        let mut st = self
            .conn
            .prepare("SELECT name FROM pragma_table_info('photos')")?;
        let cols: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        if !cols.iter().any(|c| c == "lens") {
            self.conn
                .execute_batch("ALTER TABLE photos ADD COLUMN lens TEXT;")?;
        }
        if !cols.iter().any(|c| c == "gps_lat") {
            self.conn.execute_batch(
                "ALTER TABLE photos ADD COLUMN gps_lat REAL; ALTER TABLE photos ADD COLUMN gps_lon REAL;",
            )?;
        }
        for (col, ty) in [
            ("rating", "INTEGER NOT NULL DEFAULT 0"),
            ("label", "INTEGER NOT NULL DEFAULT 0"),
            ("phash", "INTEGER"),
            ("fhash", "INTEGER"),
        ] {
            if !cols.iter().any(|c| c == col) {
                self.conn
                    .execute_batch(&format!("ALTER TABLE photos ADD COLUMN {col} {ty};"))?;
            }
        }
        self.conn
            .execute_batch("CREATE INDEX IF NOT EXISTS idx_photos_size ON photos(size);")?;
        // Tags → Unterkategorien: Spalte für die Hauptkategorie
        let has_parent: bool = self.conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('tags') WHERE name = 'parent_id'",
            [],
            |r| Ok(r.get::<_, i64>(0)? > 0),
        )?;
        if !has_parent {
            self.conn.execute_batch(
                "ALTER TABLE tags ADD COLUMN parent_id INTEGER REFERENCES categories(id) ON DELETE SET NULL;",
            )?;
        }
        if !cols.iter().any(|c| c == "place_id") {
            self.conn.execute_batch(
                "ALTER TABLE photos ADD COLUMN place_id INTEGER REFERENCES places(id) ON DELETE SET NULL;
                 ALTER TABLE photos ADD COLUMN gps_manual INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        self.conn
            .execute_batch("CREATE INDEX IF NOT EXISTS idx_photos_place ON photos(place_id);")?;
        if !cols.iter().any(|c| c == "meta_version") {
            self.conn.execute_batch(
                "ALTER TABLE photos ADD COLUMN meta_version INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        // Einmalig: Fotos ohne Maße beim nächsten Scan neu auswerten – der Scanner
        // liest jetzt auch den JPEG-Kopf (für die Quer-/Hochformat-Erkennung).
        if self.setting("migr_dims").is_none() {
            self.conn.execute_batch(
                "UPDATE photos SET meta_version = 0 WHERE width IS NULL OR height IS NULL;",
            )?;
            self.set_setting("migr_dims", "1")?;
        }
        Ok(())
    }

    // ------------------------------------------------------- Sicherung / Import

    /// Schreibt eine vollständige, konsistente Kopie der Datenbank nach `dest`
    /// (auch während andere lesen/schreiben). Eine vorhandene Datei wird ersetzt.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp = dest.with_extension(format!("tmp{}", std::process::id()));
        if tmp.exists() {
            std::fs::remove_file(&tmp)?;
        }
        self.conn
            .execute("VACUUM INTO ?1", [tmp.to_string_lossy()])
            .with_context(|| format!("Sicherung nach {} fehlgeschlagen", dest.display()))?;
        if dest.exists() {
            std::fs::remove_file(dest)
                .with_context(|| format!("Kann {} nicht überschreiben", dest.display()))?;
        }
        std::fs::rename(&tmp, dest)?;
        Ok(())
    }

    /// Prüft, ob `path` eine Phototool-Datenbank ist, und liefert ihren Inhalt
    /// (Fotos, Kategorien, Orte) – ohne sie zu verändern.
    pub fn check_file(path: &Path) -> Result<ImportInfo> {
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("Kann {} nicht öffnen", path.display()))?;
        let has = |t: &str| -> Result<bool> {
            Ok(conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [t],
                    |r| r.get::<_, i64>(0),
                )
                .context("Keine gültige Datenbank-Datei")?
                > 0)
        };
        if !has("photos")? || !has("categories")? || !has("roots")? {
            bail!("{} ist keine Phototool-Datenbank", path.display());
        }
        let count = |t: &str| -> Result<u64> {
            if !has(t)? {
                return Ok(0);
            }
            Ok(
                conn.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| {
                    r.get::<_, i64>(0)
                })? as u64,
            )
        };
        Ok(ImportInfo {
            photos: count("photos")?,
            categories: count("categories")?,
            subcategories: count("tags")?,
            places: count("places")?,
            roots: count("roots")?,
        })
    }

    // ------------------------------------------------------------ Einstellungen

    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------ Ordner

    pub fn add_root(&self, path: &Path) -> Result<i64> {
        let norm = normalize_root(path);
        for r in self.roots()? {
            if path_key(&r.path) == path_key(&norm) {
                return Ok(r.id);
            }
            if path_within(&norm, &r.path) || path_within(&r.path, &norm) {
                bail!(
                    "„{norm}“ überschneidet sich mit dem bereits vorhandenen Ordner „{}“",
                    r.path
                );
            }
        }
        self.conn
            .execute("INSERT INTO roots(path) VALUES (?1)", [&norm])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn remove_root(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM roots WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn roots(&self) -> Result<Vec<Root>> {
        let mut st = self.conn.prepare(
            "SELECT r.id, r.path, r.last_scan,
                    (SELECT COUNT(*) FROM photos p WHERE p.root_id = r.id)
             FROM roots r ORDER BY r.path",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Root {
                id: r.get(0)?,
                path: r.get(1)?,
                last_scan: r.get(2)?,
                count: r.get::<_, i64>(3)? as u64,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ordner, der `path` enthält (falls vorhanden).
    pub fn root_containing(&self, path: &str) -> Result<Option<Root>> {
        Ok(self
            .roots()?
            .into_iter()
            .find(|r| path_within(path, &r.path)))
    }

    pub fn set_root_scanned(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE roots SET last_scan = ?1 WHERE id = ?2",
            params![crate::util::now_string(), id],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------ Fotos

    /// Pfad → (id, Größe, mtime, Version) aller Fotos eines Ordners – Basis für den inkrementellen Scan.
    pub fn load_index(&self, root_id: i64) -> Result<HashMap<String, IndexEntry>> {
        let mut st = self
            .conn
            .prepare("SELECT path, id, size, mtime, meta_version FROM photos WHERE root_id = ?1")?;
        let mut map = HashMap::new();
        let mut rows = st.query([root_id])?;
        while let Some(r) = rows.next()? {
            map.insert(
                r.get::<_, String>(0)?,
                IndexEntry {
                    id: r.get(1)?,
                    size: r.get::<_, i64>(2)? as u64,
                    mtime: r.get(3)?,
                    meta_version: r.get(4)?,
                },
            );
        }
        Ok(map)
    }

    /// Fügt Fotos ein oder aktualisiert sie (Kategorien und Tags bleiben erhalten).
    pub fn upsert_photos(&mut self, root_id: i64, photos: &[NewPhoto]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO photos(root_id, path, dir, name, size, mtime, date, date_exif,
                                    camera, width, height, orientation, lens, meta_version,
                                    gps_lat, gps_lon)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT(path) DO UPDATE SET
                    root_id = excluded.root_id, dir = excluded.dir, name = excluded.name,
                    size = excluded.size, mtime = excluded.mtime, date = excluded.date,
                    date_exif = excluded.date_exif, camera = excluded.camera,
                    width = excluded.width, height = excluded.height,
                    orientation = excluded.orientation, lens = excluded.lens,
                    meta_version = excluded.meta_version,
                    -- Von Hand gesetzte Orte bleiben beim erneuten Scan erhalten
                    gps_lat = CASE WHEN photos.gps_manual = 1 THEN photos.gps_lat ELSE excluded.gps_lat END,
                    gps_lon = CASE WHEN photos.gps_manual = 1 THEN photos.gps_lon ELSE excluded.gps_lon END,
                    phash = NULL, fhash = NULL",
            )?;
            for p in photos {
                st.execute(params![
                    root_id,
                    p.path,
                    p.dir,
                    p.name,
                    p.size as i64,
                    p.mtime,
                    p.date,
                    p.date_exif,
                    p.camera,
                    p.width,
                    p.height,
                    p.orientation,
                    p.lens,
                    META_VERSION,
                    p.gps.map(|g| g.0),
                    p.gps.map(|g| g.1)
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_photos(&mut self, ids: &[i64]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for chunk in ids.chunks(CHUNK) {
            tx.execute(
                &format!(
                    "DELETE FROM photos WHERE id IN ({})",
                    placeholders(chunk.len())
                ),
                params_from_iter(chunk.iter()),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Verschiebt einen Indexeintrag nach einem Datei-Move.
    pub fn move_photo(&self, id: i64, root_id: i64, new_path: &Path) -> Result<()> {
        let path = new_path.to_string_lossy();
        let dir = new_path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let name = new_path
            .file_name()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        self.conn.execute(
            "UPDATE photos SET path = ?1, dir = ?2, name = ?3, root_id = ?4 WHERE id = ?5",
            params![path, dir, name, root_id, id],
        )?;
        Ok(())
    }

    /// IDs aller Fotos, die zum Filter passen – in Sortierreihenfolge.
    /// Nur IDs (8 Byte/Foto), damit auch Millionen Fotos kaum Speicher brauchen.
    pub fn query_ids(&self, f: &Filter) -> Result<Vec<i64>> {
        let (mut sql, args) = Self::where_clause("SELECT p.id FROM photos p", f);
        sql.push_str(match f.sort {
            SortOrder::DateAsc => " ORDER BY p.date, p.id",
            SortOrder::DateDesc => " ORDER BY p.date DESC, p.id DESC",
            SortOrder::Name => " ORDER BY p.name COLLATE NOCASE, p.id",
            SortOrder::Path => " ORDER BY p.path",
        });
        let mut st = self.conn.prepare(&sql)?;
        let ids = st
            .query_map(params_from_iter(args.iter()), |r| r.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        Ok(ids)
    }

    /// GPS-Positionen (id, Breite, Länge) aller Fotos, die zum Filter passen.
    pub fn geo_points(&self, f: &Filter) -> Result<Vec<(i64, f64, f64)>> {
        let (mut sql, args) =
            Self::where_clause("SELECT p.id, p.gps_lat, p.gps_lon FROM photos p", f);
        sql.push_str(" AND p.gps_lat IS NOT NULL AND p.gps_lon IS NOT NULL");
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(args.iter()), |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // -------------------------------------------------------------- Format

    /// Anzahl der Fotos je Format (Quer, Hoch, Quadratisch) in der ganzen Bibliothek.
    pub fn shape_counts(&self) -> Result<[u64; 3]> {
        let mut out = [0u64; 3];
        for (i, s) in Shape::ALL.into_iter().enumerate() {
            out[i] = self.conn.query_row(
                &format!("SELECT COUNT(*) FROM photos p WHERE {}", shape_sql(s)),
                [],
                |r| r.get::<_, i64>(0),
            )? as u64;
        }
        Ok(out)
    }

    // ---------------------------------------------------------------- Orte

    pub fn places(&self) -> Result<Vec<Place>> {
        let mut st = self.conn.prepare(
            "SELECT pl.id, pl.name, pl.lat, pl.lon,
                    (SELECT COUNT(*) FROM photos p WHERE p.place_id = pl.id)
             FROM places pl ORDER BY pl.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Place {
                id: r.get(0)?,
                name: r.get(1)?,
                lat: r.get(2)?,
                lon: r.get(3)?,
                count: r.get::<_, i64>(4)? as u64,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn place_by_name(&self, name: &str) -> Result<Option<Place>> {
        let want = name.trim().to_lowercase();
        Ok(self
            .places()?
            .into_iter()
            .find(|p| p.name.to_lowercase() == want))
    }

    /// Schreibt (frisch gelesene) EXIF-Positionen zurück, z. B. nach dem Entfernen
    /// eines manuellen Orts.
    pub fn restore_gps(&mut self, rows: &[(i64, Option<(f64, f64)>)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "UPDATE photos SET gps_lat = ?1, gps_lon = ?2 WHERE id = ?3 AND gps_manual = 0",
            )?;
            for (id, g) in rows {
                st.execute(params![g.map(|x| x.0), g.map(|x| x.1), id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn create_place(&self, name: &str, lat: f64, lon: f64) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Der Ortsname darf nicht leer sein");
        }
        if self.place_by_name(name)?.is_some() {
            bail!("Den Ort „{name}“ gibt es bereits");
        }
        self.conn.execute(
            "INSERT INTO places(name, lat, lon) VALUES (?1, ?2, ?3)",
            params![name, lat, lon],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_place(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Der Ortsname darf nicht leer sein");
        }
        if self.place_by_name(name)?.is_some_and(|p| p.id != id) {
            bail!("Den Ort „{name}“ gibt es bereits");
        }
        self.conn.execute(
            "UPDATE places SET name = ?1 WHERE id = ?2",
            params![name, id],
        )?;
        Ok(())
    }

    /// Verschiebt einen Ort; alle Fotos dieses Orts wandern mit.
    pub fn move_place(&mut self, id: i64, lat: f64, lon: f64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE places SET lat = ?1, lon = ?2 WHERE id = ?3",
            params![lat, lon, id],
        )?;
        tx.execute(
            "UPDATE photos SET gps_lat = ?1, gps_lon = ?2 WHERE place_id = ?3",
            params![lat, lon, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Löscht einen Ort. Die Fotos behalten ihre (manuelle) Position.
    pub fn delete_place(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM places WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Weist Fotos einen gespeicherten Ort zu (Position = Position des Orts).
    pub fn assign_place(&mut self, photo_ids: &[i64], place: i64) -> Result<()> {
        let (lat, lon): (f64, f64) =
            self.conn
                .query_row("SELECT lat, lon FROM places WHERE id = ?1", [place], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
        self.update_location(photo_ids, Some(place), Some((lat, lon)))
    }

    /// Setzt eine manuelle Position ohne gespeicherten Ort.
    pub fn set_location(&mut self, photo_ids: &[i64], lat: f64, lon: f64) -> Result<()> {
        self.update_location(photo_ids, None, Some((lat, lon)))
    }

    /// Entfernt manuelle Orte. Die EXIF-Position wird beim nächsten Scan wieder gelesen.
    pub fn clear_location(&mut self, photo_ids: &[i64]) -> Result<()> {
        self.update_location(photo_ids, None, None)
    }

    fn update_location(
        &mut self,
        photo_ids: &[i64],
        place: Option<i64>,
        pos: Option<(f64, f64)>,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        for chunk in photo_ids.chunks(CHUNK) {
            let ph = placeholders(chunk.len());
            match pos {
                Some((lat, lon)) => {
                    let mut args: Vec<Value> = vec![
                        place.map_or(Value::Null, Value::Integer),
                        Value::Real(lat),
                        Value::Real(lon),
                    ];
                    args.extend(chunk.iter().map(|&i| Value::Integer(i)));
                    tx.execute(
                        &format!(
                            "UPDATE photos SET place_id = ?, gps_lat = ?, gps_lon = ?, gps_manual = 1
                             WHERE id IN ({ph})"
                        ),
                        params_from_iter(args.iter()),
                    )?;
                }
                None => {
                    // Nur manuell gesetzte Positionen entfernen; meta_version = 0 sorgt
                    // dafür, dass der nächste Scan die EXIF-Position neu einliest.
                    tx.execute(
                        &format!(
                            "UPDATE photos SET place_id = NULL, gps_lat = NULL, gps_lon = NULL,
                                    gps_manual = 0, meta_version = 0
                             WHERE gps_manual = 1 AND id IN ({ph})"
                        ),
                        params_from_iter(chunk.iter()),
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Baut "<select> WHERE …" für einen Filter.
    fn where_clause(select: &str, f: &Filter) -> (String, Vec<Value>) {
        let mut sql = format!("{select} WHERE 1=1");
        let mut args: Vec<Value> = Vec::new();
        match f.category {
            CategoryFilter::All => {}
            CategoryFilter::Uncategorized => sql.push_str(
                " AND NOT EXISTS (SELECT 1 FROM photo_categories pc WHERE pc.photo_id = p.id)",
            ),
            CategoryFilter::Category(c) => {
                sql.push_str(
                    " AND p.id IN (SELECT photo_id FROM photo_categories WHERE category_id = ?)",
                );
                args.push(Value::Integer(c));
            }
        }
        if let Some(t) = f.tag {
            sql.push_str(" AND p.id IN (SELECT photo_id FROM photo_tags WHERE tag_id = ?)");
            args.push(Value::Integer(t));
        }
        for &c in &f.exclude_categories {
            // Hauptkategorie selbst oder eine ihrer Unterkategorien
            sql.push_str(
                " AND p.id NOT IN (SELECT photo_id FROM photo_categories WHERE category_id = ?) \
                 AND p.id NOT IN (SELECT pt.photo_id FROM photo_tags pt JOIN tags t ON t.id = pt.tag_id \
                 WHERE t.parent_id = ?)",
            );
            args.push(Value::Integer(c));
            args.push(Value::Integer(c));
        }
        for &t in &f.exclude_tags {
            sql.push_str(" AND p.id NOT IN (SELECT photo_id FROM photo_tags WHERE tag_id = ?)");
            args.push(Value::Integer(t));
        }
        if let Some(y) = f.year {
            sql.push_str(" AND p.date >= ? AND p.date < ?");
            args.push(Value::Text(format!("{y:04}")));
            args.push(Value::Text(format!("{:04}", y + 1)));
        }
        if let Some(r) = f.root {
            sql.push_str(" AND p.root_id = ?");
            args.push(Value::Integer(r));
        }
        if let Some([la0, lo0, la1, lo1]) = f.geo {
            sql.push_str(" AND p.gps_lat BETWEEN ? AND ? AND p.gps_lon BETWEEN ? AND ?");
            args.extend([
                Value::Real(la0),
                Value::Real(la1),
                Value::Real(lo0),
                Value::Real(lo1),
            ]);
        }
        if f.no_location {
            sql.push_str(&format!(" AND {NO_LOCATION}"));
        }
        for term in search::parse(&f.query, f.scope) {
            term_sql(&term, &mut sql, &mut args);
        }
        (sql, args)
    }

    /// Details zu den angegebenen IDs (Reihenfolge nicht garantiert).
    pub fn get_photos(&self, ids: &[i64]) -> Result<Vec<Photo>> {
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(CHUNK) {
            let ph = placeholders(chunk.len());
            let mut st = self.conn.prepare(&format!(
                "SELECT id, root_id, path, dir, name, size, mtime, date, date_exif, camera,
                        width, height, orientation, lens, gps_lat, gps_lon, rating, label,
                        place_id, gps_manual
                 FROM photos WHERE id IN ({ph})"
            ))?;
            let rows = st.query_map(params_from_iter(chunk.iter()), |r| {
                Ok(Photo {
                    id: r.get(0)?,
                    root_id: r.get(1)?,
                    path: r.get(2)?,
                    dir: r.get(3)?,
                    name: r.get(4)?,
                    size: r.get::<_, i64>(5)? as u64,
                    mtime: r.get(6)?,
                    date: r.get(7)?,
                    date_exif: r.get(8)?,
                    camera: r.get(9)?,
                    width: r.get(10)?,
                    height: r.get(11)?,
                    orientation: r.get(12)?,
                    lens: r.get(13)?,
                    gps: match (r.get::<_, Option<f64>>(14)?, r.get::<_, Option<f64>>(15)?) {
                        (Some(a), Some(b)) => Some((a, b)),
                        _ => None,
                    },
                    rating: r.get(16)?,
                    label: r.get(17)?,
                    place: r.get(18)?,
                    gps_manual: r.get(19)?,
                    categories: Vec::new(),
                    tags: Vec::new(),
                })
            })?;
            let start = out.len();
            for r in rows {
                out.push(r?);
            }
            let cats = self.links_for("photo_categories", "category_id", chunk)?;
            let tags = self.links_for("photo_tags", "tag_id", chunk)?;
            for p in &mut out[start..] {
                if let Some(c) = cats.get(&p.id) {
                    p.categories = c.clone();
                }
                if let Some(t) = tags.get(&p.id) {
                    p.tags = t.clone();
                }
            }
        }
        Ok(out)
    }

    fn links_for(&self, table: &str, col: &str, ids: &[i64]) -> Result<HashMap<i64, Vec<i64>>> {
        let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
        for chunk in ids.chunks(CHUNK) {
            let mut st = self.conn.prepare(&format!(
                "SELECT photo_id, {col} FROM {table} WHERE photo_id IN ({})",
                placeholders(chunk.len())
            ))?;
            let mut rows = st.query(params_from_iter(chunk.iter()))?;
            while let Some(r) = rows.next()? {
                map.entry(r.get(0)?).or_default().push(r.get(1)?);
            }
        }
        Ok(map)
    }

    fn photos_linked(&self, table: &str, col: &str, id: i64) -> Result<Vec<Photo>> {
        let mut st = self
            .conn
            .prepare(&format!("SELECT photo_id FROM {table} WHERE {col} = ?1"))?;
        let ids = st
            .query_map([id], |r| r.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        let mut photos = self.get_photos(&ids)?;
        photos.sort_by(|a, b| a.date.cmp(&b.date).then(a.id.cmp(&b.id)));
        Ok(photos)
    }

    /// Alle Fotos einer Kategorie (für den Export).
    pub fn photos_in_category(&self, category_id: i64) -> Result<Vec<Photo>> {
        self.photos_linked("photo_categories", "category_id", category_id)
    }

    /// Alle Fotos mit einem Tag (für den Export).
    pub fn photos_with_tag(&self, tag_id: i64) -> Result<Vec<Photo>> {
        self.photos_linked("photo_tags", "tag_id", tag_id)
    }

    /// (id, Pfad, Größe, mtime) aller Fotos – für die Thumbnail-Vorberechnung.
    pub fn all_files(&self) -> Result<Vec<(i64, String, u64, i64)>> {
        let mut st = self
            .conn
            .prepare("SELECT id, path, size, mtime FROM photos ORDER BY date")?;
        let rows = st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64, r.get(3)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn years(&self) -> Result<Vec<(i32, u64)>> {
        let mut st = self.conn.prepare(
            "SELECT substr(date, 1, 4) AS y, COUNT(*) FROM photos GROUP BY y ORDER BY y DESC",
        )?;
        let rows = st.query_map([], |r| {
            let y: String = r.get(0)?;
            Ok((y.parse::<i32>().unwrap_or(0), r.get::<_, i64>(1)? as u64))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ------------------------------------------------------- Sterne & Farben

    fn update_many(&mut self, set: &str, value: i64, ids: &[i64]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for chunk in ids.chunks(CHUNK) {
            let mut args: Vec<Value> = vec![Value::Integer(value)];
            args.extend(chunk.iter().map(|i| Value::Integer(*i)));
            tx.execute(
                &format!(
                    "UPDATE photos SET {set} = ? WHERE id IN ({})",
                    placeholders(chunk.len())
                ),
                params_from_iter(args.iter()),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Sterne 0–5 setzen.
    pub fn set_rating(&mut self, ids: &[i64], rating: u8) -> Result<()> {
        self.update_many("rating", rating.min(5) as i64, ids)
    }

    /// Farbmarke 0–5 setzen (0 = keine).
    pub fn set_label(&mut self, ids: &[i64], label: u8) -> Result<()> {
        self.update_many("label", label.min(5) as i64, ids)
    }

    // ------------------------------------------------------- Duplikate

    /// Fotos, deren Dateigröße mehrfach vorkommt – nur sie können identisch sein.
    /// (id, Pfad, Größe, gespeicherter Inhalts-Hash)
    pub fn same_size_files(&self) -> Result<Vec<SizeRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, path, size, fhash FROM photos
             WHERE size IN (SELECT size FROM photos GROUP BY size HAVING COUNT(*) > 1)
             ORDER BY size, id",
        )?;
        let rows = st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64, r.get(3)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn set_fhashes(&mut self, hashes: &[(i64, u64)]) -> Result<()> {
        self.set_hashes("fhash", hashes)
    }

    pub fn set_phashes(&mut self, hashes: &[(i64, u64)]) -> Result<()> {
        self.set_hashes("phash", hashes)
    }

    fn set_hashes(&mut self, col: &str, hashes: &[(i64, u64)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut st =
                tx.prepare_cached(&format!("UPDATE photos SET {col} = ?1 WHERE id = ?2"))?;
            for (id, h) in hashes {
                st.execute(params![*h as i64, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Verwirft alle Bild-Fingerabdrücke (nach einer Änderung des Verfahrens).
    pub fn reset_phashes(&self) -> Result<()> {
        self.conn.execute("UPDATE photos SET phash = NULL", [])?;
        Ok(())
    }

    /// (id, Pfad, Größe, mtime, Bild-Hash) aller Fotos – für die Ähnlichkeitssuche.
    pub fn phash_rows(&self) -> Result<Vec<HashRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, path, size, mtime, phash FROM photos ORDER BY id")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get::<_, i64>(2)? as u64,
                r.get(3)?,
                r.get(4)?,
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    // ------------------------------------------------------- Beobachtung

    /// Entfernt eine Datei bzw. alles unterhalb eines Ordners aus dem Index.
    pub fn delete_path(&mut self, path: &str) -> Result<usize> {
        // Trenner mit escapen – unter Windows ist er selbst das Escape-Zeichen
        let prefix = format!(
            "{}%",
            escape_like(&format!(
                "{}{}",
                path.trim_end_matches(['/', '\\']),
                std::path::MAIN_SEPARATOR
            ))
        );
        let n = self.conn.execute(
            "DELETE FROM photos WHERE path = ?1 OR path LIKE ?2 ESCAPE '\\'",
            params![path, prefix],
        )?;
        Ok(n)
    }

    pub fn index_entry(&self, path: &str) -> Result<Option<IndexEntry>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, size, mtime, meta_version FROM photos WHERE path = ?1",
                [path],
                |r| {
                    Ok(IndexEntry {
                        id: r.get(0)?,
                        size: r.get::<_, i64>(1)? as u64,
                        mtime: r.get(2)?,
                        meta_version: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    // ------------------------------------------------------- Statistik

    pub fn detailed_stats(&self) -> Result<DetailedStats> {
        let mut s = DetailedStats::default();
        let one = |sql: &str| -> Result<u64> {
            Ok(self.conn.query_row(sql, [], |r| r.get::<_, i64>(0))? as u64)
        };
        s.photos = one("SELECT COUNT(*) FROM photos")?;
        s.bytes = one("SELECT COALESCE(SUM(size), 0) FROM photos")?;
        s.with_exif_date = one("SELECT COALESCE(SUM(date_exif), 0) FROM photos")?;
        s.with_gps = one("SELECT COUNT(*) FROM photos WHERE gps_lat IS NOT NULL")?;
        s.with_camera =
            one("SELECT COUNT(*) FROM photos WHERE camera IS NOT NULL AND camera <> ''")?;
        s.categorized = one("SELECT COUNT(DISTINCT photo_id) FROM photo_categories")?;
        s.tagged = one("SELECT COUNT(DISTINCT photo_id) FROM photo_tags")?;
        let pairs = |sql: &str| -> Result<Vec<(i64, u64)>> {
            let mut st = self.conn.prepare(sql)?;
            let rows = st.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as u64))
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        };
        for (k, n) in pairs("SELECT rating, COUNT(*) FROM photos GROUP BY rating")? {
            s.rating_counts[k.clamp(0, 5) as usize] += n;
        }
        for (k, n) in pairs("SELECT label, COUNT(*) FROM photos GROUP BY label")? {
            s.label_counts[k.clamp(0, 5) as usize] += n;
        }
        for (k, n) in
            pairs("SELECT CAST(substr(date, 6, 2) AS INTEGER), COUNT(*) FROM photos GROUP BY 1")?
        {
            if (1..=12).contains(&k) {
                s.months[k as usize - 1] += n;
            }
        }
        // strftime('%w'): 0 = Sonntag
        for (k, n) in pairs(
            "SELECT CAST(strftime('%w', substr(date, 1, 10)) AS INTEGER), COUNT(*) FROM photos
             WHERE date_exif = 1 GROUP BY 1",
        )? {
            if (0..7).contains(&k) {
                s.weekdays[((k + 6) % 7) as usize] += n;
            }
        }
        for (k, n) in pairs(
            "SELECT CAST(substr(date, 12, 2) AS INTEGER), COUNT(*) FROM photos WHERE date_exif = 1 GROUP BY 1",
        )? {
            if (0..24).contains(&k) {
                s.hours[k as usize] += n;
            }
        }
        // Dateiendung: Teil nach dem letzten Punkt
        let mut st = self.conn.prepare(
            "SELECT lower(replace(name, rtrim(name, replace(name, '.', '')), '')) AS ext,
                    COUNT(*), SUM(size)
             FROM photos GROUP BY ext ORDER BY 2 DESC",
        )?;
        s.extensions = st
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, i64>(1)? as u64,
                    r.get::<_, i64>(2)? as u64,
                ))
            })?
            .collect::<Result<_, _>>()?;
        let mut st = self.conn.prepare(
            "SELECT dir, COUNT(*), SUM(size) FROM photos GROUP BY dir ORDER BY 2 DESC LIMIT 8",
        )?;
        s.folders = st
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, i64>(1)? as u64,
                    r.get::<_, i64>(2)? as u64,
                ))
            })?
            .collect::<Result<_, _>>()?;
        s.years = self.years()?;
        s.cameras = self
            .facet_values(Facet::Camera)?
            .into_iter()
            .take(8)
            .collect();
        s.lenses = self
            .facet_values(Facet::Lens)?
            .into_iter()
            .take(8)
            .collect();
        let (first, last): (Option<String>, Option<String>) = self.conn.query_row(
            "SELECT MIN(date), MAX(date) FROM photos WHERE date_exif = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        s.first_date = first;
        s.last_date = last;
        s.busiest_day = self
            .conn
            .query_row(
                "SELECT substr(date, 1, 10) AS d, COUNT(*) FROM photos WHERE date_exif = 1
                 GROUP BY d ORDER BY 2 DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)),
            )
            .optional()?;
        Ok(s)
    }

    /// Anzahl Fotos je Aufnahmetag (YYYY-MM-DD), aufsteigend – für den Kalender.
    pub fn day_counts(&self) -> Result<Vec<(String, u64)>> {
        let mut st = self.conn.prepare(
            "SELECT substr(date, 1, 10) AS d, COUNT(*) FROM photos GROUP BY d ORDER BY d",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Alle vorkommenden Kameras bzw. Objektive mit Anzahl (häufigste zuerst).
    pub fn facet_values(&self, facet: Facet) -> Result<Vec<(String, u64)>> {
        let col = match facet {
            Facet::Camera => "camera",
            Facet::Lens => "lens",
        };
        let mut st = self.conn.prepare(&format!(
            "SELECT {col}, COUNT(*) AS n FROM photos WHERE {col} IS NOT NULL AND {col} <> ''
             GROUP BY {col} ORDER BY n DESC, {col}"
        ))?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn stats(&self) -> Result<Stats> {
        let (photos, bytes, with_exif_date, outdated, no_location): (i64, i64, i64, i64, i64) =
            self.conn.query_row(
                &format!(
                    "SELECT COUNT(*), COALESCE(SUM(size), 0), COALESCE(SUM(date_exif), 0),
                        COALESCE(SUM(meta_version < ?1), 0), COALESCE(SUM({NO_LOCATION}), 0)
                     FROM photos p"
                ),
                [META_VERSION],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        let categorized: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT photo_id) FROM photo_categories",
            [],
            |r| r.get(0),
        )?;
        Ok(Stats {
            photos: photos as u64,
            bytes: bytes as u64,
            uncategorized: (photos - categorized).max(0) as u64,
            no_location: no_location as u64,
            with_exif_date: with_exif_date as u64,
            outdated: outdated as u64,
        })
    }

    // ------------------------------------------------------------ Synchronisierung
    //
    // Die Abgleich-Logik steht in `crate::sync`; hier nur die lokalen Lese- und
    // Schreibzugriffe. Die `sync_apply_*`-Funktionen öffnen keine eigene
    // Transaktion, damit `sync_begin`/`sync_commit` viele Änderungen bündeln können.

    /// Zuordnungen je Foto: (id, Name, Größe, Datum, Zuordnungen).
    pub fn sync_photos(&self) -> Result<Vec<SyncRow>> {
        let mut st = self.conn.prepare(
            "SELECT p.id, p.name, p.size, p.date, p.rating, p.label, pl.name,
                    p.gps_manual, p.gps_lat, p.gps_lon,
                    (SELECT group_concat(c.name, char(31)) FROM photo_categories pc
                       JOIN categories c ON c.id = pc.category_id WHERE pc.photo_id = p.id),
                    (SELECT group_concat(t.name, char(31)) FROM photo_tags pt
                       JOIN tags t ON t.id = pt.tag_id WHERE pt.photo_id = p.id)
             FROM photos p LEFT JOIN places pl ON pl.id = p.place_id",
        )?;
        let split = |s: Option<String>| -> Vec<String> {
            s.map(|s| s.split('\u{1f}').map(str::to_string).collect())
                .unwrap_or_default()
        };
        let rows = st.query_map([], |r| {
            let manual: bool = r.get(7)?;
            let lat: Option<f64> = r.get(8)?;
            let lon: Option<f64> = r.get(9)?;
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)? as u64,
                r.get::<_, String>(3)?,
                SyncPhoto {
                    categories: split(r.get(10)?),
                    tags: split(r.get(11)?),
                    rating: r.get::<_, i64>(4)?.clamp(0, 5) as u8,
                    label: r.get::<_, i64>(5)?.clamp(0, 5) as u8,
                    place: r.get(6)?,
                    pos: match (manual, lat, lon) {
                        (true, Some(a), Some(b)) => Some((a, b)),
                        _ => None,
                    },
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Unterkategorien mit dem Namen ihrer Hauptkategorie.
    pub fn sync_tag_defs(&self) -> Result<Vec<(String, Option<String>)>> {
        let mut st = self.conn.prepare(
            "SELECT t.name, c.name FROM tags t LEFT JOIN categories c ON c.id = t.parent_id",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn sync_state(&self) -> Result<HashMap<String, i64>> {
        let mut st = self.conn.prepare("SELECT id, hash FROM sync_state")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn sync_save_state(&mut self, rows: &[(String, i64)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO sync_state(id, hash) VALUES (?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET hash = excluded.hash",
            )?;
            for (id, h) in rows {
                st.execute(params![id, h])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Vergisst den Abgleich-Stand (z. B. bei einem anderen Server).
    pub fn sync_reset(&self) -> Result<()> {
        self.conn.execute("DELETE FROM sync_state", [])?;
        Ok(())
    }

    pub fn sync_begin(&self) -> Result<()> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        Ok(())
    }

    pub fn sync_commit(&self) -> Result<()> {
        self.conn.execute_batch("COMMIT")?;
        Ok(())
    }

    pub fn sync_rollback(&self) {
        let _ = self.conn.execute_batch("ROLLBACK");
    }

    fn category_id(&self, name: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM categories WHERE name = ?1 COLLATE NOCASE",
                [name.trim()],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Kategorie anlegen bzw. Taste übernehmen (nur wenn die Taste lokal frei ist).
    pub fn sync_apply_category(&self, name: &str, hotkey: Option<u8>) -> Result<i64> {
        let name = name.trim();
        let free = |k: u8, me: Option<i64>| -> Result<bool> {
            let other: Option<i64> = self
                .conn
                .query_row("SELECT id FROM categories WHERE hotkey = ?1", [k], |r| {
                    r.get(0)
                })
                .optional()?;
            Ok(other.is_none() || other == me)
        };
        match self.category_id(name)? {
            Some(id) => {
                if let Some(k) = hotkey.filter(|k| (1..=9).contains(k)) {
                    if free(k, Some(id))? {
                        self.conn.execute(
                            "UPDATE categories SET hotkey = ?1 WHERE id = ?2",
                            params![k, id],
                        )?;
                    }
                }
                Ok(id)
            }
            None => {
                let k = match hotkey.filter(|k| (1..=9).contains(k)) {
                    Some(k) if free(k, None)? => Some(k),
                    _ => None,
                };
                self.conn.execute(
                    "INSERT INTO categories(name, hotkey) VALUES (?1, ?2)",
                    params![name, k],
                )?;
                Ok(self.conn.last_insert_rowid())
            }
        }
    }

    /// Unterkategorie anlegen bzw. ihre Hauptkategorie setzen.
    pub fn sync_apply_tag(&self, name: &str, parent: Option<&str>) -> Result<i64> {
        let pid = match parent {
            Some(p) => Some(match self.category_id(p)? {
                Some(id) => id,
                None => self.sync_apply_category(p, None)?,
            }),
            None => None,
        };
        let id = match self.tag_by_name(name)? {
            Some(t) => {
                if t.parent != pid {
                    self.conn.execute(
                        "UPDATE tags SET parent_id = ?1 WHERE id = ?2",
                        params![pid, t.id],
                    )?;
                }
                t.id
            }
            None => {
                self.conn.execute(
                    "INSERT INTO tags(name, parent_id) VALUES (?1, ?2)",
                    params![name.trim(), pid],
                )?;
                self.conn.last_insert_rowid()
            }
        };
        if let Some(p) = pid {
            // Wie in der App: Fotos der Unterkategorie gehören auch zur Hauptkategorie
            self.conn.execute(
                "INSERT OR IGNORE INTO photo_categories(photo_id, category_id)
                 SELECT photo_id, ?1 FROM photo_tags WHERE tag_id = ?2",
                params![p, id],
            )?;
        }
        Ok(id)
    }

    /// Gespeicherten Ort anlegen bzw. verschieben (seine Fotos wandern mit).
    pub fn sync_apply_place(&self, name: &str, lat: f64, lon: f64) -> Result<i64> {
        let id: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM places WHERE name = ?1 COLLATE NOCASE",
                [name.trim()],
                |r| r.get(0),
            )
            .optional()?;
        match id {
            Some(id) => {
                self.conn.execute(
                    "UPDATE places SET lat = ?1, lon = ?2 WHERE id = ?3",
                    params![lat, lon, id],
                )?;
                self.conn.execute(
                    "UPDATE photos SET gps_lat = ?1, gps_lon = ?2 WHERE place_id = ?3",
                    params![lat, lon, id],
                )?;
                Ok(id)
            }
            None => {
                self.conn.execute(
                    "INSERT INTO places(name, lat, lon) VALUES (?1, ?2, ?3)",
                    params![name.trim(), lat, lon],
                )?;
                Ok(self.conn.last_insert_rowid())
            }
        }
    }

    /// Setzt die Zuordnungen von Fotos genau auf `m`.
    pub fn sync_apply_photo(&self, ids: &[i64], m: &SyncPhoto) -> Result<()> {
        let mut cats = Vec::with_capacity(m.categories.len());
        for c in &m.categories {
            cats.push(match self.category_id(c)? {
                Some(id) => id,
                None => self.sync_apply_category(c, None)?,
            });
        }
        let mut tags = Vec::with_capacity(m.tags.len());
        for t in &m.tags {
            tags.push(match self.tag_by_name(t)? {
                Some(t) => t.id,
                None => self.sync_apply_tag(t, None)?,
            });
        }
        let place = match &m.place {
            Some(n) => {
                let found: Option<(i64, f64, f64)> = self
                    .conn
                    .query_row(
                        "SELECT id, lat, lon FROM places WHERE name = ?1 COLLATE NOCASE",
                        [n.trim()],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                match (found, m.pos) {
                    (Some(f), _) => Some(f),
                    (None, Some((lat, lon))) => {
                        Some((self.sync_apply_place(n, lat, lon)?, lat, lon))
                    }
                    (None, None) => None,
                }
            }
            None => None,
        };
        for &id in ids {
            self.conn
                .execute("DELETE FROM photo_categories WHERE photo_id = ?1", [id])?;
            self.conn
                .execute("DELETE FROM photo_tags WHERE photo_id = ?1", [id])?;
            for c in &cats {
                self.conn.execute(
                    "INSERT OR IGNORE INTO photo_categories(photo_id, category_id) VALUES (?1, ?2)",
                    params![id, c],
                )?;
            }
            for t in &tags {
                self.conn.execute(
                    "INSERT OR IGNORE INTO photo_tags(photo_id, tag_id) VALUES (?1, ?2)",
                    params![id, t],
                )?;
            }
            self.conn.execute(
                "UPDATE photos SET rating = ?1, label = ?2 WHERE id = ?3",
                params![m.rating, m.label, id],
            )?;
            match (place, m.pos) {
                (Some((pid, lat, lon)), _) => self.conn.execute(
                    "UPDATE photos SET place_id = ?1, gps_lat = ?2, gps_lon = ?3, gps_manual = 1
                     WHERE id = ?4",
                    params![pid, lat, lon, id],
                )?,
                (None, Some((lat, lon))) => self.conn.execute(
                    "UPDATE photos SET place_id = NULL, gps_lat = ?1, gps_lon = ?2, gps_manual = 1
                     WHERE id = ?3",
                    params![lat, lon, id],
                )?,
                // Kein manueller Ort mehr: EXIF-Position beim nächsten Scan neu lesen
                (None, None) => self.conn.execute(
                    "UPDATE photos SET place_id = NULL, gps_lat = NULL, gps_lon = NULL,
                            gps_manual = 0, meta_version = 0
                     WHERE id = ?1 AND gps_manual = 1",
                    [id],
                )?,
            };
        }
        Ok(())
    }

    // ------------------------------------------------------------ Kategorien

    pub fn categories(&self) -> Result<Vec<Category>> {
        let mut st = self.conn.prepare(
            "SELECT c.id, c.name, c.hotkey,
                    (SELECT COUNT(*) FROM photo_categories pc WHERE pc.category_id = c.id)
             FROM categories c
             ORDER BY c.hotkey IS NULL, c.hotkey, c.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Category {
                id: r.get(0)?,
                name: r.get(1)?,
                hotkey: r.get(2)?,
                count: r.get::<_, i64>(3)? as u64,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn category_by_name(&self, name: &str) -> Result<Option<Category>> {
        Ok(self
            .categories()?
            .into_iter()
            .find(|c| c.name.eq_ignore_ascii_case(name.trim())))
    }

    /// Legt eine Kategorie an und vergibt automatisch die nächste freie Taste 1–9.
    pub fn create_category(&self, name: &str) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Der Kategoriename darf nicht leer sein");
        }
        if self.category_by_name(name)?.is_some() {
            bail!("Kategorie „{name}“ existiert bereits");
        }
        let used: Vec<u8> = self.categories()?.iter().filter_map(|c| c.hotkey).collect();
        let hotkey = (1u8..=9).find(|k| !used.contains(k));
        self.conn.execute(
            "INSERT INTO categories(name, hotkey) VALUES (?1, ?2)",
            params![name, hotkey],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_category(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Der Kategoriename darf nicht leer sein");
        }
        if let Some(other) = self.category_by_name(name)? {
            if other.id != id {
                bail!("Kategorie „{name}“ existiert bereits");
            }
        }
        self.conn.execute(
            "UPDATE categories SET name = ?1 WHERE id = ?2",
            params![name, id],
        )?;
        Ok(())
    }

    /// Löscht eine Hauptkategorie samt ihren Unterkategorien (die Fotos bleiben).
    pub fn delete_category(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM tags WHERE parent_id = ?1", [id])?;
        self.conn
            .execute("DELETE FROM categories WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Setzt das Tastenkürzel; eine andere Kategorie mit derselben Taste verliert es.
    pub fn set_hotkey(&mut self, id: i64, hotkey: Option<u8>) -> Result<()> {
        let tx = self.conn.transaction()?;
        if let Some(k) = hotkey {
            tx.execute("UPDATE categories SET hotkey = NULL WHERE hotkey = ?1", [k])?;
        }
        tx.execute(
            "UPDATE categories SET hotkey = ?1 WHERE id = ?2",
            params![hotkey, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn count_links(
        tx: &rusqlite::Transaction,
        table: &str,
        col: &str,
        id: i64,
        photos: &[i64],
    ) -> Result<usize> {
        let mut have = 0usize;
        for chunk in photos.chunks(CHUNK) {
            let mut args: Vec<Value> = vec![Value::Integer(id)];
            args.extend(chunk.iter().map(|i| Value::Integer(*i)));
            have += tx.query_row(
                &format!(
                    "SELECT COUNT(*) FROM {table} WHERE {col} = ? AND photo_id IN ({})",
                    placeholders(chunk.len())
                ),
                params_from_iter(args.iter()),
                |r| r.get::<_, i64>(0),
            )? as usize;
        }
        Ok(have)
    }

    fn set_links(
        tx: &rusqlite::Transaction,
        table: &str,
        col: &str,
        id: i64,
        photos: &[i64],
        add: bool,
    ) -> Result<()> {
        let sql = if add {
            format!("INSERT OR IGNORE INTO {table}(photo_id, {col}) VALUES (?1, ?2)")
        } else {
            format!("DELETE FROM {table} WHERE photo_id = ?1 AND {col} = ?2")
        };
        let mut st = tx.prepare_cached(&sql)?;
        for p in photos {
            st.execute(params![p, id])?;
        }
        Ok(())
    }

    /// Schaltet eine Kategorie für eine Menge Fotos um: Haben alle sie bereits,
    /// wird sie entfernt, sonst allen zugewiesen. Gibt `true` zurück, wenn zugewiesen wurde.
    pub fn toggle_category(&mut self, photo_ids: &[i64], category_id: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let have = Self::count_links(
            &tx,
            "photo_categories",
            "category_id",
            category_id,
            photo_ids,
        )?;
        let add = have < photo_ids.len();
        Self::set_links(
            &tx,
            "photo_categories",
            "category_id",
            category_id,
            photo_ids,
            add,
        )?;
        if !add {
            // Ohne Hauptkategorie auch keine ihrer Unterkategorien
            Self::remove_subcategories(&tx, photo_ids, Some(category_id))?;
        }
        tx.commit()?;
        Ok(add)
    }

    /// Entfernt Unterkategorien von Fotos: die einer Hauptkategorie bzw. (None) alle mit Hauptkategorie.
    fn remove_subcategories(
        tx: &rusqlite::Transaction,
        photo_ids: &[i64],
        parent: Option<i64>,
    ) -> Result<()> {
        for chunk in photo_ids.chunks(CHUNK) {
            let mut args: Vec<Value> = chunk.iter().map(|i| Value::Integer(*i)).collect();
            let cond = match parent {
                Some(p) => {
                    args.push(Value::Integer(p));
                    "parent_id = ?"
                }
                None => "parent_id IS NOT NULL",
            };
            tx.execute(
                &format!(
                    "DELETE FROM photo_tags WHERE photo_id IN ({}) AND tag_id IN (SELECT id FROM tags WHERE {cond})",
                    placeholders(chunk.len())
                ),
                params_from_iter(args.iter()),
            )?;
        }
        Ok(())
    }

    /// Entfernt alle Kategorien (und damit deren Unterkategorien) von den Fotos.
    pub fn clear_categories(&mut self, photo_ids: &[i64]) -> Result<()> {
        let tx = self.conn.transaction()?;
        Self::remove_subcategories(&tx, photo_ids, None)?;
        for chunk in photo_ids.chunks(CHUNK) {
            tx.execute(
                &format!(
                    "DELETE FROM photo_categories WHERE photo_id IN ({})",
                    placeholders(chunk.len())
                ),
                params_from_iter(chunk.iter()),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn category(&self, id: i64) -> Result<Option<Category>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, hotkey FROM categories WHERE id = ?1",
                [id],
                |r| {
                    Ok(Category {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        hotkey: r.get(2)?,
                        count: 0,
                    })
                },
            )
            .optional()?)
    }

    // ------------------------------------------------------------------ Tags

    pub fn tags(&self) -> Result<Vec<Tag>> {
        let mut st = self.conn.prepare(
            "SELECT t.id, t.name,
                    (SELECT COUNT(*) FROM photo_tags pt WHERE pt.tag_id = t.id), t.parent_id
             FROM tags t ORDER BY t.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Tag {
                id: r.get(0)?,
                name: r.get(1)?,
                count: r.get::<_, i64>(2)? as u64,
                parent: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn tag(&self, id: i64) -> Result<Option<Tag>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, parent_id FROM tags WHERE id = ?1",
                [id],
                |r| {
                    Ok(Tag {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        count: 0,
                        parent: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn tag_by_name(&self, name: &str) -> Result<Option<Tag>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, parent_id FROM tags WHERE name = ?1 COLLATE NOCASE",
                [name.trim()],
                |r| {
                    Ok(Tag {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        count: 0,
                        parent: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Liefert die ID eines Tags und legt ihn bei Bedarf an.
    pub fn get_or_create_tag(&self, name: &str) -> Result<i64> {
        let name = name.trim().trim_start_matches('#').trim();
        if name.is_empty() {
            bail!("Der Tag darf nicht leer sein");
        }
        if let Some(t) = self.tag_by_name(name)? {
            return Ok(t.id);
        }
        self.conn
            .execute("INSERT INTO tags(name) VALUES (?1)", [name])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_tag(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim().trim_start_matches('#').trim();
        if name.is_empty() {
            bail!("Der Tag darf nicht leer sein");
        }
        if let Some(other) = self.tag_by_name(name)? {
            if other.id != id {
                bail!("Tag „{name}“ existiert bereits");
            }
        }
        self.conn
            .execute("UPDATE tags SET name = ?1 WHERE id = ?2", params![name, id])?;
        Ok(())
    }

    pub fn delete_tag(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM tags WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Weist eine Unterkategorie zu (`add = true`) oder entfernt sie.
    /// Beim Zuweisen kommt die Hauptkategorie automatisch mit.
    pub fn set_tag(&mut self, photo_ids: &[i64], tag_id: i64, add: bool) -> Result<()> {
        let parent: Option<i64> = self
            .conn
            .query_row("SELECT parent_id FROM tags WHERE id = ?1", [tag_id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten();
        let tx = self.conn.transaction()?;
        Self::set_links(&tx, "photo_tags", "tag_id", tag_id, photo_ids, add)?;
        if let (true, Some(p)) = (add, parent) {
            Self::set_links(&tx, "photo_categories", "category_id", p, photo_ids, true)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Legt eine Unterkategorie unter `parent` an. Gibt es den Namen schon ohne
    /// Hauptkategorie, wird er dieser zugeordnet.
    pub fn create_subcategory(&mut self, parent: i64, name: &str) -> Result<i64> {
        let name = name.trim().trim_start_matches('#').trim();
        if name.is_empty() {
            bail!("Der Name darf nicht leer sein");
        }
        if let Some(t) = self.tag_by_name(name)? {
            match t.parent {
                None => {
                    self.set_tag_parent(t.id, Some(parent))?;
                    return Ok(t.id);
                }
                Some(p) if p == parent => bail!("Unterkategorie „{name}“ gibt es hier bereits"),
                Some(p) => {
                    let pn = self.category(p)?.map(|c| c.name).unwrap_or_default();
                    bail!("„{name}“ ist bereits Unterkategorie von „{pn}“ – Namen müssen eindeutig sein")
                }
            }
        }
        self.conn.execute(
            "INSERT INTO tags(name, parent_id) VALUES (?1, ?2)",
            params![name, parent],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Teilt „Haupt/Unter“ (oder „Haupt › Unter“) auf. Bevorzugt wird der erste
    /// Schrägstrich, vor dem eine vorhandene Hauptkategorie steht – so bleibt
    /// „Tiere/Katze/n“ als „Tiere › Katze/n“ erhalten. Sonst zählt der erste.
    fn split_sub_path(&self, input: &str) -> Result<Option<(String, String)>> {
        let s = input.replace('›', "/");
        let mut first = None;
        for (i, _) in s.match_indices('/') {
            let (p, sub) = (s[..i].trim(), s[i + 1..].trim());
            if p.is_empty() || sub.is_empty() {
                continue;
            }
            if self.category_by_name(p)?.is_some() {
                return Ok(Some((p.to_string(), sub.to_string())));
            }
            first.get_or_insert((p.to_string(), sub.to_string()));
        }
        Ok(first)
    }

    /// Wandelt eine Eingabe wie „Katze“ oder „Tiere/Katze“ in eine Unterkategorie um
    /// und legt fehlende Einträge an. Ein vorhandener Name gewinnt immer – auch wenn
    /// er selbst einen Schrägstrich enthält („Katze/n“).
    pub fn resolve_subcategory(&mut self, input: &str) -> Result<ResolvedSub> {
        let name = input.trim().trim_start_matches('#').trim();
        if name.is_empty() {
            bail!("Der Name darf nicht leer sein");
        }
        if let Some(t) = self.tag_by_name(name)? {
            return Ok(ResolvedSub {
                id: t.id,
                parent: t.parent,
                created: false,
            });
        }
        let Some((p, sub)) = self.split_sub_path(name)? else {
            let id = self.get_or_create_tag(name)?;
            return Ok(ResolvedSub {
                id,
                parent: None,
                created: true,
            });
        };
        let existing_parent = self.category_by_name(&p)?.map(|c| c.id);
        if let Some(t) = self.tag_by_name(&sub)? {
            match (t.parent, existing_parent) {
                (Some(a), Some(b)) if a == b => {
                    return Ok(ResolvedSub {
                        id: t.id,
                        parent: t.parent,
                        created: false,
                    })
                }
                (Some(a), _) => {
                    // Prüfen, bevor eine neue Hauptkategorie angelegt wird
                    let pn = self.category(a)?.map(|c| c.name).unwrap_or_default();
                    bail!("„{sub}“ ist bereits Unterkategorie von „{pn}“ – Namen müssen eindeutig sein")
                }
                (None, _) => {}
            }
        }
        let pid = match existing_parent {
            Some(id) => id,
            None => self.create_category(&p)?,
        };
        let id = self.create_subcategory(pid, &sub)?;
        Ok(ResolvedSub {
            id,
            parent: Some(pid),
            created: true,
        })
    }

    /// Ordnet eine Unterkategorie einer (anderen) Hauptkategorie zu. Fotos mit der
    /// Unterkategorie erhalten die neue Hauptkategorie automatisch.
    pub fn set_tag_parent(&mut self, tag_id: i64, parent: Option<i64>) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE tags SET parent_id = ?1 WHERE id = ?2",
            params![parent, tag_id],
        )?;
        if let Some(p) = parent {
            tx.execute(
                "INSERT OR IGNORE INTO photo_categories(photo_id, category_id)
                 SELECT photo_id, ?1 FROM photo_tags WHERE tag_id = ?2",
                params![p, tag_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Entfernt Tags, die keinem Foto mehr zugeordnet sind. Gibt die Anzahl zurück.
    pub fn prune_unused_tags(&self) -> Result<usize> {
        Ok(self.conn.execute(
            // Unterkategorien mit Hauptkategorie sind Struktur und bleiben auch leer
            "DELETE FROM tags WHERE parent_id IS NULL \
             AND id NOT IN (SELECT DISTINCT tag_id FROM photo_tags)",
            [],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(path: &str, date: &str, camera: &str, lens: Option<&str>) -> NewPhoto {
        let p = Path::new(path);
        NewPhoto {
            path: path.into(),
            dir: p.parent().unwrap().to_string_lossy().into(),
            name: p.file_name().unwrap().to_string_lossy().into(),
            size: 100,
            mtime: 1,
            date: date.into(),
            date_exif: true,
            camera: Some(camera.into()),
            lens: lens.map(Into::into),
            width: Some(10),
            height: Some(10),
            orientation: 1,
            gps: None,
        }
    }

    fn setup() -> (Db, i64) {
        let mut db = Db::open_in_memory().unwrap();
        let root = db.add_root(Path::new("/fotos")).unwrap();
        db.upsert_photos(
            root,
            &[
                photo(
                    "/fotos/a.jpg",
                    "2020-01-01 10:00:00",
                    "Canon EOS R6",
                    Some("RF 24-105mm F4 L"),
                ),
                photo(
                    "/fotos/b.jpg",
                    "2021-06-01 10:00:00",
                    "ILCE-7M3",
                    Some("FE 50mm F1.8"),
                ),
                photo(
                    "/fotos/urlaub/c.jpg",
                    "2021-07-01 10:00:00",
                    "iPhone 13",
                    None,
                ),
            ],
        )
        .unwrap();
        (db, root)
    }

    fn q(db: &Db, query: &str) -> usize {
        db.query_ids(&Filter {
            query: query.into(),
            ..Default::default()
        })
        .unwrap()
        .len()
    }

    #[test]
    fn filter_and_categories() {
        let (mut db, root) = setup();
        let all = db.query_ids(&Filter::default()).unwrap();
        assert_eq!(all.len(), 3);

        let y2021 = db
            .query_ids(&Filter {
                year: Some(2021),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(y2021.len(), 2);
        assert_eq!(q(&db, "URLAUB"), 1);

        let cat = db.create_category("Urlaub").unwrap();
        assert_eq!(db.categories().unwrap()[0].hotkey, Some(1));
        assert!(db.create_category("urlaub").is_err());

        assert!(db.toggle_category(&all[..2], cat).unwrap());
        let in_cat = db
            .query_ids(&Filter {
                category: CategoryFilter::Category(cat),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(in_cat.len(), 2);
        let uncategorized = db
            .query_ids(&Filter {
                category: CategoryFilter::Uncategorized,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(uncategorized.len(), 1);

        // Teilweise zugewiesen -> allen zuweisen; danach alle -> entfernen
        assert!(db.toggle_category(&all, cat).unwrap());
        assert!(!db.toggle_category(&all, cat).unwrap());
        assert_eq!(db.categories().unwrap()[0].count, 0);

        db.toggle_category(&all, cat).unwrap();
        let photos = db.get_photos(&all).unwrap();
        assert!(photos.iter().all(|p| p.categories == vec![cat]));
        assert_eq!(db.stats().unwrap().uncategorized, 0);

        // Ohne Ort: Filter, Zähler und Such-Syntax
        db.set_location(&all[..1], 48.1, 11.6).unwrap();
        assert_eq!(db.stats().unwrap().no_location, 2);
        let no_loc = db
            .query_ids(&Filter {
                no_location: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(no_loc.len(), 2);
        assert!(!no_loc.contains(&all[0]));
        assert_eq!(q(&db, "ort:keiner"), 2);
        assert_eq!(q(&db, "-ort:keiner"), 1);
        assert_eq!(q(&db, "standort:ohne"), 2);

        // Ordner entfernen löscht Fotos + Zuordnungen
        db.remove_root(root).unwrap();
        assert_eq!(db.stats().unwrap().photos, 0);
        assert_eq!(db.categories().unwrap()[0].count, 0);
    }

    #[test]
    fn tags_and_search() {
        let (mut db, _) = setup();
        let all = db.query_ids(&Filter::default()).unwrap();
        let natur = db.get_or_create_tag("#Natur").unwrap();
        assert_eq!(db.get_or_create_tag("natur").unwrap(), natur);
        db.set_tag(&all[..2], natur, true).unwrap();
        let berge = db.get_or_create_tag("Berge").unwrap();
        db.set_tag(&all[..1], berge, true).unwrap();
        let cat = db.create_category("Best of").unwrap();
        db.toggle_category(&all[1..], cat).unwrap();

        assert_eq!(
            db.query_ids(&Filter {
                tag: Some(natur),
                ..Default::default()
            })
            .unwrap()
            .len(),
            2
        );
        assert_eq!(db.get_photos(&all[..1]).unwrap()[0].tags.len(), 2);
        assert_eq!(
            db.tags()
                .unwrap()
                .iter()
                .find(|t| t.id == natur)
                .unwrap()
                .count,
            2
        );

        // Bereichs-Suche
        assert_eq!(q(&db, "kamera:canon"), 1);
        assert_eq!(q(&db, "kamera:ilce"), 1);
        assert_eq!(q(&db, "objektiv:50mm"), 1);
        assert_eq!(q(&db, r#"objektiv:"24-105mm F4""#), 1);
        assert_eq!(q(&db, "name:c.jpg"), 1);
        assert_eq!(q(&db, "kategorie:best"), 2);
        assert_eq!(q(&db, "#natur"), 2);
        assert_eq!(q(&db, "#natur -tag:berge"), 1);
        assert_eq!(q(&db, "-objektiv:fe"), 2); // inkl. Foto ohne Objektiv
                                               // Freitext in "Alles": Kamera, Objektiv, Kategorie, Tag, Pfad
        assert_eq!(q(&db, "iphone"), 1);
        assert_eq!(q(&db, "berge"), 1);
        assert_eq!(q(&db, "best"), 2);
        // Freitext mit anderem Standardbereich
        let only_names = db
            .query_ids(&Filter {
                query: "iphone".into(),
                scope: SearchScope::Name,
                ..Default::default()
            })
            .unwrap();
        assert!(only_names.is_empty());

        assert_eq!(db.facet_values(Facet::Lens).unwrap().len(), 2);
        assert_eq!(db.facet_values(Facet::Camera).unwrap().len(), 3);

        db.set_tag(&all[..1], berge, false).unwrap();
        assert_eq!(db.prune_unused_tags().unwrap(), 1);
        db.rename_tag(natur, "Landschaft").unwrap();
        assert_eq!(q(&db, "tag:landschaft"), 2);
        db.delete_tag(natur).unwrap();
        assert_eq!(q(&db, "tag:landschaft"), 0);
    }

    #[test]
    fn geo_filter() {
        let (mut db, root) = setup();
        let mut p = photo("/fotos/berlin.jpg", "2022-01-01 10:00:00", "X", None);
        p.gps = Some((52.52, 13.405));
        let mut q2 = photo("/fotos/sydney.jpg", "2022-01-02 10:00:00", "X", None);
        q2.gps = Some((-33.86, 151.21));
        db.upsert_photos(root, &[p, q2]).unwrap();
        let all = db.geo_points(&Filter::default()).unwrap();
        assert_eq!(all.len(), 2);
        let europe = Filter {
            geo: Some([35.0, -10.0, 70.0, 40.0]),
            ..Default::default()
        };
        assert_eq!(db.query_ids(&europe).unwrap().len(), 1);
        assert_eq!(db.geo_points(&europe).unwrap().len(), 1);
        let ids = db
            .query_ids(&Filter {
                query: "name:berlin".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(db.get_photos(&ids).unwrap()[0].gps, Some((52.52, 13.405)));
    }

    #[test]
    fn date_search() {
        let (db, _) = setup(); // 2020-01-01, 2021-06-01, 2021-07-01
        assert_eq!(q(&db, "01.06.2021"), 1);
        assert_eq!(q(&db, "2021-07-01"), 1);
        assert_eq!(q(&db, "02.06.2021"), 0);
        assert_eq!(q(&db, "06.2021"), 1);
        assert_eq!(q(&db, "datum:2021"), 2);
        assert_eq!(q(&db, "01.01.2020..30.06.2021"), 2);
        assert_eq!(q(&db, "-datum:2021"), 1);
        assert_eq!(q(&db, "datum:quatsch"), 0);
        // Bloße Jahreszahl bleibt Textsuche (könnte Teil eines Ordnernamens sein)
        assert_eq!(q(&db, "2021"), 0);
        let days = db.day_counts().unwrap();
        assert_eq!(
            days,
            vec![
                ("2020-01-01".into(), 1),
                ("2021-06-01".into(), 1),
                ("2021-07-01".into(), 1)
            ]
        );
    }

    #[test]
    fn ratings_labels_stats() {
        let (mut db, _) = setup();
        let all = db.query_ids(&Filter::default()).unwrap();
        db.set_rating(&all[..2], 4).unwrap();
        db.set_rating(&all[2..], 2).unwrap();
        db.set_label(&all[..1], 1).unwrap();
        assert_eq!(q(&db, "sterne:3"), 2);
        assert_eq!(q(&db, "sterne:=2"), 1);
        assert_eq!(q(&db, "sterne:****"), 2);
        assert_eq!(q(&db, "sterne:0"), 0);
        assert_eq!(q(&db, "farbe:rot"), 1);
        assert_eq!(q(&db, "farbe:keine"), 2);
        assert_eq!(q(&db, "-farbe:rot sterne:4"), 1);
        assert_eq!(label_from_str("Grün"), Some(3));
        assert_eq!(label_from_str("blue"), Some(4));
        assert_eq!(db.get_photos(&all[..1]).unwrap()[0].rating, 4);
        let s = db.detailed_stats().unwrap();
        assert_eq!(s.photos, 3);
        assert_eq!(s.rating_counts[4], 2);
        assert_eq!(s.label_counts[1], 1);
        assert_eq!(s.extensions[0].0, "jpg");
        assert_eq!(s.months[5] + s.months[6] + s.months[0], 3);
    }

    #[test]
    fn shapes() {
        assert_eq!(Shape::of(Some(6000), Some(4000), 1), Some(Shape::Landscape));
        // Hochkant fotografiert: Sensor quer, EXIF dreht um 90°
        assert_eq!(Shape::of(Some(6000), Some(4000), 6), Some(Shape::Portrait));
        assert_eq!(Shape::of(Some(3000), Some(4000), 1), Some(Shape::Portrait));
        assert_eq!(Shape::of(Some(1000), Some(1020), 1), Some(Shape::Square));
        assert_eq!(Shape::of(None, Some(10), 1), None);
        assert_eq!(Shape::parse("Hochkant"), Some(Shape::Portrait));
        assert_eq!(Shape::parse("quer"), Some(Shape::Landscape));
        assert_eq!(Shape::parse("xyz"), None);

        let mut db = Db::open_in_memory().unwrap();
        let root = db.add_root(Path::new("/f")).unwrap();
        let mut a = photo("/f/quer.jpg", "2020-01-01 10:00:00", "X", None);
        (a.width, a.height) = (Some(6000), Some(4000));
        let mut b = photo("/f/hoch.jpg", "2020-01-01 10:00:00", "X", None);
        (b.width, b.height, b.orientation) = (Some(6000), Some(4000), 8);
        let c = photo("/f/quadrat.jpg", "2020-01-01 10:00:00", "X", None); // 10×10
        let mut d = photo("/f/unbekannt.jpg", "2020-01-01 10:00:00", "X", None);
        (d.width, d.height) = (None, None);
        db.upsert_photos(root, &[a, b, c, d]).unwrap();
        assert_eq!(db.shape_counts().unwrap(), [1, 1, 1]);
        assert_eq!(q(&db, "format:quer"), 1);
        assert_eq!(q(&db, "format:hochformat"), 1);
        assert_eq!(q(&db, "format:quadrat"), 1);
        assert_eq!(q(&db, "-format:quer"), 2); // ohne Maße zählt nirgends mit
    }

    #[test]
    fn coords() {
        assert_eq!(parse_coords("50.3356, 6.9475"), Some((50.3356, 6.9475)));
        assert_eq!(parse_coords("50,3356 6,9475"), Some((50.3356, 6.9475)));
        assert_eq!(parse_coords("50.3356; 6.9475"), Some((50.3356, 6.9475)));
        assert_eq!(parse_coords("33.86° S, 151.21° E"), Some((-33.86, 151.21)));
        assert_eq!(parse_coords("40.7 N 74.0 W"), Some((40.7, -74.0)));
        assert_eq!(parse_coords("95, 10"), None);
        assert_eq!(parse_coords("Nürburgring"), None);
    }

    #[test]
    fn places_and_manual_location() {
        let (mut db, root) = setup();
        let all = db.query_ids(&Filter::default()).unwrap();
        let ring = db.create_place("Nürburgring", 50.3356, 6.9475).unwrap();
        assert!(db.create_place("nürburgring", 1.0, 1.0).is_err());
        db.assign_place(&all[..2], ring).unwrap();
        assert_eq!(db.places().unwrap()[0].count, 2);
        assert_eq!(q(&db, "ort:nürburg"), 2);
        assert_eq!(q(&db, "nürburg"), 2); // auch in „Alles“
        let p = db.get_photos(&all[..1]).unwrap().remove(0);
        assert_eq!(
            (p.place, p.gps, p.gps_manual),
            (Some(ring), Some((50.3356, 6.9475)), true)
        );
        assert_eq!(db.geo_points(&Filter::default()).unwrap().len(), 2);

        // Erneuter Scan überschreibt die manuelle Position nicht
        let mut again = photo("/fotos/a.jpg", "2020-01-01 10:00:00", "Canon EOS R6", None);
        again.gps = Some((1.0, 2.0));
        db.upsert_photos(root, &[again]).unwrap();
        let a = db
            .query_ids(&Filter {
                query: "name:a.jpg".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(db.get_photos(&a).unwrap()[0].gps, Some((50.3356, 6.9475)));

        // Ort verschieben: Fotos wandern mit
        db.move_place(ring, 50.0, 7.0).unwrap();
        assert_eq!(db.get_photos(&a).unwrap()[0].gps, Some((50.0, 7.0)));

        // Freie Koordinaten ohne Ort
        db.set_location(&all[2..], 48.1, 11.5).unwrap();
        let c = db.get_photos(&all[2..]).unwrap().remove(0);
        assert_eq!((c.place, c.gps), (None, Some((48.1, 11.5))));

        // Entfernen: Position weg, nächster Scan liest EXIF neu
        db.clear_location(&all).unwrap();
        assert!(db.geo_points(&Filter::default()).unwrap().is_empty());
        assert!(db
            .load_index(root)
            .unwrap()
            .values()
            .all(|e| e.meta_version == 0));
        db.restore_gps(&[(all[0], Some((1.0, 2.0)))]).unwrap();
        assert_eq!(db.geo_points(&Filter::default()).unwrap().len(), 1);

        // Ort löschen: Zuordnung weg, Fotos bleiben
        db.assign_place(&all[..1], ring).unwrap();
        db.delete_place(ring).unwrap();
        let p = db.get_photos(&all[..1]).unwrap().remove(0);
        assert_eq!((p.place, p.gps_manual), (None, true));
    }

    #[test]
    fn subcategories() {
        let (mut db, _) = setup();
        let all = db.query_ids(&Filter::default()).unwrap();
        let tiere = db.create_category("Tiere").unwrap();
        let katze = db.create_subcategory(tiere, "Katze").unwrap();
        let hund = db.create_subcategory(tiere, "Hund").unwrap();
        assert!(db.create_subcategory(tiere, "katze").is_err());
        assert_eq!(db.tag(katze).unwrap().unwrap().parent, Some(tiere));

        // Unterkategorie zuweisen -> Hauptkategorie kommt mit
        db.set_tag(&all[..2], katze, true).unwrap();
        db.set_tag(&all[2..], hund, true).unwrap();
        let in_tiere = db
            .query_ids(&Filter {
                category: CategoryFilter::Category(tiere),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(in_tiere.len(), 3);
        assert_eq!(q(&db, "kategorie:katze"), 2);
        assert_eq!(q(&db, "kategorie:tiere"), 3);

        // Ausschließen: Hauptkategorie samt Unterkategorien bzw. einzelne Unterkategorie
        let n = all.len();
        let count = |f: Filter| db.query_ids(&f).unwrap().len();
        assert_eq!(
            count(Filter {
                exclude_categories: vec![tiere],
                ..Default::default()
            }),
            n - 3
        );
        assert_eq!(
            count(Filter {
                exclude_tags: vec![katze],
                ..Default::default()
            }),
            n - 2
        );
        assert_eq!(q(&db, "-kategorie:katze"), n - 2);
        assert_eq!(q(&db, "-kategorie:tiere"), n - 3);
        // Nur Unterkategorie (ohne Hauptkategorie) zugeordnet: trotzdem ausgeschlossen
        db.conn
            .execute("DELETE FROM photo_categories WHERE photo_id = ?", [all[0]])
            .unwrap();
        assert_eq!(q(&db, "-kategorie:tiere"), n - 3);
        assert_eq!(
            count(Filter {
                exclude_categories: vec![tiere],
                ..Default::default()
            }),
            n - 3
        );
        db.toggle_category(&all[..1], tiere).unwrap();

        // Hauptkategorie entfernen -> Unterkategorien gehen mit
        assert!(!db.toggle_category(&all, tiere).unwrap()); // alle haben sie -> entfernen
        assert_eq!(q(&db, "tag:katze"), 0);
        assert_eq!(q(&db, "tag:hund"), 0);

        // Vorhandener Tag ohne Hauptkategorie wird beim Anlegen übernommen
        let alt = db.get_or_create_tag("Vogel").unwrap();
        db.set_tag(&all[..1], alt, true).unwrap();
        assert_eq!(db.create_subcategory(tiere, "vogel").unwrap(), alt);
        let p = db.get_photos(&all[..1]).unwrap().remove(0);
        assert!(p.categories.contains(&tiere), "Hauptkategorie nachgetragen");

        // Namen mit Schrägstrich: vorhandener Name gewinnt, keine neue Hauptkategorie
        let katzen = db.create_subcategory(tiere, "Katze/n").unwrap();
        let n_cats = db.categories().unwrap().len();
        let r = db.resolve_subcategory("Katze/n").unwrap();
        assert_eq!((r.id, r.created), (katzen, false));
        assert_eq!(db.resolve_subcategory("tiere/katze/n").unwrap().id, katzen);
        assert_eq!(
            db.resolve_subcategory("Tiere › Katze/n").unwrap().id,
            katzen
        );
        // Neuer Name: Schnitt hinter der vorhandenen Hauptkategorie
        let r = db.resolve_subcategory("Tiere/Maus/Ratte").unwrap();
        assert_eq!(r.parent, Some(tiere));
        assert_eq!(db.tag(r.id).unwrap().unwrap().name, "Maus/Ratte");
        assert_eq!(db.categories().unwrap().len(), n_cats);
        // Unbekannte Hauptkategorie wird angelegt
        let r = db.resolve_subcategory("Urlaub/Strand").unwrap();
        assert!(r.created && r.parent.is_some());
        // Eindeutigkeit wird geprüft, bevor eine Hauptkategorie entsteht
        let n_cats = db.categories().unwrap().len();
        assert!(db.resolve_subcategory("Garten/Katze/n").is_err());
        assert_eq!(db.categories().unwrap().len(), n_cats);
        db.delete_category(r.parent.unwrap()).unwrap();

        // Hauptkategorie löschen -> Unterkategorien weg, Fotos bleiben
        db.delete_category(tiere).unwrap();
        assert!(db.tags().unwrap().is_empty());
        assert_eq!(db.query_ids(&Filter::default()).unwrap().len(), 3);
    }

    #[test]
    fn overlapping_roots_rejected() {
        let (db, root) = setup();
        assert_eq!(db.add_root(Path::new("/fotos/")).unwrap(), root);
        assert!(db.add_root(Path::new("/fotos/urlaub")).is_err());
        assert!(db.add_root(Path::new("/fotos2")).is_ok());
    }

    #[test]
    fn hotkeys_and_settings() {
        let (mut db, _) = setup();
        let a = db.create_category("A").unwrap();
        let b = db.create_category("B").unwrap();
        db.set_hotkey(b, Some(1)).unwrap();
        assert_eq!(db.category(a).unwrap().unwrap().hotkey, None);
        assert_eq!(db.category(b).unwrap().unwrap().hotkey, Some(1));
        assert_eq!(db.setting("theme"), None);
        db.set_setting("theme", "dark").unwrap();
        db.set_setting("theme", "light").unwrap();
        assert_eq!(db.setting("theme").as_deref(), Some("light"));
    }

    #[test]
    fn migrates_old_schema() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE photos (id INTEGER PRIMARY KEY, root_id INTEGER NOT NULL, path TEXT NOT NULL UNIQUE,
             dir TEXT NOT NULL, name TEXT NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL,
             date TEXT NOT NULL, date_exif INTEGER NOT NULL DEFAULT 0, camera TEXT, width INTEGER,
             height INTEGER, orientation INTEGER NOT NULL DEFAULT 1);
             INSERT INTO photos(root_id, path, dir, name, size, mtime, date) VALUES (1, '/x/a.jpg', '/x', 'a.jpg', 1, 1, '2020');",
        )
        .unwrap();
        let db = Db::init(conn).unwrap();
        assert_eq!(db.stats().unwrap().outdated, 1);
    }
}
