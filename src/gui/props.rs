//! Eigenschaften-Fenster eines Fotos – angelehnt an den Windows-Dialog
//! „Eigenschaften“ mit den Registerkarten „Allgemein“ und „Details“.

use super::{theme, Action, App};
use eframe::egui::{self, RichText};
use phototool::db::Photo;
use phototool::exifinfo::{self, Property};
use phototool::util::{file_kind, fmt_count, format_unix, human_bytes, FileKind};
use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    General,
    Details,
}

pub struct PropsWindow {
    pub id: i64,
    name: String,
    path: String,
    tab: Tab,
    general: Vec<(&'static str, String)>,
    details: Vec<Property>,
    gps: Option<(f64, f64)>,
}

/// Dateityp wie im Explorer, z. B. „JPEG-Bild (.jpg)“.
pub fn type_label(name: &str) -> String {
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let kind = match (file_kind(Path::new(name)), ext.as_str()) {
        (Some(FileKind::Jpeg), _) => "JPEG-Bild".to_string(),
        (Some(FileKind::Raw), e) => format!("RAW-Bild ({})", e.to_uppercase()),
        (_, "png") => "PNG-Bild".into(),
        (_, "webp") => "WebP-Bild".into(),
        (_, "tif" | "tiff") => "TIFF-Bild".into(),
        (_, "heic" | "heif") => "HEIF-Bild".into(),
        (_, e) => format!("{}-Datei", e.to_uppercase()),
    };
    format!("{kind} (.{ext})")
}

fn fs_time(t: std::io::Result<std::time::SystemTime>) -> Option<String> {
    let secs = t.ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    Some(format!("{} UTC", format_unix(secs)))
}

impl PropsWindow {
    pub fn load(p: &Photo) -> Self {
        let path = Path::new(&p.path);
        let mut general: Vec<(&'static str, String)> = vec![
            ("Dateityp", type_label(&p.name)),
            ("Ort", p.dir.clone()),
            (
                "Größe",
                format!("{} ({} Bytes)", human_bytes(p.size), fmt_count(p.size)),
            ),
        ];
        if let (Some(w), Some(h)) = (p.width, p.height) {
            general.push(("Abmessungen", format!("{w} × {h} Pixel")));
        }
        general.push((
            "Aufgenommen",
            format!(
                "{}{}",
                p.date,
                if p.date_exif { "" } else { " (aus Dateidatum)" }
            ),
        ));
        match std::fs::metadata(path) {
            Ok(md) => {
                if let Some(t) = fs_time(md.created()) {
                    general.push(("Erstellt", t));
                }
                if let Some(t) = fs_time(md.modified()) {
                    general.push(("Geändert", t));
                }
                if let Some(t) = fs_time(md.accessed()) {
                    general.push(("Letzter Zugriff", t));
                }
                general.push((
                    "Schreibgeschützt",
                    if md.permissions().readonly() {
                        "Ja"
                    } else {
                        "Nein"
                    }
                    .into(),
                ));
            }
            Err(e) => general.push(("Status", format!("Datei nicht erreichbar: {e}"))),
        }
        let kind = file_kind(path).unwrap_or(FileKind::Other);
        let details = exifinfo::read_exif_fast(path, kind)
            .map(|e| exifinfo::properties(&e))
            .unwrap_or_default();
        Self {
            id: p.id,
            name: p.name.clone(),
            path: p.path.clone(),
            tab: Tab::General,
            general,
            details,
            gps: p.gps,
        }
    }
}

impl App {
    pub(super) fn props_window(&mut self, ctx: &egui::Context) {
        let Some(pw) = &mut self.props else { return };
        let mut open = true;
        let mut action = None;
        let thumb = self.textures.get(&pw.id).map(|(t, _)| t.clone());
        let meta = self.meta.get(&pw.id).cloned();
        let categories = self.categories.clone();
        let tags = self.tags.clone();
        egui::Window::new(format!("Eigenschaften – {}", pw.name))
            .id(egui::Id::new("props"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(440.0)
            .default_height(520.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut pw.tab, Tab::General, "Allgemein");
                    ui.selectable_value(&mut pw.tab, Tab::Details, "Details");
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(560.0)
                    .show(ui, |ui| match pw.tab {
                        Tab::General => {
                            ui.horizontal(|ui| {
                                if let Some(t) = &thumb {
                                    let s = t.size_vec2();
                                    let k = 72.0 / s.x.max(s.y);
                                    ui.add(
                                        egui::Image::new((t.id(), s * k))
                                            .corner_radius(egui::CornerRadius::same(6)),
                                    );
                                }
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&pw.name).size(16.0).strong());
                                    ui.label(RichText::new(type_label(&pw.name)).weak());
                                });
                            });
                            ui.separator();
                            egui::Grid::new("props_general")
                                .num_columns(2)
                                .spacing([16.0, 6.0])
                                .show(ui, |ui| {
                                    for (k, v) in &pw.general {
                                        ui.label(RichText::new(*k).weak());
                                        ui.add(egui::Label::new(v.as_str()).wrap());
                                        ui.end_row();
                                    }
                                    if let Some(m) = &meta {
                                        let cats: Vec<String> = categories
                                            .iter()
                                            .filter(|c| m.categories.contains(&c.id))
                                            .map(|c| c.name.clone())
                                            .collect();
                                        let tg: Vec<String> = tags
                                            .iter()
                                            .filter(|t| m.tags.contains(&t.id))
                                            .map(|t| {
                                                match t.parent.and_then(|p| {
                                                    categories.iter().find(|c| c.id == p)
                                                }) {
                                                    Some(c) => format!("{} › {}", c.name, t.name),
                                                    None => t.name.clone(),
                                                }
                                            })
                                            .collect();
                                        ui.label(RichText::new("Kategorien").weak());
                                        ui.label(if cats.is_empty() {
                                            "–".into()
                                        } else {
                                            cats.join(", ")
                                        });
                                        ui.end_row();
                                        ui.label(RichText::new("Unterkategorien").weak());
                                        ui.label(if tg.is_empty() {
                                            "–".into()
                                        } else {
                                            tg.join(", ")
                                        });
                                        ui.end_row();
                                    }
                                });
                        }
                        Tab::Details => {
                            if pw.details.is_empty() {
                                ui.label(
                                    RichText::new(
                                        "Diese Datei enthält keine lesbaren EXIF-Metadaten.",
                                    )
                                    .weak(),
                                );
                            }
                            let mut group = "";
                            for p in &pw.details {
                                if p.group != group {
                                    group = p.group;
                                    theme::section(ui, group);
                                }
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [150.0, 18.0],
                                        egui::Label::new(RichText::new(p.label).weak()),
                                    );
                                    ui.add(egui::Label::new(p.value.as_str()).wrap());
                                });
                            }
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if pw.gps.is_some() && ui.button("🌍 Auf Karte zeigen").clicked() {
                        action = Some(Action::ShowOnMap(pw.id));
                    }
                    if ui.button("📂 Im Explorer zeigen").clicked() {
                        action = Some(Action::Reveal(pw.path.clone()));
                    }
                    if ui.button("📋 Pfad kopieren").clicked() {
                        ui.ctx().copy_text(pw.path.clone());
                    }
                });
            });
        if !open {
            self.props = None;
        }
        if let Some(a) = action {
            self.deferred.push(a);
        }
    }
}
