//! Duplikat-Ansicht: Suche starten, Gruppen identischer bzw. ähnlicher Fotos
//! prüfen, pro Gruppe das zu behaltende Foto wählen und die übrigen in den
//! Papierkorb legen, verschieben oder taggen.

use super::theme::{self, primary_button, section};
use super::*;
use eframe::egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke};
use phototool::duplicates::{self, DupGroup, DupKind, DupOptions, DupProgress};
use phototool::util::human_bytes;

const THUMB: f32 = 150.0;
const ROW_H: f32 = THUMB + 92.0;

type DupHandle = JoinHandle<Result<Vec<DupGroup>, String>>;

#[derive(Default)]
pub struct DupState {
    pub groups: Vec<DupGroup>,
    /// Gruppe → zu behaltendes Foto
    pub keep: HashMap<usize, i64>,
    pub searched: bool,
    pub job: Option<(Arc<DupProgress>, DupHandle)>,
    pub opts: Option<DupOptions>,
}

impl DupState {
    fn opts(&mut self) -> &mut DupOptions {
        self.opts.get_or_insert_with(DupOptions::default)
    }
}

impl App {
    pub(super) fn start_duplicate_search(&mut self) {
        if self.dups.job.is_some() {
            return;
        }
        let opts = *self.dups.opts();
        let progress = Arc::new(DupProgress::default());
        let p = progress.clone();
        let (db_path, thumbs) = (self.lib.db_path(), self.lib.thumbs_dir());
        let handle = std::thread::spawn(move || {
            let mut db = Db::open(&db_path).map_err(|e| format!("{e:#}"))?;
            let cache = ThumbCache::new(thumbs);
            duplicates::find_duplicates(&mut db, &cache, opts, &p).map_err(|e| format!("{e:#}"))
        });
        self.dups.job = Some((progress, handle));
        self.view = ViewMode::Duplicates;
    }

    pub(super) fn poll_dups(&mut self, ctx: &egui::Context) {
        let finished = self.dups.job.as_ref().is_some_and(|(_, h)| h.is_finished());
        if !finished {
            if self.dups.job.is_some() {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
            return;
        }
        let (_, h) = self.dups.job.take().expect("vorhanden");
        match h.join() {
            Ok(Ok(groups)) => {
                let ids: Vec<i64> = groups.iter().flat_map(|g| g.ids.iter().copied()).collect();
                self.ensure_meta(&ids);
                self.dups.keep = groups
                    .iter()
                    .enumerate()
                    .map(|(i, g)| (i, self.best_of(&g.ids)))
                    .collect();
                let n: usize = groups.iter().map(|g| g.ids.len() - 1).sum();
                self.notify(format!(
                    "Duplikatsuche fertig: {} Gruppen, {} überzählige Fotos",
                    fmt_count(groups.len() as u64),
                    fmt_count(n as u64)
                ));
                self.dups.groups = groups;
                self.dups.searched = true;
            }
            Ok(Err(e)) => self.notify_err(e),
            Err(_) => self.notify_err("Duplikatsuche abgestürzt"),
        }
    }

    /// Bestes Foto einer Gruppe: höchste Auflösung, dann größte Datei, dann ältestes Datum, dann kürzester Pfad.
    fn best_of(&self, ids: &[i64]) -> i64 {
        ids.iter()
            .copied()
            .max_by(|a, b| {
                let (ma, mb) = (self.meta.get(a), self.meta.get(b));
                let px = |m: Option<&Photo>| {
                    m.and_then(|m| Some(m.width? as u64 * m.height? as u64))
                        .unwrap_or(0)
                };
                px(ma)
                    .cmp(&px(mb))
                    .then(ma.map(|m| m.size).cmp(&mb.map(|m| m.size)))
                    .then(mb.map(|m| m.date.clone()).cmp(&ma.map(|m| m.date.clone())))
                    .then(mb.map(|m| m.path.len()).cmp(&ma.map(|m| m.path.len())))
            })
            .unwrap_or(ids[0])
    }

    /// Alle Fotos, die nicht behalten werden.
    pub(super) fn dup_marked(&self) -> Vec<i64> {
        self.dups
            .groups
            .iter()
            .enumerate()
            .flat_map(|(i, g)| {
                let keep = self.dups.keep.get(&i).copied();
                g.ids.iter().copied().filter(move |id| Some(*id) != keep)
            })
            .collect()
    }

    /// Entfernt gelöschte/verschobene Fotos aus den Ergebnissen.
    pub(super) fn dup_forget(&mut self, removed: &HashSet<i64>) {
        let old = std::mem::take(&mut self.dups.groups);
        let old_keep = std::mem::take(&mut self.dups.keep);
        for (i, mut g) in old.into_iter().enumerate() {
            g.ids.retain(|id| !removed.contains(id));
            if g.ids.len() > 1 {
                let k = old_keep
                    .get(&i)
                    .copied()
                    .filter(|k| g.ids.contains(k))
                    .unwrap_or(g.ids[0]);
                self.dups.keep.insert(self.dups.groups.len(), k);
                self.dups.groups.push(g);
            }
        }
    }

    pub(super) fn dup_view(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let v = ui.visuals().clone();
        // ---- Laufende Suche
        if let Some((p, _)) = &self.dups.job {
            let p = p.clone();
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.3);
                ui.label(RichText::new("// DUPLIKATSUCHE LÄUFT").monospace().weak());
                let (total, done) = (
                    p.total.load(Ordering::Relaxed),
                    p.done.load(Ordering::Relaxed),
                );
                let text = match p.phase.load(Ordering::Relaxed) {
                    duplicates::PHASE_FILES => format!(
                        "Dateien mit gleicher Größe vergleichen … {} / {}",
                        fmt_count(done),
                        fmt_count(total)
                    ),
                    duplicates::PHASE_IMAGES => format!(
                        "Bild-Fingerabdrücke berechnen … {} / {}",
                        fmt_count(done),
                        fmt_count(total)
                    ),
                    duplicates::PHASE_COMPARE => {
                        format!("{} Fingerabdrücke vergleichen …", fmt_count(total))
                    }
                    _ => "Vorbereiten …".into(),
                };
                ui.label(RichText::new(text).size(16.0));
                ui.add(
                    egui::ProgressBar::new(done as f32 / total.max(1) as f32).desired_width(420.0),
                );
                if ui.button("Abbrechen").clicked() {
                    p.cancel.store(true, Ordering::Relaxed);
                }
                ui.label(
                    RichText::new(
                        "Hashes werden gespeichert – ein späterer Lauf geht deutlich schneller.",
                    )
                    .weak()
                    .size(12.0),
                );
            });
            return;
        }

        // ---- Optionen + Start
        let opts = *self.dups.opts();
        let mut new_opts = opts;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("DUPLIKATE //").monospace().strong());
            ui.checkbox(&mut new_opts.identical, "Identische Dateien")
                .on_hover_text(
                    "Bit-für-Bit gleiche Dateien (gleiche Größe + gleicher Inhalts-Hash)",
                );
            ui.checkbox(&mut new_opts.similar, "Ähnliche Bilder")
                .on_hover_text("Verkleinerte, neu gespeicherte oder leicht bearbeitete Kopien");
            ui.add_enabled(
                new_opts.similar,
                egui::Slider::new(&mut new_opts.max_distance, 0..=8).text("Toleranz"),
            )
            .on_hover_text(
                "0 = nur praktisch gleiche Bilder · 8 = auch deutlicher bearbeitete Varianten",
            );
            let label = if self.dups.searched {
                "NEU SUCHEN"
            } else {
                "SUCHE STARTEN"
            };
            if ui
                .add_enabled(
                    new_opts.identical || new_opts.similar,
                    primary_button(label),
                )
                .clicked()
            {
                actions.push(Action::StartDuplicateSearch);
            }
        });
        if new_opts != opts {
            *self.dups.opts() = new_opts;
        }
        if !self.dups.searched {
            ui.add_space(30.0);
            ui.label("Durchsucht die gesamte Bibliothek nach doppelten Fotos.");
            ui.label(RichText::new("• Identisch: nur Dateien mit gleicher Größe werden gelesen und gehasht – bei vielen TB nur ein Bruchteil.").weak());
            ui.label(RichText::new("• Ähnlich: nutzt die Thumbnails; fehlende werden dabei erzeugt (am schnellsten nach `phototool thumbs`).").weak());
            return;
        }

        // ---- Zusammenfassung + Aktionen
        let marked = self.dup_marked();
        self.ensure_meta(&marked);
        let bytes: u64 = marked
            .iter()
            .filter_map(|i| self.meta.get(i))
            .map(|m| m.size)
            .sum();
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} GRUPPEN · {} ÜBERZÄHLIG · {} EINSPARBAR",
                    fmt_count(self.dups.groups.len() as u64),
                    fmt_count(marked.len() as u64),
                    human_bytes(bytes)
                ))
                .monospace()
                .color(v.strong_text_color()),
            );
            ui.separator();
            let any = !marked.is_empty();
            if ui
                .add_enabled(any, egui::Button::new("🗑 Überzählige in Papierkorb …"))
                .clicked()
            {
                actions.push(Action::AskTrash(marked.clone()));
            }
            if ui
                .add_enabled(any, egui::Button::new("📦 Überzählige verschieben …"))
                .clicked()
            {
                actions.push(Action::AskExport(
                    ExportSource::Photos(marked.clone()),
                    ExportMode::Move,
                ));
            }
            if ui
                .add_enabled(any, egui::Button::new("# Als „Duplikat“ taggen"))
                .clicked()
            {
                actions.push(Action::TagPhotos(marked.clone(), "Duplikat".into()));
            }
            if ui
                .add_enabled(any, egui::Button::new("✔ Im Raster auswählen"))
                .on_hover_text("Überzählige Fotos als Auswahl übernehmen")
                .clicked()
            {
                self.selection = marked.iter().copied().collect();
                self.sel_gen += 1;
                self.view = ViewMode::Grid;
            }
        });
        if self.dups.groups.is_empty() {
            ui.add_space(30.0);
            ui.label(
                RichText::new("[ KEINE DUPLIKATE GEFUNDEN ]")
                    .size(20.0)
                    .strong(),
            );
            return;
        }
        ui.label(RichText::new("Klick auf ein Foto = dieses behalten (gelb). Rot markierte werden bei den Aktionen oben berücksichtigt.").weak().size(12.0));
        ui.add_space(4.0);

        // ---- Gruppen (virtualisiert)
        let n = self.dups.groups.len();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, ROW_H, n, |ui, range| {
                let ids: Vec<i64> = range
                    .clone()
                    .flat_map(|i| self.dups.groups[i].ids.clone())
                    .collect();
                self.ensure_meta(&ids);
                let wanted: Vec<(i64, u32)> = ids
                    .iter()
                    .copied()
                    .filter(|id| !self.textures.contains_key(id) && !self.failed.contains(id))
                    .map(|id| (id, phototool::thumbs::THUMB_SIZE))
                    .collect();
                self.update_wanted(wanted);
                for gi in range {
                    self.dup_row(ui, gi);
                }
            });
    }

    fn dup_row(&mut self, ui: &mut egui::Ui, gi: usize) {
        let g = self.dups.groups[gi].clone();
        let keep = self.dups.keep.get(&gi).copied();
        let v = ui.visuals().clone();
        let (row, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_H - 8.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(row, 0.0, v.panel_fill);
        p.rect_stroke(
            row,
            0.0,
            Stroke::new(1.0_f32, theme::line(&v)),
            egui::StrokeKind::Inside,
        );
        // Kennfeld links
        let key = Rect::from_min_size(row.min, vec2(28.0, row.height()));
        let (kc, label) = match g.kind {
            DupKind::Identical => (theme::accent(), "IDENTISCH".to_string()),
            DupKind::Similar(d) => (theme::INK, format!("ÄHNLICH Δ{d}")),
        };
        p.rect_filled(key, 0.0, kc);
        let fg = if g.kind == DupKind::Identical {
            theme::on_accent()
        } else {
            theme::accent()
        };
        // senkrechte Beschriftung Buchstabe für Buchstabe
        for (i, ch) in label.chars().enumerate() {
            p.text(
                pos2(key.center().x, key.top() + 12.0 + i as f32 * 13.0),
                Align2::CENTER_CENTER,
                ch,
                FontId::monospace(10.5),
                fg,
            );
        }
        let mut x = key.right() + 10.0;
        for id in &g.ids {
            if x + THUMB > row.right() {
                p.text(
                    pos2(x, row.center().y),
                    Align2::LEFT_CENTER,
                    format!("+{}", g.ids.len()),
                    FontId::monospace(12.0),
                    v.weak_text_color(),
                );
                break;
            }
            let cell = Rect::from_min_size(pos2(x, row.top() + 8.0), vec2(THUMB, THUMB));
            let resp = ui.interact(cell, ui.id().with(("dup", gi, id)), Sense::click());
            p.rect_filled(cell, 0.0, theme::tile(&v));
            if let Some((t, used)) = self.textures.get_mut(id) {
                *used = self.frame_no;
                let ts = t.size_vec2();
                let s = (cell.width() / ts.x).min(cell.height() / ts.y);
                let r = Rect::from_center_size(cell.center(), ts * s);
                egui::Image::new((t.id(), r.size())).paint_at(ui, r);
            } else {
                theme::hatch(&p, cell, theme::line(&v), 9.0);
            }
            let is_keep = keep == Some(*id);
            if is_keep {
                p.rect_stroke(
                    cell,
                    0.0,
                    Stroke::new(4.0_f32, theme::accent()),
                    egui::StrokeKind::Inside,
                );
                let b = Rect::from_min_size(cell.left_top(), vec2(72.0, 18.0));
                p.rect_filled(b, 0.0, theme::accent());
                p.text(
                    b.center(),
                    Align2::CENTER_CENTER,
                    "BEHALTEN",
                    FontId::monospace(10.0),
                    theme::on_accent(),
                );
            } else {
                p.rect_filled(cell, 0.0, Color32::from_rgba_unmultiplied(200, 30, 30, 40));
                p.rect_stroke(
                    cell,
                    0.0,
                    Stroke::new(2.0_f32, Color32::from_rgb(220, 50, 50)),
                    egui::StrokeKind::Inside,
                );
                let b = Rect::from_min_size(cell.left_top(), vec2(76.0, 18.0));
                p.rect_filled(b, 0.0, Color32::from_rgb(220, 50, 50));
                p.text(
                    b.center(),
                    Align2::CENTER_CENTER,
                    "ENTFERNEN",
                    FontId::monospace(10.0),
                    Color32::WHITE,
                );
            }
            if resp.hovered() {
                theme::corner_brackets(
                    &p,
                    cell.shrink(3.0),
                    12.0,
                    Stroke::new(2.0_f32, v.strong_text_color()),
                );
            }
            if let Some(m) = self.meta.get(id) {
                let mut y = cell.bottom() + 6.0;
                let lines = [
                    match (m.width, m.height) {
                        (Some(w), Some(h)) => format!("{w}×{h} · {}", human_bytes(m.size)),
                        _ => human_bytes(m.size),
                    },
                    m.date.clone(),
                    m.dir.clone(),
                ];
                for (li, l) in lines.iter().enumerate() {
                    let col = if li == 0 {
                        v.strong_text_color()
                    } else {
                        v.weak_text_color()
                    };
                    let gal = theme::elide(ui, l, FontId::monospace(10.0), col, THUMB);
                    p.galley(pos2(cell.left(), y), gal, col);
                    y += 14.0;
                }
                let path = m.path.clone();
                let mid = m.id;
                resp.clone()
                    .on_hover_text(format!(
                        "{path}\nKlick: dieses Foto behalten · Rechtsklick: weitere Aktionen"
                    ))
                    .context_menu(|ui| {
                        if ui.button("📂 Im Explorer zeigen").clicked() {
                            self.deferred.push(Action::Reveal(path.clone()));
                            ui.close_menu();
                        }
                        if ui.button("ℹ Eigenschaften").clicked() {
                            self.deferred.push(Action::OpenProps(mid));
                            ui.close_menu();
                        }
                    });
            }
            if resp.clicked() {
                self.dups.keep.insert(gi, *id);
            }
            x += THUMB + 10.0;
        }
        let _ = section;
    }
}
