//! Schnellsuche für Kategorien: Strg+K, in der Übersicht wie in der Einzelansicht.
//!
//! Tippen filtert Haupt- und Unterkategorien, Enter schaltet die markierte für
//! die gewählten Fotos (bzw. das angezeigte) um. Gibt es keinen passenden Namen, legt Enter die
//! Eingabe als Unterkategorie an (auch „Tiere/Katze“).

use super::*;
use eframe::egui::{vec2, Align2, Color32, FontId, RichText, Sense, Stroke};
use theme::cat_color;

/// Zustand der offenen Schnellsuche.
#[derive(Default)]
pub struct CatPick {
    query: String,
    sel: usize,
    /// Markierung per Tastatur bewegt: in den sichtbaren Bereich scrollen
    scroll: bool,
}

#[derive(Clone, PartialEq, Debug)]
enum Entry {
    Cat(i64),
    Sub(i64),
    Create(String),
}

/// Höchstens so viele Treffer anzeigen
const MAX_ROWS: usize = 60;

/// Treffer für `query` (leer = alles), beste zuerst.
fn matches(query: &str, cats: &[Category], tags: &[Tag]) -> Vec<Entry> {
    let q = query.trim().trim_start_matches('#').trim().to_lowercase();
    let cat_name = |id: i64| {
        cats.iter()
            .find(|c| c.id == id)
            .map(|c| c.name.to_lowercase())
            .unwrap_or_default()
    };
    // „tiere/kat“: Hauptkategorie enthält „tiere“, Unterkategorie „kat“
    let (pq, sq) = match q.split_once('/') {
        Some((p, s)) => (Some(p.trim().to_string()), s.trim().to_string()),
        None => (None, q.clone()),
    };
    // Rang: 0 = beginnt mit, 1 = Wortanfang, 2 = enthält
    let rank = |name: &str, q: &str| -> Option<u8> {
        if q.is_empty() {
            return Some(0);
        }
        let n = name.to_lowercase();
        if n.starts_with(q) {
            Some(0)
        } else if n
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w.starts_with(q))
        {
            Some(1)
        } else if n.contains(q) {
            Some(2)
        } else {
            None
        }
    };
    // (Rang, Art: Kategorie vor Unterkategorie, -Anzahl, Eintrag)
    let mut hits: Vec<(u8, u8, std::cmp::Reverse<u64>, usize, Entry)> = Vec::new();
    if pq.is_none() {
        for (i, c) in cats.iter().enumerate() {
            if let Some(r) = rank(&c.name, &q) {
                hits.push((r, 0, std::cmp::Reverse(c.count), i, Entry::Cat(c.id)));
            }
        }
    }
    for (i, t) in tags.iter().enumerate() {
        let parent = t.parent.map(cat_name).unwrap_or_default();
        let r = match &pq {
            Some(p) => {
                if !parent.contains(p.as_str()) {
                    continue;
                }
                rank(&t.name, &sq)
            }
            // Auch über den Namen der Hauptkategorie finden („tiere“ → alle Tiere)
            None => rank(&t.name, &q).or_else(|| rank(&parent, &q).map(|_| 3)),
        };
        if let Some(r) = r {
            hits.push((r, 1, std::cmp::Reverse(t.count), i, Entry::Sub(t.id)));
        }
    }
    if q.is_empty() {
        // Ohne Eingabe: Reihenfolge wie in der Seitenleiste
        hits.sort_by_key(|h| (h.1, h.3));
    } else {
        hits.sort_by_key(|h| (h.0, h.1, h.2));
    }
    let mut out: Vec<Entry> = hits.into_iter().map(|h| h.4).take(MAX_ROWS).collect();
    // Neu anlegen, wenn es den Namen so noch nicht gibt
    if !q.is_empty() {
        let leaf = sq.as_str();
        let exists = !leaf.is_empty()
            && (tags.iter().any(|t| {
                t.name.to_lowercase() == leaf
                    && pq
                        .as_deref()
                        .is_none_or(|p| t.parent.map(cat_name).unwrap_or_default() == p)
            }) || (pq.is_none() && cats.iter().any(|c| c.name.to_lowercase() == leaf)));
        if !exists && !leaf.is_empty() {
            out.push(Entry::Create(
                query.trim().trim_start_matches('#').trim().to_string(),
            ));
        }
    }
    out
}

impl App {
    /// Strg+K: Schnellsuche öffnen bzw. wieder schließen.
    pub(super) fn toggle_cat_picker(&mut self) {
        if self.catpick.is_some() {
            self.catpick = None;
        } else if self.targets().is_empty() {
            self.notify_err("Erst ein Foto auswählen, dann Strg+K");
        } else {
            self.catpick = Some(CatPick::default());
        }
    }

    /// Die Schnellsuche als schwebendes Feld oben in der Mitte.
    pub(super) fn cat_picker(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.catpick.is_none() {
            return;
        }
        let targets = self.targets();
        let n = targets.len();
        if n == 0 {
            self.catpick = None;
            return;
        }
        // Bei sehr großer Auswahl keine Einzelstände laden (wie im Info-Bereich)
        let inspect = n <= INSPECT_LIMIT;
        if inspect {
            self.ensure_meta(&targets);
        }
        let metas: Vec<&Photo> = if inspect {
            targets.iter().filter_map(|id| self.meta.get(id)).collect()
        } else {
            Vec::new()
        };
        let have_cat = |id: i64| metas.iter().filter(|m| m.categories.contains(&id)).count();
        let have_sub = |id: i64| metas.iter().filter(|m| m.tags.contains(&id)).count();

        let Some(st) = self.catpick.as_mut() else {
            return;
        };
        let list = matches(&st.query, &self.categories, &self.tags);

        // Tasten vor dem Textfeld abfangen, damit es den Fokus behält
        let (esc, down, up, enter_more, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::SHIFT, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        if esc {
            self.catpick = None;
            return;
        }
        if down && !list.is_empty() {
            st.sel = (st.sel + 1) % list.len();
            st.scroll = true;
        }
        if up && !list.is_empty() {
            st.sel = (st.sel + list.len() - 1) % list.len();
            st.scroll = true;
        }
        st.sel = st.sel.min(list.len().saturating_sub(1));

        let v = ctx.style().visuals.clone();
        let mut chosen: Option<(Entry, bool)> = None;
        if (enter || enter_more) && !list.is_empty() {
            chosen = Some((list[st.sel].clone(), enter_more));
        }

        let width = 440.0;
        let screen = ctx.screen_rect();
        let area = egui::Area::new(egui::Id::new("cat_picker"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(
                screen.center().x - width / 2.0,
                screen.top() + 90.0,
            ))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("KATEGORIE ZUWEISEN")
                                    .monospace()
                                    .size(10.5)
                                    .weak(),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} {}",
                                            fmt_count(n as u64),
                                            if n == 1 { "Foto" } else { "Fotos" }
                                        ))
                                        .monospace()
                                        .size(10.5)
                                        .weak(),
                                    );
                                },
                            );
                        });
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut st.query)
                                .id(egui::Id::new("cat_picker_input"))
                                .hint_text("Kategorie suchen … (Tiere/Katze legt neu an)")
                                .desired_width(f32::INFINITY),
                        );
                        resp.request_focus();
                        if resp.changed() {
                            st.sel = 0;
                        }
                        ui.add_space(4.0);
                        if list.is_empty() {
                            ui.label(
                                RichText::new(
                                    if self.categories.is_empty() && self.tags.is_empty() {
                                        "Noch keine Kategorien angelegt – Namen eingeben und Enter."
                                    } else {
                                        "Keine Kategorie gefunden."
                                    },
                                )
                                .weak()
                                .size(12.5),
                            );
                        }
                        egui::ScrollArea::vertical()
                            .max_height(340.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                for (i, e) in list.iter().enumerate() {
                                    let (rect, r) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 26.0),
                                        Sense::click(),
                                    );
                                    if r.hovered()
                                        && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO)
                                    {
                                        st.sel = i;
                                    }
                                    if i == st.sel {
                                        ui.painter().rect_filled(
                                            rect,
                                            3.0,
                                            v.selection.bg_fill.gamma_multiply(0.55),
                                        );
                                        if st.scroll {
                                            r.scroll_to_me(None);
                                        }
                                    }
                                    let (col, have, name, parent, extra) = match e {
                                        Entry::Cat(id) => {
                                            let c = self.categories.iter().find(|c| c.id == *id);
                                            (
                                                cat_color(*id),
                                                have_cat(*id),
                                                c.map(|c| c.name.clone()).unwrap_or_default(),
                                                String::new(),
                                                c.and_then(|c| c.hotkey)
                                                    .map(|k| format!("Taste {k}"))
                                                    .unwrap_or_default(),
                                            )
                                        }
                                        Entry::Sub(id) => {
                                            let t = self.tags.iter().find(|t| t.id == *id);
                                            let p = t.and_then(|t| t.parent);
                                            (
                                                p.map(cat_color).unwrap_or(v.weak_text_color()),
                                                have_sub(*id),
                                                t.map(|t| t.name.clone()).unwrap_or_default(),
                                                p.and_then(|p| {
                                                    self.categories.iter().find(|c| c.id == p)
                                                })
                                                .map(|c| format!("{} › ", c.name))
                                                .unwrap_or_default(),
                                                "Unterkategorie".into(),
                                            )
                                        }
                                        Entry::Create(q) => (
                                            theme::accent(),
                                            0,
                                            format!("„{q}“ neu anlegen"),
                                            "➕ ".into(),
                                            "Unterkategorie".into(),
                                        ),
                                    };
                                    // Kästchen: voll = alle Fotos, halb = einige, leer = keins
                                    let b = egui::Rect::from_center_size(
                                        egui::pos2(rect.left() + 14.0, rect.center().y),
                                        vec2(11.0, 11.0),
                                    );
                                    let p = ui.painter();
                                    if !matches!(e, Entry::Create(_)) {
                                        if n > 0 && have == n {
                                            p.rect_filled(b, 2.0, col);
                                        } else if have > 0 {
                                            p.rect_filled(
                                                egui::Rect::from_min_max(
                                                    b.min,
                                                    egui::pos2(b.center().x, b.max.y),
                                                ),
                                                0.0,
                                                col,
                                            );
                                        }
                                        p.rect_stroke(
                                            b,
                                            2.0,
                                            Stroke::new(1.2_f32, col),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let font = FontId::proportional(14.0);
                                    let x = rect.left() + 30.0;
                                    let pg =
                                        p.layout_no_wrap(parent, font.clone(), v.weak_text_color());
                                    let pw = pg.size().x;
                                    p.galley(
                                        egui::pos2(x, rect.center().y - pg.size().y / 2.0),
                                        pg,
                                        Color32::PLACEHOLDER,
                                    );
                                    p.text(
                                        egui::pos2(x + pw, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        name,
                                        font,
                                        v.strong_text_color(),
                                    );
                                    let extra = if have > 0 && have < n {
                                        format!("{have}/{n}  ·  {extra}")
                                    } else {
                                        extra
                                    };
                                    p.text(
                                        egui::pos2(rect.right() - 8.0, rect.center().y),
                                        Align2::RIGHT_CENTER,
                                        extra,
                                        FontId::monospace(10.5),
                                        v.weak_text_color(),
                                    );
                                    if r.clicked() {
                                        chosen = Some((e.clone(), true));
                                    }
                                }
                            });
                        st.scroll = false;
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Enter: anwenden  ·  Umschalt+Enter: weitere  ·  Esc: schließen",
                            )
                            .weak()
                            .size(11.5),
                        );
                    });
            });
        let clicked_outside = area.response.clicked_elsewhere();

        if let Some((e, keep)) = chosen {
            actions.push(match e {
                Entry::Cat(id) => Action::ToggleCategory(id),
                Entry::Sub(id) => Action::ToggleTag(id),
                Entry::Create(q) => Action::AddTag(q),
            });
            if keep {
                if let Some(st) = self.catpick.as_mut() {
                    st.query.clear();
                    st.sel = 0;
                }
            } else {
                self.catpick = None;
            }
        } else if clicked_outside {
            self.catpick = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(id: i64, name: &str, count: u64) -> Category {
        Category {
            id,
            name: name.into(),
            hotkey: None,
            count,
        }
    }
    fn tag(id: i64, name: &str, parent: Option<i64>, count: u64) -> Tag {
        Tag {
            id,
            name: name.into(),
            count,
            parent,
        }
    }

    #[test]
    fn finds_and_ranks() {
        let cats = vec![
            cat(1, "Motorsport", 5),
            cat(2, "Tiere", 9),
            cat(3, "Autos", 3),
        ];
        let tags = vec![
            tag(10, "BMW", Some(3), 4),
            tag(11, "Katze", Some(2), 7),
            tag(12, "Formel 1", Some(1), 2),
            tag(13, "Motorrad", None, 1),
        ];
        // Leere Eingabe: erst Kategorien, dann Unterkategorien
        let all = matches("", &cats, &tags);
        assert_eq!(all.len(), 7);
        assert_eq!(all[0], Entry::Cat(1));
        // „mot“: Motorsport (Kategorie) vor Motorrad (Unterkategorie)
        let m = matches("mot", &cats, &tags);
        assert_eq!(m[0], Entry::Cat(1));
        assert_eq!(m[1], Entry::Sub(13));
        // Über die Hauptkategorie: „tiere“ findet auch Katze, aber nach Tiere
        let t = matches("Tiere", &cats, &tags);
        assert_eq!(t, vec![Entry::Cat(2), Entry::Sub(11)]);
        // Wortanfang: „1“ findet „Formel 1“, dazu Neu anlegen
        let f = matches("1", &cats, &tags);
        assert_eq!(f[0], Entry::Sub(12));
        // „tiere/hund“ gibt es nicht → anlegen
        let h = matches("Tiere/Hund", &cats, &tags);
        assert_eq!(h, vec![Entry::Create("Tiere/Hund".into())]);
        // „autos/bmw“ gibt es schon → kein Anlegen
        let b = matches("autos/bm", &cats, &tags);
        assert_eq!(b[0], Entry::Sub(10));
        assert!(!matches("autos/bmw", &cats, &tags)
            .iter()
            .any(|e| matches!(e, Entry::Create(_))));
        assert!(!matches("bmw", &cats, &tags)
            .iter()
            .any(|e| matches!(e, Entry::Create(_))));
    }
}
