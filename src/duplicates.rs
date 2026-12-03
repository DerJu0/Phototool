//! Duplikate finden.
//!
//! * **Identisch**: gleiche Dateigröße *und* gleicher Inhalts-Hash (xxh3 über die
//!   ganze Datei). Gehasht werden nur Dateien, deren Größe mehrfach vorkommt –
//!   bei mehreren TB ist das nur ein Bruchteil. Hashes werden gespeichert, ein
//!   zweiter Lauf ist dadurch fast sofort fertig.
//! * **Ähnlich**: gleicher oder fast gleicher Bild-Fingerabdruck (dHash, 64 Bit),
//!   berechnet aus dem ohnehin vorhandenen Thumbnail. Findet verkleinerte,
//!   neu gespeicherte oder leicht bearbeitete Kopien. Gesucht wird mit einem
//!   Mehrfach-Index (64 Bit in 4 × 16 Bit), damit auch Millionen Fotos in Sekunden
//!   verglichen werden – ohne jedes Foto mit jedem anderen zu vergleichen.

use crate::db::Db;
use crate::thumbs::ThumbCache;
use anyhow::{bail, Context, Result};
use image::RgbImage;
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

/// Version des Bild-Fingerabdrucks – bei Änderungen am Verfahren erhöhen,
/// dann werden gespeicherte Werte automatisch neu berechnet.
pub const PHASH_VERSION: &str = "2";

pub const PHASE_FILES: u8 = 1;
pub const PHASE_IMAGES: u8 = 2;
pub const PHASE_COMPARE: u8 = 3;

#[derive(Default)]
pub struct DupProgress {
    pub phase: AtomicU8,
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub cancel: AtomicBool,
}

impl DupProgress {
    fn start(&self, phase: u8, total: usize) {
        self.phase.store(phase, Ordering::Relaxed);
        self.total.store(total as u64, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
    }
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            bail!("Duplikatsuche abgebrochen");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DupKind {
    /// Bit-für-Bit gleiche Dateien
    Identical,
    /// Bildinhalt nahezu gleich (größter Abstand der Fingerabdrücke in Bit)
    Similar(u32),
}

#[derive(Debug, Clone)]
pub struct DupGroup {
    pub kind: DupKind,
    pub ids: Vec<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DupOptions {
    pub identical: bool,
    pub similar: bool,
    /// Maximaler Abstand der Bild-Fingerabdrücke (0–8). Bis 3 wird jeder Treffer
    /// garantiert gefunden, darüber die allermeisten.
    pub max_distance: u32,
    pub threads: usize,
}

impl Default for DupOptions {
    fn default() -> Self {
        Self {
            identical: true,
            similar: true,
            max_distance: 5,
            threads: crate::scanner::default_threads(),
        }
    }
}

/// xxh3-Hash über den gesamten Dateiinhalt.
pub fn file_hash(path: &Path) -> std::io::Result<u64> {
    let mut f = std::fs::File::open(path)?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.digest())
}

/// Differenz-Hash (dHash): 9×8 Graustufen, je Bit „links heller als rechts“.
pub fn dhash(img: &RgbImage) -> u64 {
    let gray = image::DynamicImage::ImageRgb8(img.clone()).to_luma8();
    // Flächenmittelung (statt Punktfilter) – unempfindlich gegen feine Muster und Moiré
    let small = image::imageops::thumbnail(&gray, 9, 8);
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            h <<= 1;
            if small.get_pixel(x, y)[0] > small.get_pixel(x + 1, y)[0] {
                h |= 1;
            }
        }
    }
    h
}

/// Union-Find für die Gruppenbildung.
struct Dsu(Vec<usize>);
impl Dsu {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }
    fn find(&mut self, x: usize) -> usize {
        let mut r = x;
        while self.0[r] != r {
            r = self.0[r];
        }
        let mut x = x;
        while self.0[x] != r {
            let next = self.0[x];
            self.0[x] = r;
            x = next;
        }
        r
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

fn pool(threads: usize) -> Result<rayon::ThreadPool> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .build()
        .context("Thread-Pool")
}

/// Bit-gleiche Dateien finden. Liefert Gruppen von Foto-IDs.
pub fn find_identical(
    db: &mut Db,
    threads: usize,
    progress: &DupProgress,
) -> Result<Vec<Vec<i64>>> {
    let rows = db.same_size_files()?;
    let missing: Vec<(i64, String)> = rows
        .iter()
        .filter(|r| r.3.is_none())
        .map(|r| (r.0, r.1.clone()))
        .collect();
    progress.start(PHASE_FILES, missing.len());
    let pool = pool(threads)?;
    let mut hashes: HashMap<i64, u64> = rows
        .iter()
        .filter_map(|r| r.3.map(|h| (r.0, h as u64)))
        .collect();
    for chunk in missing.chunks(256) {
        progress.check()?;
        let done: Vec<(i64, u64)> = pool.install(|| {
            chunk
                .par_iter()
                .filter_map(|(id, p)| file_hash(Path::new(p)).ok().map(|h| (*id, h)))
                .collect()
        });
        db.set_fhashes(&done)?;
        hashes.extend(done);
        progress
            .done
            .fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    let mut groups: HashMap<(u64, u64), Vec<i64>> = HashMap::new();
    for (id, _, size, _) in &rows {
        if let Some(h) = hashes.get(id) {
            groups.entry((*size, *h)).or_default().push(*id);
        }
    }
    let mut out: Vec<Vec<i64>> = groups.into_values().filter(|g| g.len() > 1).collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.len()));
    Ok(out)
}

/// Gruppen ähnlicher Bilder anhand der Fingerabdrücke (ohne Datenbank).
/// `items`: (Foto-ID, Fingerabdruck). Ergebnis: (IDs, größter Abstand).
pub fn group_similar(items: &[(i64, u64)], max_distance: u32) -> Vec<(Vec<i64>, u32)> {
    // Einfarbige Flächen (schwarz, weiß) ergeben triviale Hashes – nicht vergleichen.
    let items: Vec<(i64, u64)> = items
        .iter()
        .copied()
        .filter(|(_, h)| *h != 0 && *h != u64::MAX)
        .collect();
    let n = items.len();
    let mut dsu = Dsu::new(n);
    let mut maxd = vec![0u32; n];
    // Mehrfach-Index: 4 Tabellen à 16 Bit. Zwei Hashes mit Abstand ≤ 3 stimmen
    // garantiert in mindestens einem Block überein.
    const BUCKET_LIMIT: usize = 4000;
    for block in 0..4 {
        let shift = block * 16;
        let mut buckets: HashMap<u16, Vec<usize>> = HashMap::new();
        for (i, (_, h)) in items.iter().enumerate() {
            buckets.entry((h >> shift) as u16).or_default().push(i);
        }
        for list in buckets.values() {
            if list.len() < 2 || list.len() > BUCKET_LIMIT {
                continue;
            }
            for (a_pos, &a) in list.iter().enumerate() {
                for &b in &list[a_pos + 1..] {
                    let d = (items[a].1 ^ items[b].1).count_ones();
                    if d <= max_distance {
                        dsu.union(a, b);
                        maxd[a] = maxd[a].max(d);
                        maxd[b] = maxd[b].max(d);
                    }
                }
            }
        }
    }
    let mut groups: HashMap<usize, (Vec<i64>, u32)> = HashMap::new();
    for i in 0..n {
        let r = dsu.find(i);
        let e = groups.entry(r).or_default();
        e.0.push(items[i].0);
        e.1 = e.1.max(maxd[i]);
    }
    let mut out: Vec<(Vec<i64>, u32)> = groups.into_values().filter(|g| g.0.len() > 1).collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.0.len()));
    out
}

/// Fingerabdrücke berechnen (aus dem Thumbnail-Cache) und ähnliche Bilder gruppieren.
pub fn find_similar(
    db: &mut Db,
    cache: &ThumbCache,
    threads: usize,
    max_distance: u32,
    progress: &DupProgress,
) -> Result<Vec<(Vec<i64>, u32)>> {
    if db.setting("phash_version").as_deref() != Some(PHASH_VERSION) {
        db.reset_phashes()?;
        db.set_setting("phash_version", PHASH_VERSION)?;
    }
    let rows = db.phash_rows()?;
    let missing: Vec<&crate::db::HashRow> = rows.iter().filter(|r| r.4.is_none()).collect();
    progress.start(PHASE_IMAGES, missing.len());
    let pool = pool(threads)?;
    let mut items: Vec<(i64, u64)> = rows
        .iter()
        .filter_map(|r| r.4.map(|h| (r.0, h as u64)))
        .collect();
    for chunk in missing.chunks(256) {
        progress.check()?;
        let done: Vec<(i64, u64)> = pool.install(|| {
            chunk
                .par_iter()
                .filter_map(|(id, p, size, mtime, _)| {
                    cache
                        .get(p, *size, *mtime)
                        .ok()
                        .map(|img| (*id, dhash(&img)))
                })
                .collect()
        });
        db.set_phashes(&done)?;
        items.extend(done);
        progress
            .done
            .fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    progress.start(PHASE_COMPARE, items.len());
    Ok(group_similar(&items, max_distance))
}

/// Komplette Suche: identische Dateien und – davon abgesehen – ähnliche Bilder.
pub fn find_duplicates(
    db: &mut Db,
    cache: &ThumbCache,
    opts: DupOptions,
    progress: &DupProgress,
) -> Result<Vec<DupGroup>> {
    let mut out = Vec::new();
    let mut class: HashMap<i64, usize> = HashMap::new();
    if opts.identical {
        for (i, g) in find_identical(db, opts.threads, progress)?
            .into_iter()
            .enumerate()
        {
            for id in &g {
                class.insert(*id, i);
            }
            out.push(DupGroup {
                kind: DupKind::Identical,
                ids: g,
            });
        }
    }
    if opts.similar {
        for (g, d) in find_similar(db, cache, opts.threads, opts.max_distance, progress)? {
            // Gruppen, die nur aus bereits identischen Dateien bestehen, nicht doppelt zeigen
            let mut classes: Vec<Option<usize>> =
                g.iter().map(|id| class.get(id).copied()).collect();
            classes.sort();
            classes.dedup();
            let only_identical = classes.len() == 1 && classes[0].is_some();
            if !only_identical {
                out.push(DupGroup {
                    kind: DupKind::Similar(d),
                    ids: g,
                });
            }
        }
    }
    progress.phase.store(0, Ordering::Relaxed);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Filter;
    use crate::scanner::{scan_root, ScanProgress};

    fn pattern(w: u32, h: u32, seed: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            let v = ((x * 7 + y * 3 + seed * 37) % 251) as u8;
            image::Rgb([
                v,
                ((x * y + seed) % 255) as u8,
                (x / 8 * 40 + y / 8 * 15) as u8,
            ])
        })
    }

    #[test]
    fn dhash_and_grouping() {
        let a = pattern(400, 300, 1);
        let a_small = image::imageops::resize(&a, 200, 150, image::imageops::FilterType::Triangle);
        let b = pattern(400, 300, 99);
        let (ha, hs, hb) = (dhash(&a), dhash(&a_small), dhash(&b));
        assert!(
            (ha ^ hs).count_ones() <= 4,
            "verkleinert sollte ähnlich sein"
        );
        assert!(
            (ha ^ hb).count_ones() > 10,
            "anderes Motiv sollte verschieden sein"
        );
        let groups = group_similar(&[(1, ha), (2, hs), (3, hb), (4, 0)], 5);
        assert_eq!(groups.len(), 1);
        let mut ids = groups[0].0.clone();
        ids.sort();
        assert_eq!(ids, vec![1, 2]);
    }

    #[test]
    fn identical_and_similar_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("fotos");
        std::fs::create_dir_all(root.join("kopie")).unwrap();
        let a = pattern(640, 480, 3);
        a.save(root.join("a.jpg")).unwrap();
        std::fs::copy(root.join("a.jpg"), root.join("kopie/a.jpg")).unwrap(); // identisch
        image::imageops::resize(&a, 320, 240, image::imageops::FilterType::Triangle)
            .save(root.join("a_klein.jpg"))
            .unwrap(); // ähnlich
        pattern(640, 480, 200)
            .save(root.join("anders.jpg"))
            .unwrap();

        let mut db = Db::open_in_memory().unwrap();
        let rid = db.add_root(&root).unwrap();
        let r = db
            .roots()
            .unwrap()
            .into_iter()
            .find(|r| r.id == rid)
            .unwrap();
        scan_root(&mut db, &r, 2, &ScanProgress::default()).unwrap();
        assert_eq!(db.query_ids(&Filter::default()).unwrap().len(), 4);

        let cache = ThumbCache::new(dir.path().join("cache"));
        let groups = find_duplicates(
            &mut db,
            &cache,
            DupOptions {
                threads: 2,
                ..Default::default()
            },
            &DupProgress::default(),
        )
        .unwrap();
        let identical: Vec<&DupGroup> = groups
            .iter()
            .filter(|g| g.kind == DupKind::Identical)
            .collect();
        assert_eq!(identical.len(), 1);
        assert_eq!(identical[0].ids.len(), 2);
        let similar: Vec<&DupGroup> = groups
            .iter()
            .filter(|g| matches!(g.kind, DupKind::Similar(_)))
            .collect();
        assert_eq!(similar.len(), 1, "{groups:?}");
        assert_eq!(similar[0].ids.len(), 3); // beide Originale + verkleinerte Kopie

        // Zweiter Lauf nutzt gespeicherte Hashes
        let again = find_duplicates(
            &mut db,
            &cache,
            DupOptions {
                threads: 2,
                ..Default::default()
            },
            &DupProgress::default(),
        )
        .unwrap();
        assert_eq!(again.len(), groups.len());
    }
}
