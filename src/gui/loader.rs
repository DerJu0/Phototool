//! Hintergrund-Lader für Thumbnails und Vorschaubilder.
//!
//! Die GUI meldet in jedem Frame, welche Thumbnails sichtbar sind
//! ([`Loader::set_wanted`]). Die Warteschlange wird dabei *ersetzt* – beim
//! schnellen Scrollen durch hunderttausende Fotos werden also nie veraltete
//! Aufträge abgearbeitet, sondern immer nur das, was gerade zu sehen ist.

use eframe::egui;
use phototool::thumbs::{self, ThumbCache};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};

pub enum JobKind {
    /// Rasterbild der Stufe `px` (THUMB_SIZE oder THUMB_LARGE)
    Thumb(u32),
    Preview(u32),
}

pub struct Job {
    pub id: i64,
    pub path: String,
    pub size: u64,
    pub mtime: i64,
    pub kind: JobKind,
}

impl Job {
    fn px(&self) -> u32 {
        match self.kind {
            JobKind::Thumb(px) => px,
            JobKind::Preview(_) => 0,
        }
    }
}

pub struct Loaded {
    pub id: i64,
    pub preview: bool,
    /// Stufe des Rasterbilds (0 bei Vorschauen)
    pub px: u32,
    pub image: Result<egui::ColorImage, String>,
}

#[derive(Default)]
struct State {
    thumbs: VecDeque<Job>,
    previews: VecDeque<Job>,
    inflight: HashSet<(i64, u32)>,
    shutdown: bool,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

pub struct Loader {
    shared: Arc<Shared>,
    pub rx: crossbeam_channel::Receiver<Loaded>,
}

impl Loader {
    pub fn new(cache: Arc<ThumbCache>, ctx: egui::Context, threads: usize) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            cv: Condvar::new(),
        });
        let (tx, rx) = crossbeam_channel::unbounded();
        for i in 0..threads {
            let shared = shared.clone();
            let tx = tx.clone();
            let cache = cache.clone();
            let ctx = ctx.clone();
            std::thread::Builder::new()
                .name(format!("thumb-{i}"))
                .spawn(move || worker(shared, cache, tx, ctx))
                .expect("Thread konnte nicht gestartet werden");
        }
        Self { shared, rx }
    }

    /// Ersetzt die Thumbnail-Warteschlange (Reihenfolge = Priorität).
    pub fn set_wanted(&self, jobs: Vec<Job>) {
        let mut st = self.shared.state.lock().unwrap();
        let queue: VecDeque<Job> = jobs
            .into_iter()
            .filter(|j| !st.inflight.contains(&(j.id, j.px())))
            .collect();
        st.thumbs = queue;
        drop(st);
        self.shared.cv.notify_all();
    }

    /// Fordert eine große Vorschau an (hat Vorrang vor Thumbnails).
    pub fn request_preview(&self, job: Job) {
        self.request_previews(vec![job]);
    }

    /// Mehrere große Vorschauen (Vergleichsansicht); ersetzt offene Vorschau-Aufträge.
    pub fn request_previews(&self, jobs: Vec<Job>) {
        self.shared.state.lock().unwrap().previews = jobs.into();
        self.shared.cv.notify_all();
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().shutdown = true;
        self.shared.cv.notify_all();
    }
}

fn to_color_image(img: image::RgbImage) -> egui::ColorImage {
    egui::ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw())
}

fn worker(
    shared: Arc<Shared>,
    cache: Arc<ThumbCache>,
    tx: crossbeam_channel::Sender<Loaded>,
    ctx: egui::Context,
) {
    loop {
        let job = {
            let mut st = shared.state.lock().unwrap();
            loop {
                if st.shutdown {
                    return;
                }
                if let Some(p) = st.previews.pop_front() {
                    break p;
                }
                if let Some(j) = st.thumbs.pop_front() {
                    st.inflight.insert((j.id, j.px()));
                    break j;
                }
                st = shared.cv.wait(st).unwrap();
            }
        };
        let px = job.px();
        let (preview, result) = match job.kind {
            JobKind::Thumb(px) => (false, cache.get_px(&job.path, job.size, job.mtime, px)),
            JobKind::Preview(max) => (true, thumbs::load_preview(Path::new(&job.path), max)),
        };
        if !preview {
            shared.state.lock().unwrap().inflight.remove(&(job.id, px));
        }
        let msg = Loaded {
            id: job.id,
            preview,
            px,
            image: result.map(to_color_image).map_err(|e| format!("{e:#}")),
        };
        if tx.send(msg).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
