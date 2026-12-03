//! SQLite-Index aller Fotos, Ordner und Kategorien.
//!
//! * WAL-Modus: GUI liest, während Scanner/Export im Hintergrund schreiben.
//! * Alle Massenoperationen laufen in Transaktionen und in Blöcken,
//!   damit auch Millionen von Einträgen zügig verarbeitet werden.

use anyhow::{bail, Context, Result};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS roots (
    id        INTEGER PRIMARY KEY,
    path      TEXT NOT NULL UNIQUE,
    last_scan TEXT
);
CREATE TABLE IF NOT EXISTS photos (
    id          INTEGER PRIMARY KEY,
    root_id     INTEGER NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
    path        TEXT NOT NULL UNIQUE,
    dir         TEXT NOT NULL,
    name        TEXT NOT NULL,
    size        INTEGER NOT NULL,
    mtime       INTEGER NOT NULL,
    date        TEXT NOT NULL,
    date_exif   INTEGER NOT NULL DEFAULT 0,
    camera      TEXT,
    width       INTEGER,
    height      INTEGER,
    orientation INTEGER NOT NULL DEFAULT 1
);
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
"#;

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
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u8,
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
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u8,
    pub categories: Vec<i64>,
}

#[derive(Debug, Clone)]
pub struct Category {
    pub id: i64,
    pub name: String,
    /// Tastenkürzel 1–9
    pub hotkey: Option<u8>,
    pub count: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct IndexEntry {
    pub id: i64,
    pub size: u64,
    pub mtime: i64,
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
    Path,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub category: CategoryFilter,
    pub year: Option<i32>,
    pub root: Option<i64>,
    /// Teilstring im Dateipfad (Groß-/Kleinschreibung egal)
    pub search: String,
    pub sort: SortOrder,
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub photos: u64,
    pub bytes: u64,
    pub uncategorized: u64,
    pub with_exif_date: u64,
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
        Ok(Self { conn })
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

    /// Pfad → (id, Größe, mtime) aller Fotos eines Ordners – Basis für den inkrementellen Scan.
    pub fn load_index(&self, root_id: i64) -> Result<HashMap<String, IndexEntry>> {
        let mut st = self
            .conn
            .prepare("SELECT path, id, size, mtime FROM photos WHERE root_id = ?1")?;
        let mut map = HashMap::new();
        let mut rows = st.query([root_id])?;
        while let Some(r) = rows.next()? {
            map.insert(
                r.get::<_, String>(0)?,
                IndexEntry {
                    id: r.get(1)?,
                    size: r.get::<_, i64>(2)? as u64,
                    mtime: r.get(3)?,
                },
            );
        }
        Ok(map)
    }

    /// Fügt Fotos ein oder aktualisiert sie (Kategorien bleiben erhalten).
    pub fn upsert_photos(&mut self, root_id: i64, photos: &[NewPhoto]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO photos(root_id, path, dir, name, size, mtime, date, date_exif,
                                    camera, width, height, orientation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(path) DO UPDATE SET
                    root_id = excluded.root_id, dir = excluded.dir, name = excluded.name,
                    size = excluded.size, mtime = excluded.mtime, date = excluded.date,
                    date_exif = excluded.date_exif, camera = excluded.camera,
                    width = excluded.width, height = excluded.height,
                    orientation = excluded.orientation",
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
                    p.orientation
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
        let mut sql = String::from("SELECT p.id FROM photos p WHERE 1=1");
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
        if let Some(y) = f.year {
            sql.push_str(" AND p.date >= ? AND p.date < ?");
            args.push(Value::Text(format!("{y:04}")));
            args.push(Value::Text(format!("{:04}", y + 1)));
        }
        if let Some(r) = f.root {
            sql.push_str(" AND p.root_id = ?");
            args.push(Value::Integer(r));
        }
        let search = f.search.trim();
        if !search.is_empty() {
            sql.push_str(" AND p.path LIKE ? ESCAPE '\\'");
            args.push(Value::Text(format!("%{}%", escape_like(search))));
        }
        sql.push_str(match f.sort {
            SortOrder::DateAsc => " ORDER BY p.date, p.id",
            SortOrder::DateDesc => " ORDER BY p.date DESC, p.id DESC",
            SortOrder::Path => " ORDER BY p.path",
        });
        let mut st = self.conn.prepare(&sql)?;
        let ids = st
            .query_map(params_from_iter(args.iter()), |r| r.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        Ok(ids)
    }

    /// Details zu den angegebenen IDs (Reihenfolge nicht garantiert).
    pub fn get_photos(&self, ids: &[i64]) -> Result<Vec<Photo>> {
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(CHUNK) {
            let ph = placeholders(chunk.len());
            let mut st = self.conn.prepare(&format!(
                "SELECT id, root_id, path, dir, name, size, mtime, date, date_exif, camera,
                        width, height, orientation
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
                    categories: Vec::new(),
                })
            })?;
            let start = out.len();
            for r in rows {
                out.push(r?);
            }
            let cats = self.categories_for(chunk)?;
            for p in &mut out[start..] {
                if let Some(c) = cats.get(&p.id) {
                    p.categories = c.clone();
                }
            }
        }
        Ok(out)
    }

    fn categories_for(&self, ids: &[i64]) -> Result<HashMap<i64, Vec<i64>>> {
        let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
        for chunk in ids.chunks(CHUNK) {
            let mut st = self.conn.prepare(&format!(
                "SELECT photo_id, category_id FROM photo_categories WHERE photo_id IN ({})",
                placeholders(chunk.len())
            ))?;
            let mut rows = st.query(params_from_iter(chunk.iter()))?;
            while let Some(r) = rows.next()? {
                map.entry(r.get(0)?).or_default().push(r.get(1)?);
            }
        }
        Ok(map)
    }

    /// Alle Fotos einer Kategorie (für den Export).
    pub fn photos_in_category(&self, category_id: i64) -> Result<Vec<Photo>> {
        let mut st = self
            .conn
            .prepare("SELECT photo_id FROM photo_categories WHERE category_id = ?1")?;
        let ids = st
            .query_map([category_id], |r| r.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        let mut photos = self.get_photos(&ids)?;
        photos.sort_by(|a, b| a.date.cmp(&b.date).then(a.id.cmp(&b.id)));
        Ok(photos)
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

    pub fn stats(&self) -> Result<Stats> {
        let (photos, bytes, with_exif_date): (i64, i64, i64) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size), 0), COALESCE(SUM(date_exif), 0) FROM photos",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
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
            with_exif_date: with_exif_date as u64,
        })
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

    pub fn delete_category(&self, id: i64) -> Result<()> {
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

    /// Schaltet eine Kategorie für eine Menge Fotos um: Haben alle sie bereits,
    /// wird sie entfernt, sonst allen zugewiesen. Gibt `true` zurück, wenn zugewiesen wurde.
    pub fn toggle_category(&mut self, photo_ids: &[i64], category_id: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let mut have = 0usize;
        for chunk in photo_ids.chunks(CHUNK) {
            let mut args: Vec<Value> = vec![Value::Integer(category_id)];
            args.extend(chunk.iter().map(|i| Value::Integer(*i)));
            have += tx.query_row(
                &format!(
                    "SELECT COUNT(*) FROM photo_categories WHERE category_id = ? AND photo_id IN ({})",
                    placeholders(chunk.len())
                ),
                params_from_iter(args.iter()),
                |r| r.get::<_, i64>(0),
            )? as usize;
        }
        let add = have < photo_ids.len();
        {
            let sql = if add {
                "INSERT OR IGNORE INTO photo_categories(photo_id, category_id) VALUES (?1, ?2)"
            } else {
                "DELETE FROM photo_categories WHERE photo_id = ?1 AND category_id = ?2"
            };
            let mut st = tx.prepare_cached(sql)?;
            for id in photo_ids {
                st.execute(params![id, category_id])?;
            }
        }
        tx.commit()?;
        Ok(add)
    }

    pub fn clear_categories(&mut self, photo_ids: &[i64]) -> Result<()> {
        let tx = self.conn.transaction()?;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(path: &str, date: &str) -> NewPhoto {
        let p = Path::new(path);
        NewPhoto {
            path: path.into(),
            dir: p.parent().unwrap().to_string_lossy().into(),
            name: p.file_name().unwrap().to_string_lossy().into(),
            size: 100,
            mtime: 1,
            date: date.into(),
            date_exif: true,
            camera: Some("Testcam".into()),
            width: Some(10),
            height: Some(10),
            orientation: 1,
        }
    }

    fn setup() -> (Db, i64) {
        let mut db = Db::open_in_memory().unwrap();
        let root = db.add_root(Path::new("/fotos")).unwrap();
        db.upsert_photos(
            root,
            &[
                photo("/fotos/a.jpg", "2020-01-01 10:00:00"),
                photo("/fotos/b.jpg", "2021-06-01 10:00:00"),
                photo("/fotos/urlaub/c.jpg", "2021-07-01 10:00:00"),
            ],
        )
        .unwrap();
        (db, root)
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

        let search = db
            .query_ids(&Filter {
                search: "URLAUB".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(search.len(), 1);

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

        // Ordner entfernen löscht Fotos + Zuordnungen
        db.remove_root(root).unwrap();
        assert_eq!(db.stats().unwrap().photos, 0);
        assert_eq!(db.categories().unwrap()[0].count, 0);
    }

    #[test]
    fn overlapping_roots_rejected() {
        let (db, root) = setup();
        assert_eq!(db.add_root(Path::new("/fotos/")).unwrap(), root);
        assert!(db.add_root(Path::new("/fotos/urlaub")).is_err());
        assert!(db.add_root(Path::new("/fotos2")).is_ok());
    }

    #[test]
    fn hotkeys_unique() {
        let (mut db, _) = setup();
        let a = db.create_category("A").unwrap();
        let b = db.create_category("B").unwrap();
        db.set_hotkey(b, Some(1)).unwrap();
        assert_eq!(db.category(a).unwrap().unwrap().hotkey, None);
        assert_eq!(db.category(b).unwrap().unwrap().hotkey, Some(1));
    }
}
