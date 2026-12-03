//! Weltkarte mit Foto-Clustern.
//!
//! * Kartenkacheln von OpenStreetMap (oder `PHOTOTOOL_TILE_URL`), lokal im
//!   Bibliotheksordner zwischengespeichert – einmal angesehene Gebiete gehen
//!   auch offline. Ohne Internet bleiben die Foto-Punkte trotzdem nutzbar.
//! * Fotos werden je Zoomstufe in einem Raster zusammengefasst; jeder Punkt
//!   zeigt, wie viele Fotos dort aufgenommen wurden. Das Zusammenfassen hängt
//!   nur von der Zoomstufe ab (Weltkoordinaten), Verschieben kostet daher nichts.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::PI;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const TILE: f64 = 256.0;
const MIN_ZOOM: f64 = 1.0;
const MAX_ZOOM: f64 = 19.0;
const MAX_TILES: usize = 400;
const CLUSTER_PX: f64 = 64.0;
/// Gruppen, deren Mittelpunkte näher liegen, werden zusammengefasst.
const MERGE_PX: f64 = 52.0;
const TILE_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const DEFAULT_TILE_URL: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
const USER_AGENT: &str = concat!(
    "Phototool/",
    env!("CARGO_PKG_VERSION"),
    " (Desktop-Fotoverwaltung)"
);
pub const ATTRIBUTION: &str = "© OpenStreetMap-Mitwirkende";

type TileKey = (u8, u32, u32);
/// Summe x, Summe y, Anzahl, Begrenzung [min. Breite, min. Länge, max. Breite, max. Länge]
type CellAcc = (f64, f64, usize, [f64; 4]);

/// Web-Mercator: geographische Koordinaten → Weltpixel bei Zoomstufe `zoom`.
pub fn world_px(lat: f64, lon: f64, zoom: f64) -> (f64, f64) {
    let n = TILE * 2f64.powf(zoom);
    let x = (lon + 180.0) / 360.0 * n;
    let r = lat.clamp(-85.0511, 85.0511).to_radians();
    let y = (1.0 - (r.tan() + 1.0 / r.cos()).ln() / PI) / 2.0 * n;
    (x, y)
}

/// Umkehrung von [`world_px`].
pub fn lat_lon(x: f64, y: f64, zoom: f64) -> (f64, f64) {
    let n = TILE * 2f64.powf(zoom);
    let y = y.clamp(0.0, n);
    let lon = x / n * 360.0 - 180.0;
    let lat = (PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    (lat, (lon + 180.0).rem_euclid(360.0) - 180.0)
}

// ------------------------------------------------------------ Kachel-Lader

#[derive(Default)]
struct FetchState {
    queue: VecDeque<TileKey>,
    inflight: HashSet<TileKey>,
    shutdown: bool,
}

struct Fetcher {
    shared: Arc<(Mutex<FetchState>, Condvar)>,
    rx: crossbeam_channel::Receiver<(TileKey, Option<egui::ColorImage>)>,
}

impl Fetcher {
    fn new(dir: PathBuf, ctx: egui::Context) -> Self {
        let url =
            std::env::var("PHOTOTOOL_TILE_URL").unwrap_or_else(|_| DEFAULT_TILE_URL.to_string());
        let shared = Arc::new((Mutex::new(FetchState::default()), Condvar::new()));
        let (tx, rx) = crossbeam_channel::unbounded();
        // Die OSM-Nutzungsrichtlinie erlaubt höchstens zwei parallele Verbindungen.
        for i in 0..2 {
            let (shared, tx, ctx, dir, url) = (
                shared.clone(),
                tx.clone(),
                ctx.clone(),
                dir.clone(),
                url.clone(),
            );
            std::thread::Builder::new()
                .name(format!("tile-{i}"))
                .spawn(move || loop {
                    let key = {
                        let (lock, cv) = &*shared;
                        let mut st = lock.lock().unwrap();
                        loop {
                            if st.shutdown {
                                return;
                            }
                            if let Some(k) = st.queue.pop_front() {
                                st.inflight.insert(k);
                                break k;
                            }
                            st = cv.wait(st).unwrap();
                        }
                    };
                    let img = fetch_tile(&dir, &url, key);
                    shared.0.lock().unwrap().inflight.remove(&key);
                    if tx.send((key, img)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                })
                .expect("Thread konnte nicht gestartet werden");
        }
        Self { shared, rx }
    }

    /// Ersetzt die Warteschlange durch die aktuell sichtbaren Kacheln.
    fn want(&self, keys: Vec<TileKey>) {
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap();
        let q: VecDeque<TileKey> = keys
            .into_iter()
            .filter(|k| !st.inflight.contains(k))
            .collect();
        st.queue = q;
        drop(st);
        cv.notify_all();
    }
}

impl Drop for Fetcher {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().shutdown = true;
        self.shared.1.notify_all();
    }
}

fn fetch_tile(dir: &std::path::Path, url: &str, (z, x, y): TileKey) -> Option<egui::ColorImage> {
    let path = dir
        .join(z.to_string())
        .join(x.to_string())
        .join(format!("{y}.png"));
    let age = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    let mut bytes = None;
    if age.is_some_and(|a| a < TILE_MAX_AGE) {
        bytes = std::fs::read(&path).ok();
    }
    if bytes.is_none() {
        let url = url
            .replace("{z}", &z.to_string())
            .replace("{x}", &x.to_string())
            .replace("{y}", &y.to_string());
        if let Ok(resp) = ureq::get(&url)
            .set("User-Agent", USER_AGENT)
            .timeout(Duration::from_secs(15))
            .call()
        {
            let mut buf = Vec::new();
            if resp
                .into_reader()
                .take(4_000_000)
                .read_to_end(&mut buf)
                .is_ok()
                && !buf.is_empty()
            {
                if let Some(p) = path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let _ = std::fs::write(&path, &buf);
                bytes = Some(buf);
            }
        }
        // Offline: lieber eine veraltete Kachel als gar keine
        if bytes.is_none() && age.is_some() {
            bytes = std::fs::read(&path).ok();
        }
    }
    let img = image::load_from_memory(&bytes?).ok()?.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    ))
}

// ------------------------------------------------------------ Kartenansicht

enum Tile {
    Ready(egui::TextureHandle, u64),
    Failed(Instant),
}

struct Cluster {
    /// Weltpixel bei der Cluster-Zoomstufe
    world: (f64, f64),
    count: usize,
    bbox: [f64; 4],
}

pub enum MapEvent {
    /// Fotos in diesem Gebiet anzeigen: [min. Breite, min. Länge, max. Breite, max. Länge]
    ShowArea([f64; 4]),
    /// Ausgewählte Fotos an diese Stelle setzen
    LocateHere(f64, f64),
    /// Neuen Ort an dieser Stelle anlegen
    NewPlaceHere(f64, f64),
    /// Ausgewählte Fotos einem vorhandenen Ort zuweisen
    AssignPlace(i64),
}

/// Gespeicherter Ort für die Anzeige: (id, Name, Breite, Länge).
pub type PlacePin = (i64, String, f64, f64);

pub struct MapView {
    center: (f64, f64),
    zoom: f64,
    tiles: HashMap<TileKey, Tile>,
    fetcher: Fetcher,
    frame: u64,
    points: Vec<(i64, f64, f64)>,
    clusters: Vec<Cluster>,
    cluster_zoom: f64,
    clusters_valid: bool,
    highlight: Option<(f64, f64)>,
    needs_fit: bool,
    /// Position des letzten Rechtsklicks (für das Kontextmenü)
    ctx_pos: Option<(f64, f64)>,
}

fn abbreviate(n: usize) -> String {
    match n {
        0..=999 => n.to_string(),
        1000..=9_999 => format!("{:.1}k", n as f64 / 1000.0).replace('.', ","),
        10_000..=999_999 => format!("{}k", n / 1000),
        _ => format!("{:.1}M", n as f64 / 1e6).replace('.', ","),
    }
}

impl MapView {
    pub fn new(tile_dir: PathBuf, ctx: egui::Context) -> Self {
        Self {
            center: (50.0, 10.0),
            zoom: 4.0,
            tiles: HashMap::new(),
            fetcher: Fetcher::new(tile_dir, ctx),
            frame: 0,
            points: Vec::new(),
            clusters: Vec::new(),
            cluster_zoom: -1.0,
            clusters_valid: false,
            highlight: None,
            needs_fit: true,
            ctx_pos: None,
        }
    }

    pub fn set_points(&mut self, points: Vec<(i64, f64, f64)>) {
        self.points = points;
        self.clusters_valid = false;
        if self.highlight.is_none() {
            self.needs_fit = true;
        }
    }

    /// Zentriert auf eine Position und markiert sie.
    pub fn focus(&mut self, lat: f64, lon: f64) {
        self.center = (lat, lon);
        self.zoom = 15.0;
        self.highlight = Some((lat, lon));
        self.needs_fit = false;
    }

    fn fit(&mut self, size: egui::Vec2) {
        if self.points.is_empty() {
            return;
        }
        let (mut a, mut b) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
        for &(_, lat, lon) in &self.points {
            let (x, y) = world_px(lat, lon, 0.0);
            a = (a.0.min(x), a.1.min(y));
            b = (b.0.max(x), b.1.max(y));
        }
        let (w, h) = ((b.0 - a.0).max(1e-9), (b.1 - a.1).max(1e-9));
        let z = ((size.x as f64 * 0.8 / w).min(size.y as f64 * 0.8 / h)).log2();
        self.zoom = z.clamp(MIN_ZOOM, 15.0);
        self.center = lat_lon((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, 0.0);
    }

    fn zoom_at(&mut self, rect: Rect, p: Pos2, dz: f64) {
        let nz = (self.zoom + dz).clamp(MIN_ZOOM, MAX_ZOOM);
        let s = 2f64.powf(nz - self.zoom);
        let (cx, cy) = world_px(self.center.0, self.center.1, self.zoom);
        let off = p - rect.center();
        let (wx, wy) = (cx + off.x as f64, cy + off.y as f64);
        self.center = lat_lon(wx * s - off.x as f64, wy * s - off.y as f64, nz);
        self.zoom = nz;
    }

    fn rebuild_clusters(&mut self, cz: f64) {
        let mut cells: HashMap<(i64, i64), CellAcc> = HashMap::new();
        for &(_, lat, lon) in &self.points {
            let (x, y) = world_px(lat, lon, cz);
            let key = (
                (x / CLUSTER_PX).floor() as i64,
                (y / CLUSTER_PX).floor() as i64,
            );
            let e = cells
                .entry(key)
                .or_insert((0.0, 0.0, 0, [lat, lon, lat, lon]));
            e.0 += x;
            e.1 += y;
            e.2 += 1;
            e.3 = [
                e.3[0].min(lat),
                e.3[1].min(lon),
                e.3[2].max(lat),
                e.3[3].max(lon),
            ];
        }
        let mut raw: Vec<Cluster> = cells
            .into_values()
            .map(|(sx, sy, n, bbox)| Cluster {
                world: (sx / n as f64, sy / n as f64),
                count: n,
                bbox,
            })
            .collect();
        // Rasterzellen-Nachbarn können sich überlappen → nahe Gruppen verschmelzen,
        // die größten zuerst (sie „ziehen“ kleinere Nachbarn an).
        raw.sort_by_key(|c| std::cmp::Reverse(c.count));
        let mut merged: Vec<Cluster> = Vec::with_capacity(raw.len());
        let limit = MERGE_PX * MERGE_PX;
        for c in raw {
            let near = if merged.len() < 4000 {
                merged.iter_mut().find(|m| {
                    let (dx, dy) = (m.world.0 - c.world.0, m.world.1 - c.world.1);
                    dx * dx + dy * dy < limit
                })
            } else {
                None
            };
            match near {
                Some(m) => {
                    let total = (m.count + c.count) as f64;
                    m.world = (
                        (m.world.0 * m.count as f64 + c.world.0 * c.count as f64) / total,
                        (m.world.1 * m.count as f64 + c.world.1 * c.count as f64) / total,
                    );
                    m.count += c.count;
                    m.bbox = [
                        m.bbox[0].min(c.bbox[0]),
                        m.bbox[1].min(c.bbox[1]),
                        m.bbox[2].max(c.bbox[2]),
                        m.bbox[3].max(c.bbox[3]),
                    ];
                }
                None => merged.push(c),
            }
        }
        self.clusters = merged;
        // Große Cluster zuletzt zeichnen (oben)
        self.clusters.sort_by_key(|c| c.count);
        self.cluster_zoom = cz;
        self.clusters_valid = true;
    }

    fn receive_tiles(&mut self, ctx: &egui::Context) {
        while let Ok(((z, x, y), img)) = self.fetcher.rx.try_recv() {
            let tile = match img {
                Some(ci) => Tile::Ready(
                    ctx.load_texture(
                        format!("tile-{z}-{x}-{y}"),
                        ci,
                        egui::TextureOptions::LINEAR,
                    ),
                    self.frame,
                ),
                None => Tile::Failed(Instant::now()),
            };
            self.tiles.insert((z, x, y), tile);
        }
        if self.tiles.len() > MAX_TILES {
            let mut ready: Vec<(TileKey, u64)> = self
                .tiles
                .iter()
                .filter_map(|(k, t)| match t {
                    Tile::Ready(_, u) => Some((*k, *u)),
                    Tile::Failed(_) => None,
                })
                .collect();
            ready.sort_by_key(|x| x.1);
            for (k, used) in ready.into_iter().take(MAX_TILES / 4) {
                if used + 2 < self.frame {
                    self.tiles.remove(&k);
                }
            }
        }
    }

    /// Zeichnet eine Kachel; fehlt sie, wird ein vergrößerter Ausschnitt einer
    /// gröberen Zoomstufe gezeigt.
    fn draw_tile(&mut self, painter: &egui::Painter, key: TileKey, screen: Rect) -> bool {
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Some(Tile::Ready(t, used)) = self.tiles.get_mut(&key) {
            *used = self.frame;
            painter.image(t.id(), screen, full, Color32::WHITE);
            return true;
        }
        let (z, x, y) = key;
        for k in 1..=6u8 {
            if z < k {
                break;
            }
            let parent = (z - k, x >> k, y >> k);
            if let Some(Tile::Ready(t, used)) = self.tiles.get_mut(&parent) {
                *used = self.frame;
                let d = (1u32 << k) as f32;
                let uv = Rect::from_min_size(
                    pos2((x % (1 << k)) as f32 / d, (y % (1 << k)) as f32 / d),
                    vec2(1.0 / d, 1.0 / d),
                );
                painter.image(t.id(), screen, uv, Color32::WHITE);
                break;
            }
        }
        false
    }

    /// `places`: gespeicherte Orte als Stecknadeln; `selected`: Anzahl ausgewählter
    /// Fotos (für das Rechtsklick-Menü „hierher verorten“).
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        places: &[PlacePin],
        selected: usize,
    ) -> Option<MapEvent> {
        self.frame += 1;
        self.receive_tiles(ui.ctx());
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        if self.needs_fit && !self.points.is_empty() {
            self.fit(rect.size());
            self.needs_fit = false;
        }

        // ---- Bedienung: Ziehen, Mausrad/Pinch, Doppelklick
        if resp.dragged() {
            let d = resp.drag_delta();
            let (cx, cy) = world_px(self.center.0, self.center.1, self.zoom);
            self.center = lat_lon(cx - d.x as f64, cy - d.y as f64, self.zoom);
        }
        if resp.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let mut dz = scroll as f64 / 250.0;
            if pinch != 1.0 {
                dz += (pinch as f64).log2();
            }
            if dz != 0.0 {
                if let Some(p) = resp.hover_pos() {
                    self.zoom_at(rect, p, dz);
                }
            }
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.zoom_at(rect, p, 1.0);
            }
        }

        // ---- Kacheln
        let v = ui.visuals().clone();
        let painter = ui.painter_at(rect);
        painter.rect_filled(
            rect,
            0.0,
            if v.dark_mode {
                Color32::from_rgb(30, 36, 44)
            } else {
                Color32::from_rgb(214, 224, 232)
            },
        );
        let tz = self.zoom.round().clamp(0.0, MAX_ZOOM) as u8;
        let tpx = TILE * 2f64.powf(self.zoom - tz as f64);
        let (cx, cy) = world_px(self.center.0, self.center.1, self.zoom);
        let left = cx - rect.width() as f64 / 2.0;
        let top = cy - rect.height() as f64 / 2.0;
        let n = 1i64 << tz;
        let (x0, x1) = (
            (left / tpx).floor() as i64,
            ((left + rect.width() as f64) / tpx).floor() as i64,
        );
        let (y0, y1) = (
            ((top / tpx).floor() as i64).max(0),
            (((top + rect.height() as f64) / tpx).floor() as i64).min(n - 1),
        );
        let mut wanted: Vec<(f64, TileKey)> = Vec::new();
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let key = (tz, tx.rem_euclid(n) as u32, ty as u32);
                let screen = Rect::from_min_size(
                    pos2(
                        rect.left() + (tx as f64 * tpx - left) as f32,
                        rect.top() + (ty as f64 * tpx - top) as f32,
                    ),
                    vec2(tpx as f32 + 0.5, tpx as f32 + 0.5),
                );
                if !self.draw_tile(&painter, key, screen) {
                    let retry = match self.tiles.get(&key) {
                        Some(Tile::Failed(at)) => at.elapsed() > Duration::from_secs(60),
                        _ => true,
                    };
                    if retry {
                        let dist = screen.center().distance(rect.center()) as f64;
                        wanted.push((dist, key));
                    }
                }
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.fetcher.want(wanted.into_iter().map(|x| x.1).collect());

        // ---- Foto-Cluster
        let cz = (self.zoom * 2.0).floor() / 2.0;
        if !self.clusters_valid || cz != self.cluster_zoom {
            self.rebuild_clusters(cz);
        }
        let s = 2f64.powf(self.zoom - cz);
        let accent = super::theme::accent();
        let ink = super::theme::INK;
        let hover = resp.hover_pos();
        let mut hovered: Option<usize> = None;
        for (i, c) in self.clusters.iter().enumerate() {
            let p = pos2(
                rect.left() + (c.world.0 * s - left) as f32,
                rect.top() + (c.world.1 * s - top) as f32,
            );
            if !rect.expand(40.0).contains(p) {
                continue;
            }
            let r = 10.0 + 5.0 * (c.count as f32).log10();
            let is_hover = hover.is_some_and(|h| h.distance(p) <= r + 2.0);
            if is_hover {
                hovered = Some(i);
            }
            // Quadratische Marker: harter Schatten, gelbe Fläche, Tintenrahmen
            let sq = Rect::from_center_size(p, vec2(r * 2.0, r * 2.0));
            painter.rect_filled(
                sq.translate(vec2(3.0, 3.0)),
                0.0,
                Color32::from_black_alpha(90),
            );
            painter.rect_filled(sq, 0.0, if is_hover { ink } else { accent });
            painter.rect_stroke(sq, 0.0, Stroke::new(2.0_f32, ink), egui::StrokeKind::Inside);
            painter.text(
                p,
                Align2::CENTER_CENTER,
                abbreviate(c.count),
                FontId::monospace(if c.count >= 1000 { 10.5 } else { 12.0 }),
                if is_hover { accent } else { ink },
            );
        }
        // ---- Gespeicherte Orte: Stecknadel + Name
        let mut hovered_place: Option<usize> = None;
        for (i, (_, name, lat, lon)) in places.iter().enumerate() {
            let (px, py) = world_px(*lat, *lon, self.zoom);
            let p = pos2(
                rect.left() + (px - left) as f32,
                rect.top() + (py - top) as f32,
            );
            if !rect.expand(60.0).contains(p) {
                continue;
            }
            if hover.is_some_and(|h| h.distance(p + vec2(0.0, -12.0)) < 12.0) {
                hovered_place = Some(i);
            }
            painter.add(egui::Shape::convex_polygon(
                vec![p, p + vec2(-6.0, -11.0), p + vec2(6.0, -11.0)],
                ink,
                Stroke::NONE,
            ));
            painter.circle_filled(p + vec2(0.0, -14.0), 7.5, ink);
            painter.circle_filled(p + vec2(0.0, -14.0), 3.5, Color32::WHITE);
            if self.zoom >= 5.0 {
                let g = painter.layout_no_wrap(
                    name.clone(),
                    FontId::proportional(12.0),
                    Color32::WHITE,
                );
                let lr = Rect::from_min_size(p + vec2(10.0, -24.0), g.size() + vec2(10.0, 4.0));
                painter.rect_filled(lr, 0.0, ink);
                painter.galley(lr.min + vec2(5.0, 2.0), g, Color32::WHITE);
            }
        }

        if let Some((lat, lon)) = self.highlight {
            let (hx, hy) = world_px(lat, lon, self.zoom);
            let p = pos2(
                rect.left() + (hx - left) as f32,
                rect.top() + (hy - top) as f32,
            );
            let red = ink;
            painter.add(egui::Shape::convex_polygon(
                vec![p, p + vec2(-8.0, -14.0), p + vec2(8.0, -14.0)],
                red,
                Stroke::NONE,
            ));
            painter.circle_filled(p + vec2(0.0, -18.0), 10.0, red);
            painter.circle_filled(p + vec2(0.0, -18.0), 5.0, accent);
        }

        // ---- Überlagerungen: Info, Zoom-Knöpfe, Quellenangabe
        let mut event = None;
        let info = if self.points.is_empty() {
            "Keine Fotos mit Standort – Rechtsklick zum Verorten".to_string()
        } else {
            format!(
                "📍 {} Fotos mit Standort",
                phototool::util::fmt_count(self.points.len() as u64)
            )
        };
        let info_rect = Rect::from_min_size(rect.left_top() + vec2(12.0, 12.0), vec2(330.0, 30.0));
        ui.put(info_rect, |ui: &mut egui::Ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(info).strong());
                        if !self.points.is_empty()
                            && ui
                                .small_button("Alle einpassen")
                                .on_hover_text("Alle Fotos einpassen")
                                .clicked()
                        {
                            self.highlight = None;
                            self.fit(rect.size());
                        }
                    });
                })
                .response
        });
        let zr = Rect::from_min_size(rect.right_top() + vec2(-46.0, 12.0), vec2(34.0, 70.0));
        ui.put(zr, |ui: &mut egui::Ui| {
            ui.vertical(|ui| {
                if ui
                    .add(egui::Button::new("+").min_size(vec2(34.0, 32.0)))
                    .on_hover_text("Hineinzoomen")
                    .clicked()
                {
                    self.zoom_at(rect, rect.center(), 1.0);
                }
                if ui
                    .add(egui::Button::new("−").min_size(vec2(34.0, 32.0)))
                    .on_hover_text("Herauszoomen")
                    .clicked()
                {
                    self.zoom_at(rect, rect.center(), -1.0);
                }
            })
            .response
        });
        let g = painter.layout_no_wrap(
            ATTRIBUTION.into(),
            FontId::proportional(11.0),
            Color32::from_gray(40),
        );
        let ar = Rect::from_min_size(
            rect.right_bottom() - g.size() - vec2(12.0, 6.0),
            g.size() + vec2(8.0, 4.0),
        );
        painter.rect_filled(ar, 3.0, Color32::from_white_alpha(200));
        painter.galley(ar.min + vec2(4.0, 2.0), g, Color32::from_gray(40));

        // ---- Rechtsklick: Fotos verorten / Ort anlegen
        if resp.secondary_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.ctx_pos = Some(lat_lon(
                    left + (p.x - rect.left()) as f64,
                    top + (p.y - rect.top()) as f64,
                    self.zoom,
                ));
            }
        }
        let ctx_place = hovered_place.map(|i| places[i].clone());
        resp.context_menu(|ui| {
            let Some((lat, lon)) = self.ctx_pos else {
                return;
            };
            ui.label(
                egui::RichText::new(super::places::coord_label((lat, lon)))
                    .weak()
                    .size(11.5),
            );
            ui.separator();
            if selected > 0 {
                if let Some((id, name, _, _)) = &ctx_place {
                    if ui
                        .button(format!("📍  {selected} ausgewählte(s) Foto(s) → {name}"))
                        .clicked()
                    {
                        event = Some(MapEvent::AssignPlace(*id));
                        ui.close_menu();
                    }
                }
                if ui
                    .button(format!("📍  {selected} ausgewählte(s) Foto(s) hierher"))
                    .on_hover_text("Standort von Hand setzen (ohne gespeicherten Ort)")
                    .clicked()
                {
                    event = Some(MapEvent::LocateHere(lat, lon));
                    ui.close_menu();
                }
            } else {
                ui.label(
                    egui::RichText::new("Tipp: Erst Fotos auswählen, dann hier verorten.")
                        .weak()
                        .size(11.5),
                );
            }
            if ui.button("➕  Neuen Ort hier anlegen …").clicked() {
                event = Some(MapEvent::NewPlaceHere(lat, lon));
                ui.close_menu();
            }
            if ui.button("📋  Koordinaten kopieren").clicked() {
                ui.ctx().copy_text(format!("{lat:.6}, {lon:.6}"));
                ui.close_menu();
            }
        });

        // ---- Hover/Klick auf Cluster
        if let Some(i) = hovered_place.filter(|_| hovered.is_none()) {
            let (_, name, lat, lon) = &places[i];
            resp.clone().on_hover_text_at_pointer(format!(
                "📍 {name}\n{}",
                super::places::coord_label((*lat, *lon))
            ));
        }
        if let Some(i) = hovered {
            let c = &self.clusters[i];
            let text = format!(
                "{} {} – klicken zum Anzeigen",
                phototool::util::fmt_count(c.count as u64),
                if c.count == 1 { "Foto" } else { "Fotos" }
            );
            let bbox = c.bbox;
            if resp.clicked() {
                let pad = 1e-5;
                event = Some(MapEvent::ShowArea([
                    bbox[0] - pad,
                    bbox[1] - pad,
                    bbox[2] + pad,
                    bbox[3] + pad,
                ]));
            }
            resp.on_hover_text_at_pointer(text);
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mercator_roundtrip() {
        for &(lat, lon) in &[(52.52, 13.405), (-33.86, 151.21), (0.0, 0.0), (64.1, -21.9)] {
            let (x, y) = world_px(lat, lon, 7.3);
            let (la, lo) = lat_lon(x, y, 7.3);
            assert!(
                (la - lat).abs() < 1e-9 && (lo - lon).abs() < 1e-9,
                "{lat},{lon} -> {la},{lo}"
            );
        }
        assert_eq!(world_px(0.0, -180.0, 0.0), (0.0, 128.0));
        assert_eq!(abbreviate(1234), "1,2k");
    }
}
