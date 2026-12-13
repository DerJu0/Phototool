//! Darstellung: Werkzeugleiste mit Suche, Seitenleiste, Raster, Einzelansicht,
//! Info-Bereich, Statusleiste und Dialoge.

use super::theme::{self, cat_color, chip, nav_item, section, NavItem};
use super::*;
use eframe::egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Rect, RichText,
    Sense, Stroke,
};
use phototool::search;
use phototool::thumbs::{THUMB_LARGE, THUMB_SIZE};
use phototool::util::{human_bytes, sanitize_filename};

const HOTKEY_HELP: [(&str, &str); 22] = [
    ("1 – 9", "Kategorie umschalten"),
    ("Strg + K", "Kategorie suchen und zuweisen"),
    ("0", "Alle Kategorien entfernen"),
    ("Strg + 0 – 5", "Sterne vergeben"),
    ("Alt + 0 – 5", "Farbmarke (Rot, Gelb, Grün, Blau, Violett)"),
    ("C", "Auswahl vergleichen (2–4 Fotos)"),
    ("E", "RAW-Datei zum Foto bearbeiten"),
    ("Mausrad  ·  + / −", "Einzelansicht: zoomen"),
    ("Z  ·  Doppelklick", "Einzelansicht: Einpassen ↔ 100 %"),
    ("Ziehen", "Einzelansicht: Ausschnitt verschieben"),
    ("T", "Unterkategorie zuordnen (z. B. Tiere/Katze)"),
    ("Strg + F  oder  /", "Bibliothek durchsuchen"),
    ("I", "Info-Bereich ein/aus"),
    ("Pfeiltasten", "Navigieren"),
    ("Umschalt + Pfeile", "Auswahl erweitern"),
    ("Strg + Klick", "Einzeln (ab)wählen"),
    ("Strg + A", "Alles auswählen"),
    ("Enter / Leertaste", "Einzelansicht"),
    ("Esc", "Zurück / Auswahl aufheben"),
    ("Bild ↑ / Bild ↓", "Seitenweise blättern"),
    ("F5", "Aktualisieren"),
    ("F1", "Diese Hilfe"),
];

/// Befehle der Zoom-Leiste in der Einzelansicht.
#[derive(Clone, Copy)]
enum ZoomCmd {
    By(f32),
    Fit,
    OneToOne,
}

/// Eingabefeld zum Umbenennen in der Seitenleiste. Fokus wird nur einmal
/// angefordert, damit Enter, Tab und Klick daneben das Feld verlassen können.
/// Enter/Klick daneben übernimmt, Esc bricht ab.
fn rename_field(ui: &mut egui::Ui, text: &mut String, focus: &mut bool, actions: &mut Vec<Action>) {
    let resp = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width()));
    if std::mem::take(focus) {
        resp.request_focus();
        return;
    }
    if resp.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            actions.push(Action::CancelRename);
        } else {
            actions.push(Action::FinishRename);
        }
    } else if !resp.has_focus() && !resp.hovered() && ui.input(|i| i.pointer.any_pressed()) {
        // Feld hatte nie den Fokus (z. B. Menü schloss gerade) – Klick daneben beendet trotzdem
        actions.push(Action::FinishRename);
    }
}

/// Bereiche der Seitenleiste in Standard-Reihenfolge: (Schlüssel, Name).
/// Reihenfolge und Sichtbarkeit legt der Nutzer fest; „Bibliothek“ bleibt immer sichtbar.
pub(super) const SIDE_SECTIONS: [(&str, &str); 8] = [
    ("library", "Bibliothek"),
    ("categories", "Kategorien"),
    ("rating", "Bewertung (Sterne & Farben)"),
    ("format", "Format (Quer/Hoch)"),
    ("places", "Orte"),
    ("calendar", "Kalender"),
    ("roots", "Ordner"),
    ("years", "Jahre"),
];

/// Gespeicherte Reihenfolge („roots,categories,…“) bereinigen: Unbekanntes und
/// Doppeltes fällt weg, fehlende (z. B. neu hinzugekommene) Bereiche kommen ans Ende.
pub(super) fn side_order_from(s: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for k in s.split(',').map(str::trim) {
        if SIDE_SECTIONS.iter().any(|(key, _)| *key == k) && !v.iter().any(|x| x == k) {
            v.push(k.to_string());
        }
    }
    for (key, _) in SIDE_SECTIONS {
        if !v.iter().any(|x| x == key) {
            v.push(key.to_string());
        }
    }
    v
}

/// Überschrift eines Bereichs, wie sie in der Seitenleiste steht.
fn side_title(key: &str) -> &'static str {
    match key {
        "rating" => "Bewertung",
        "format" => "Format",
        k => side_label(k),
    }
}

fn side_label(key: &str) -> &'static str {
    SIDE_SECTIONS
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, l)| *l)
        .unwrap_or("")
}

/// `key` vor `target` einsortieren (`None` = ans Ende).
pub(super) fn move_before(order: &mut Vec<String>, key: &str, target: Option<&str>) {
    if target == Some(key) {
        return;
    }
    let Some(from) = order.iter().position(|k| k == key) else {
        return;
    };
    let item = order.remove(from);
    let at = target
        .and_then(|t| order.iter().position(|k| k == t))
        .unwrap_or(order.len());
    order.insert(at, item);
}

/// `key` um eine Stelle unter den sichtbaren Bereichen verschieben (−1 = hoch, +1 = runter).
/// Ausgeblendete Bereiche behalten ihren Platz.
pub(super) fn move_step(order: &mut [String], visible: &[String], key: &str, delta: isize) {
    let Some(vi) = visible.iter().position(|k| k == key) else {
        return;
    };
    let ni = vi as isize + delta;
    if ni < 0 || ni as usize >= visible.len() {
        return;
    }
    let other = &visible[ni as usize];
    let a = order.iter().position(|k| k == key);
    let b = order.iter().position(|k| k == other);
    if let (Some(a), Some(b)) = (a, b) {
        order.swap(a, b);
    }
}

pub(super) fn root_label(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

impl App {
    // ================================================================ Toolbar

    pub(super) fn toolbar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let frame =
            egui::Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(14, 9));
        egui::TopBottomPanel::top("toolbar")
            .frame(frame)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((self.logo.id(), vec2(30.0, 30.0))));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(
                            RichText::new("PHOTOTOOL")
                                .size(16.0)
                                .strong()
                                .color(ui.visuals().strong_text_color()),
                        );
                        // Kurzform in der Leiste („v1.2.0“), vollständige Version im Tooltip
                        let full = env!("APP_VERSION");
                        let short = full.split('+').next().unwrap_or(full);
                        ui.label(
                            RichText::new(format!("// FOTO-ARCHIV  v{short}"))
                                .monospace()
                                .size(9.5)
                                .color(ui.visuals().weak_text_color()),
                        )
                        .on_hover_text(format!("Phototool {full}"));
                    });
                    ui.add_space(14.0);
                    // Breite der rechten Gruppe stammt aus dem letzten Frame → nichts überlappt
                    let search_w =
                        (ui.available_width() - self.toolbar_right_w - 24.0).clamp(160.0, 640.0);
                    self.search_box(ui, search_w);
                    ui.add_space(6.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button("⚙", |ui| {
                            ui.label(RichText::new("DESIGN").size(11.0).weak());
                            for (t, label) in [
                                (ThemeChoice::System, "Wie System"),
                                (ThemeChoice::Dark, "Dunkel"),
                                (ThemeChoice::Light, "Hell"),
                            ] {
                                if ui.radio(self.theme == t, label).clicked() {
                                    self.set_theme(ui.ctx(), t);
                                    ui.close_menu();
                                }
                            }
                            ui.separator();
                            self.accent_picker(ui);
                            ui.separator();
                            ui.label(RichText::new("ANSICHT").size(11.0).weak());
                            let mut crop = self.crop_tiles;
                            if ui
                                .checkbox(&mut crop, "Kacheln füllen (zuschneiden)")
                                .changed()
                            {
                                self.crop_tiles = crop;
                                self.save_setting("crop", if crop { "1" } else { "0" });
                            }
                            ui.horizontal(|ui| {
                                ui.label("Hinweis-Einblendungen:");
                                for (m, label) in [(0u8, "Alle"), (1, "Nur Fehler"), (2, "Aus")] {
                                    if ui
                                        .radio(self.toast_mode == m, label)
                                        .on_hover_text("Meldungen stehen zusätzlich immer in der Statusleiste unten")
                                        .clicked()
                                    {
                                        self.toast_mode = m;
                                        if m == 2 {
                                            self.toasts.clear();
                                        } else if m == 1 {
                                            self.toasts.retain(|t| t.error);
                                        }
                                        self.save_setting("toasts", &m.to_string());
                                    }
                                }
                            });
                            ui.menu_button("Seitenleiste anpassen …", |ui| {
                                self.side_customize(ui)
                            });
                            ui.separator();
                            ui.label(RichText::new("SORTIEREN").size(11.0).weak());
                            let mut aa = self.auto_advance;
                            if ui
                                .checkbox(&mut aa, "Automatisch zum nächsten Foto springen")
                                .on_hover_text("Nach jeder Zuordnung an einem einzelnen Foto (Kategorie, Unterkategorie, Sterne, Farbe – per Klick oder Taste) wird das nächste Foto ausgewählt.")
                                .changed()
                            {
                                self.auto_advance = aa;
                                self.save_setting("auto_advance_v2", if aa { "1" } else { "0" });
                            }
                            ui.label(
                                RichText::new("   nach Hinzufügen/Entfernen, per Klick oder Taste")
                                    .size(11.0)
                                    .weak(),
                            );
                            ui.separator();
                            ui.label(RichText::new("BIBLIOTHEK").size(11.0).weak());
                            let mut watch = self.watcher.enabled();
                            if ui
                                .checkbox(&mut watch, "Ordner automatisch beobachten")
                                .on_hover_text("Neue, geänderte und gelöschte Fotos werden sofort übernommen – ohne Neuscan")
                                .changed()
                            {
                                self.watcher.set_enabled(watch);
                                self.save_setting("watch", if watch { "1" } else { "0" });
                            }
                            if ui
                                .button("📷 RAW-Dateien …")
                                .on_hover_text("RAW-Ordner verknüpfen und Bearbeitungsprogramm wählen")
                                .clicked()
                            {
                                actions.push(Action::OpenRawWindow);
                                ui.close_menu();
                            }
                            if ui
                                .button("🔄 Synchronisierung …")
                                .on_hover_text("Kategorien, Sterne & Orte über einen MariaDB-/MySQL-Server mit anderen PCs abgleichen")
                                .clicked()
                            {
                                actions.push(Action::OpenSyncWindow);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .button("💾 Daten & Speicherort …")
                                .on_hover_text("Datenbank exportieren/importieren, Speicherort ändern")
                                .clicked()
                            {
                                actions.push(Action::OpenDataWindow);
                                ui.close_menu();
                            }
                            if ui.button("📊 Statistiken …").clicked() {
                                actions.push(Action::OpenStats);
                                ui.close_menu();
                            }
                            if ui.button("⌨ Tastenkürzel & Suche (F1)").clicked() {
                                self.show_help = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            self.update_settings(ui);
                        })
                        .response
                        .on_hover_text("Einstellungen");
                        if ui
                            .selectable_label(self.show_inspector, "ℹ Info")
                            .on_hover_text("Info-Bereich ein/aus (I)")
                            .clicked()
                        {
                            self.show_inspector = !self.show_inspector;
                            let v = if self.show_inspector { "1" } else { "0" };
                            self.save_setting("inspector", v);
                        }
                        ui.separator();
                        let before = self.thumb_px;
                        ui.add(
                            egui::Slider::new(&mut self.thumb_px, 90.0..=420.0).show_value(false),
                        )
                        .on_hover_text("Kachelgröße");
                        if before != self.thumb_px && !ui.ctx().input(|i| i.pointer.any_down()) {
                            let v = format!("{:.0}", self.thumb_px);
                            self.save_setting("thumb_px", &v);
                        }
                        ui.label(RichText::new("🖼").weak());
                        let mut sort = self.filter.sort;
                        egui::ComboBox::from_id_salt("sort")
                            .selected_text(match sort {
                                SortOrder::DateAsc => "Älteste zuerst",
                                SortOrder::DateDesc => "Neueste zuerst",
                                SortOrder::Name => "Name",
                                SortOrder::Path => "Pfad",
                            })
                            .width(130.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut sort,
                                    SortOrder::DateAsc,
                                    "Älteste zuerst",
                                );
                                ui.selectable_value(
                                    &mut sort,
                                    SortOrder::DateDesc,
                                    "Neueste zuerst",
                                );
                                ui.selectable_value(&mut sort, SortOrder::Name, "Name");
                                ui.selectable_value(&mut sort, SortOrder::Path, "Pfad");
                            });
                        if sort != self.filter.sort {
                            actions.push(Action::SetFilter(Filter {
                                sort,
                                ..self.filter.clone()
                            }));
                        }
                        ui.add_space(10.0);
                        let plain = self.preview.is_none() && self.compare.is_none();
                        let map_on = self.view == ViewMode::Map && plain;
                        let dup_on = self.view == ViewMode::Duplicates && plain;
                        if ui
                            .selectable_label(dup_on, "⧉ Duplikate")
                            .on_hover_text("Identische und ähnliche Fotos finden")
                            .clicked()
                        {
                            actions.push(Action::SetView(ViewMode::Duplicates));
                        }
                        if ui
                            .selectable_label(map_on, "🌍 Karte")
                            .on_hover_text("Aufnahmeorte auf der Karte (M)")
                            .clicked()
                        {
                            actions.push(Action::SetView(ViewMode::Map));
                        }
                        if ui
                            .selectable_label(!map_on && !dup_on, "🖼 Fotos")
                            .on_hover_text("Fotoraster (M wechselt)")
                            .clicked()
                        {
                            actions.push(Action::SetView(ViewMode::Grid));
                            self.preview = None;
                            self.compare = None;
                        }
                        self.toolbar_right_w = ui.min_rect().width();
                    });
                });
                self.filter_chips(ui, actions);
                let r = ui.max_rect();
                let base = theme::line(ui.visuals());
                theme::signal_line(
                    ui.painter(),
                    r.left() - 14.0,
                    r.right() + 14.0,
                    r.bottom() + 8.0,
                    base,
                );
            });
    }

    /// Akzentfarbe: Farbfelder mit Vorgaben + freie Farbwahl.
    fn accent_picker(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("AKZENTFARBE").monospace().size(10.5).weak());
        let current = theme::accent();
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            ui.set_max_width(5.0 * 30.0);
            for (name, col) in theme::ACCENT_PRESETS {
                let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(r, 0.0, col);
                let active = col == current;
                let border = if active || resp.hovered() {
                    ui.visuals().strong_text_color()
                } else {
                    theme::line(ui.visuals())
                };
                p.rect_stroke(
                    r,
                    0.0,
                    Stroke::new(if active { 2.5_f32 } else { 1.0 }, border),
                    egui::StrokeKind::Outside,
                );
                if active {
                    p.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "✔",
                        FontId::proportional(13.0),
                        theme::on_color(col),
                    );
                }
                if resp.on_hover_text(name).clicked() {
                    chosen = Some(col);
                }
            }
        });
        ui.horizontal(|ui| {
            let mut c = current;
            egui::color_picker::color_edit_button_srgba(
                ui,
                &mut c,
                egui::color_picker::Alpha::Opaque,
            )
            .on_hover_text("Beliebige Farbe wählen");
            ui.label(
                RichText::new(format!("Eigene Farbe  {}", theme::accent_hex(current))).size(12.5),
            );
            if c != current {
                // Sofort anwenden; gespeichert wird, sobald die Maus losgelassen ist
                self.set_accent(ui.ctx(), c, false);
                self.accent_unsaved = true;
            }
        });
        if let Some(c) = chosen {
            self.set_accent(ui.ctx(), c, true);
        }
    }

    fn search_box(&mut self, ui: &mut egui::Ui, width: f32) {
        let ctx = ui.ctx().clone();
        let id = egui::Id::new("search");
        let v = ui.visuals().clone();
        let focused = ctx.memory(|m| m.has_focus(id));
        let stroke = if focused {
            Stroke::new(1.5_f32, v.strong_text_color())
        } else {
            Stroke::new(1.0_f32, theme::line(&v))
        };
        let frame = egui::Frame::default()
            .fill(v.extreme_bg_color)
            .stroke(stroke)
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin {
                left: 0,
                right: 8,
                top: 0,
                bottom: 0,
            });
        let inner = frame.show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                // Kennfeld links (Label-Paar wie „SUCHE | …“)
                let (key, _) = ui.allocate_exact_size(vec2(62.0, 30.0), Sense::hover());
                ui.painter().rect_filled(
                    key,
                    0.0,
                    if focused { theme::accent() } else { theme::INK },
                );
                ui.painter().text(
                    key.center(),
                    Align2::CENTER_CENTER,
                    "SUCHE",
                    FontId::monospace(11.0),
                    if focused {
                        theme::on_accent()
                    } else {
                        theme::accent()
                    },
                );
                let mut scope = self.filter.scope;
                egui::ComboBox::from_id_salt("scope")
                    .selected_text(
                        RichText::new(scope.label().to_uppercase())
                            .monospace()
                            .size(11.5)
                            .color(v.strong_text_color()),
                    )
                    .width(92.0)
                    .show_ui(ui, |ui| {
                        for s in SearchScope::ALL {
                            ui.selectable_value(&mut scope, s, s.label());
                        }
                    })
                    .response
                    .on_hover_text("Worin freie Suchwörter gesucht werden");
                if scope != self.filter.scope {
                    let f = Filter {
                        scope,
                        ..self.filter.clone()
                    };
                    self.set_filter(f);
                }
                ui.separator();

                // Tastatursteuerung der Vorschlagsliste – vor dem Textfeld abfangen
                let sugg = if focused && !self.search_popup_closed {
                    self.suggestions()
                } else {
                    Vec::new()
                };
                if focused && !sugg.is_empty() {
                    let (down, up, tab) = ctx.input_mut(|i| {
                        (
                            i.consume_key(Modifiers::NONE, Key::ArrowDown),
                            i.consume_key(Modifiers::NONE, Key::ArrowUp),
                            i.consume_key(Modifiers::NONE, Key::Tab),
                        )
                    });
                    if down {
                        self.search_sel = (self.search_sel + 1).min(sugg.len() - 1);
                        self.search_nav = true;
                    }
                    if up {
                        self.search_sel = self.search_sel.saturating_sub(1);
                        self.search_nav = true;
                    }
                    if tab {
                        let s = sugg[self.search_sel.min(sugg.len() - 1)].clone();
                        self.apply_suggestion(&ctx, &s);
                    }
                }

                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.search_text)
                        .id(id)
                        .frame(false)
                        .hint_text(
                            "Suchen …  z. B.  01.01.2026  kamera:sony  #natur  objektiv:50mm",
                        )
                        .desired_width(ui.available_width() - 28.0),
                );
                if self.focus_search {
                    self.focus_search = false;
                    resp.request_focus();
                }
                if resp.changed() {
                    self.search_dirty = Some(Instant::now());
                    self.search_popup_closed = false;
                    self.search_sel = 0;
                    self.search_nav = false;
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    if self.search_nav && !sugg.is_empty() {
                        let s = sugg[self.search_sel.min(sugg.len() - 1)].clone();
                        self.apply_suggestion(&ctx, &s);
                    } else {
                        self.apply_search();
                    }
                }
                if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.search_popup_closed = true;
                }
                if !self.search_text.is_empty()
                    && ui
                        .add(egui::Button::new("✖").frame(false))
                        .on_hover_text("Suche leeren")
                        .clicked()
                {
                    self.search_text.clear();
                    self.apply_search();
                }
            });
        });
        self.search_popup(&ctx, inner.response.rect, focused);
    }

    fn search_popup(&mut self, ctx: &egui::Context, anchor: Rect, focused: bool) {
        if !focused || self.search_popup_closed {
            return;
        }
        let sugg = self.suggestions();
        if sugg.is_empty() {
            return;
        }
        let mut chosen = None;
        egui::Area::new(egui::Id::new("search_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor.left_bottom() + vec2(0.0, 6.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(anchor.width() - 16.0);
                    ui.label(
                        RichText::new("VORSCHLÄGE // ↑↓ WÄHLEN · TAB/ENTER ÜBERNEHMEN")
                            .monospace()
                            .size(10.0)
                            .weak(),
                    );
                    for (i, s) in sugg.iter().enumerate() {
                        let (rect, resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                        let v = ui.visuals();
                        let active = i == self.search_sel || resp.hovered();
                        if active {
                            ui.painter()
                                .rect_filled(rect, 0.0, v.widgets.hovered.weak_bg_fill);
                            ui.painter().rect_filled(
                                Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
                                0.0,
                                theme::accent(),
                            );
                        }
                        let badge = Rect::from_min_size(
                            rect.left_center() + vec2(8.0, -9.0),
                            vec2(78.0, 18.0),
                        );
                        ui.painter().rect_filled(badge, 0.0, theme::INK);
                        ui.painter().text(
                            badge.center(),
                            Align2::CENTER_CENTER,
                            s.scope.label().to_uppercase(),
                            FontId::monospace(10.0),
                            theme::accent(),
                        );
                        let count = fmt_count(s.count);
                        ui.painter().text(
                            rect.right_center() - vec2(8.0, 0.0),
                            Align2::RIGHT_CENTER,
                            &count,
                            FontId::monospace(11.0),
                            v.weak_text_color(),
                        );
                        let g = theme::elide(
                            ui,
                            &s.value,
                            FontId::proportional(14.0),
                            v.text_color(),
                            rect.width() - 140.0,
                        );
                        ui.painter().galley(
                            pos2(badge.right() + 10.0, rect.center().y - g.size().y / 2.0),
                            g,
                            v.text_color(),
                        );
                        if resp.clicked() {
                            chosen = Some(s.clone());
                        }
                    }
                });
            });
        if let Some(s) = chosen {
            self.apply_suggestion(ctx, &s);
        }
    }

    /// Aktive Filter als entfernbare Chips.
    fn filter_chips(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.filter.is_default() {
            return;
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let v = ui.visuals().clone();
            let fill = v.extreme_bg_color;
            let stroke = Stroke::new(1.0_f32, v.strong_text_color());
            let fg = v.strong_text_color();
            ui.label(RichText::new("FILTER //").monospace().size(11.0).weak());
            let f = self.filter.clone();
            match f.category {
                CategoryFilter::All => {}
                CategoryFilter::Uncategorized => {
                    if chip(ui, "📥 Unkategorisiert  ✖", fill, fg, stroke).clicked() {
                        actions.push(Action::CategoryFilter(CategoryFilter::All));
                    }
                }
                CategoryFilter::Category(id) => {
                    if chip(
                        ui,
                        format!("■ {}  ✖", self.category_name(id)),
                        cat_color(id),
                        theme::on_color(cat_color(id)),
                        Stroke::new(1.0_f32, cat_color(id)),
                    )
                    .clicked()
                    {
                        actions.push(Action::CategoryFilter(CategoryFilter::All));
                    }
                }
            }
            if f.no_location && chip(ui, "📍 Ohne Ort  ✖", fill, fg, stroke).clicked() {
                actions.push(Action::ToggleNoLocation);
            }
            if let Some(t) = f.tag {
                let name = format!("{}  ✖", self.sub_label(t));
                if theme::tag_chip(ui, &name, None, true).clicked() {
                    actions.push(Action::ToggleTagFilter(t));
                }
            }
            let err = ui.visuals().error_fg_color;
            let ex_stroke = Stroke::new(1.0_f32, err);
            for &c in &f.exclude_categories {
                if chip(
                    ui,
                    format!("OHNE {}  ✖", self.category_name(c).to_uppercase()),
                    fill,
                    err,
                    ex_stroke,
                )
                .on_hover_text("Ausgeschlossen (samt Unterkategorien) – Klick: wieder einbeziehen")
                .clicked()
                {
                    actions.push(Action::ToggleExcludeCategory(c));
                }
            }
            for &t in &f.exclude_tags {
                if chip(
                    ui,
                    format!("OHNE {}  ✖", self.sub_label(t).to_uppercase()),
                    fill,
                    err,
                    ex_stroke,
                )
                .on_hover_text("Ausgeschlossen – Klick: wieder einbeziehen")
                .clicked()
                {
                    actions.push(Action::ToggleExcludeTag(t));
                }
            }
            if let Some(y) = f.year {
                if chip(ui, format!("📅 {y}  ✖"), fill, fg, stroke).clicked() {
                    actions.push(Action::ToggleYear(y));
                }
            }
            if f.geo.is_some() && chip(ui, "📍 Kartenausschnitt  ✖", fill, fg, stroke).clicked()
            {
                actions.push(Action::SetFilter(Filter {
                    geo: None,
                    ..f.clone()
                }));
            }
            if let Some(r) = f.root {
                let name = self
                    .roots
                    .iter()
                    .find(|x| x.id == r)
                    .map(|x| root_label(&x.path))
                    .unwrap_or_default();
                if chip(ui, format!("📁 {name}  ✖"), fill, fg, stroke).clicked() {
                    actions.push(Action::ToggleRoot(r));
                }
            }
            let mut remove_term = None;
            let mut invert_term = None;
            for (i, t) in search::parse(&f.query, f.scope).iter().enumerate() {
                let (neg, col, st) = if t.negate {
                    ("ohne ", err, ex_stroke)
                } else {
                    ("", fg, stroke)
                };
                let resp = chip(
                    ui,
                    format!("{}: {neg}{}  ✖", t.scope.label().to_uppercase(), t.value),
                    fill,
                    col,
                    st,
                )
                .on_hover_text(
                    "Klick: entfernen · Rechtsklick: umkehren (ausschließen / einschließen)",
                );
                if resp.clicked() {
                    remove_term = Some(i);
                }
                if resp.secondary_clicked() {
                    invert_term = Some(i);
                }
            }
            if let Some(i) = remove_term {
                self.remove_search_term(i);
            } else if let Some(i) = invert_term {
                self.invert_search_term(i);
            }
            if ui
                .link(
                    RichText::new("[ ALLE ZURÜCKSETZEN ]")
                        .monospace()
                        .size(11.0),
                )
                .clicked()
            {
                actions.push(Action::ResetFilters);
            }
        });
    }

    // ================================================================ Statusleiste

    pub(super) fn status_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let dark = ctx.style().visuals.dark_mode;
        let band = if dark {
            Color32::from_rgb(6, 6, 7)
        } else {
            theme::INK
        };
        let frame = egui::Frame::default()
            .fill(band)
            .inner_margin(Margin::symmetric(14, 5));
        egui::TopBottomPanel::bottom("status").frame(frame).show(ctx, |ui| {
            // Im dunklen Band immer helle Schrift
            {
                let v = ui.visuals_mut();
                v.override_text_color = Some(Color32::from_gray(205));
                v.widgets.inactive.weak_bg_fill = Color32::from_gray(40);
                v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_gray(80));
                v.widgets.hovered.weak_bg_fill = Color32::from_gray(60);
                v.extreme_bg_color = Color32::from_gray(40);
                v.warn_fg_color = theme::accent();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("■ SYS").monospace().size(10.5).color(theme::accent()));
                let n = self.watcher.active();
                if n > 0 {
                    let pend = self.watcher.pending();
                    let text = if pend > 0 { format!("◉ LIVE · {pend} …") } else { "◉ LIVE".into() };
                    ui.label(RichText::new(text).monospace().size(10.5).color(theme::accent()))
                        .on_hover_text(format!("{n} Ordner werden beobachtet – Änderungen werden automatisch übernommen"));
                } else if !self.watcher.enabled() {
                    ui.label(RichText::new("○ BEOBACHTUNG AUS").monospace().size(10.5))
                        .on_hover_text("Einschalten unter ⚙ → Ordner automatisch beobachten");
                }
                if let Some((text, tip)) = self.sync_badge() {
                    let r = ui.add(
                        egui::Label::new(RichText::new(text).monospace().size(10.5).color(theme::accent()))
                            .sense(Sense::click()),
                    );
                    if r.on_hover_text(tip).clicked() {
                        actions.push(Action::OpenSyncWindow);
                    }
                }
                if !self.watcher.failed.is_empty() {
                    ui.label(RichText::new(format!("⚠ {} nicht beobachtbar", self.watcher.failed.len())).monospace().size(10.5))
                        .on_hover_text(self.watcher.failed.join("\n"));
                }
                if let Some((label, _)) = &self.bg_job {
                    ui.spinner();
                    ui.label(RichText::new(label).size(12.0));
                }
                if let Some(job) = &self.scan {
                    let p = &job.progress;
                    let root = p.current_root.lock().map(|s| root_label(&s)).unwrap_or_default();
                    match p.phase.load(Ordering::Relaxed) {
                        scanner::PHASE_WALK => {
                            ui.spinner();
                            ui.label(format!("Durchsuche „{root}“ … {} Fotos gefunden", fmt_count(p.found.load(Ordering::Relaxed))));
                        }
                        scanner::PHASE_ANALYZE => {
                            let total = p.to_process.load(Ordering::Relaxed);
                            let done = p.processed.load(Ordering::Relaxed);
                            ui.add(
                                egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                                    .desired_width(240.0)
                                    .corner_radius(CornerRadius::ZERO)
                                    .text(format!("Analysiere {} / {}", fmt_count(done), fmt_count(total))),
                            );
                        }
                        _ => {
                            ui.spinner();
                            ui.label("Aktualisiere Index …");
                        }
                    }
                    if ui.small_button("Abbrechen").clicked() {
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
                            .corner_radius(CornerRadius::ZERO)
                            .text(format!("{}: {} / {}", job.label, fmt_count(done), fmt_count(total))),
                    );
                    if ui.small_button("Abbrechen").clicked() {
                        job.progress.cancel.store(true, Ordering::Relaxed);
                    }
                    ui.separator();
                }
                if self.scan.is_none() && self.stats.outdated > 0 {
                    let text = format!("⚠ {} Fotos mit unvollständigen Metadaten – jetzt neu einlesen", fmt_count(self.stats.outdated));
                    if ui.add(egui::Label::new(RichText::new(text).color(ui.visuals().warn_fg_color)).sense(Sense::click()))
                        .on_hover_text("Die Fotos wurden mit einer älteren Version indiziert. Ein Scan ergänzt z. B. Objektiv, Bildmaße (Quer-/Hochformat) und GPS – Kategorien und Orte bleiben erhalten.")
                        .clicked()
                    {
                        actions.push(Action::Scan(self.roots.iter().map(|r| r.id).collect()));
                    }
                    ui.separator();
                }
                ui.add(egui::Label::new(RichText::new(&self.status).size(12.5)).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} / {} FOTOS  ·  {}",
                            fmt_count(self.ids.len() as u64),
                            fmt_count(self.stats.photos),
                            human_bytes(self.stats.bytes)
                        ))
                        .monospace()
                        .size(11.0),
                    );
                    if !self.selection.is_empty() {
                        ui.label(RichText::new(format!("[ {} AUSGEWÄHLT ]", fmt_count(self.selection.len() as u64))).monospace().size(11.0).color(theme::accent()));
                    }
                    self.update_button(ui);
                });
            });
        });
    }

    // ================================================================ Seitenleiste

    pub(super) fn sidebar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let frame =
            egui::Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(10, 4));
        egui::SidePanel::left("sidebar")
            .resizable(true)
            .default_width(260.0)
            .width_range(210.0..=420.0)
            .frame(frame)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if theme::hamburger(ui)
                        .on_hover_text("Seitenleiste einklappen (Strg + B)")
                        .clicked()
                    {
                        actions.push(Action::ToggleSidebar);
                    }
                    ui.label(RichText::new("Navigation").weak());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button("⚙", |ui| self.side_customize(ui))
                            .response
                            .on_hover_text(
                                "Seitenleiste anpassen: Bereiche anordnen und ein-/ausblenden",
                            );
                    });
                });
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.side_sections(ui, actions);
                        ui.add_space(12.0);
                    });
            });
    }

    /// Bereiche in der gewählten Reihenfolge; Überschriften lassen sich ziehen
    /// (Reihenfolge ändern) und bieten per Rechtsklick Verschieben/Ausblenden.
    fn side_sections(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let visible: Vec<String> = self
            .side_order
            .iter()
            .filter(|k| *k == "library" || !self.side_hidden.contains(*k))
            .cloned()
            .collect();
        let n = visible.len();
        let mut rects: Vec<Rect> = Vec::with_capacity(n);
        let mut step: Option<(String, isize)> = None;
        let mut hide: Option<String> = None;
        let mut toggle: Option<String> = None;
        let mut all_collapsed: Option<bool> = None;
        for (i, key) in visible.iter().enumerate() {
            let collapsed = self.side_collapsed.contains(key);
            let r = ui
                .scope(|ui| match key.as_str() {
                    _ if collapsed => section(ui, side_title(key)),
                    "library" => self.side_library(ui, actions),
                    "categories" => self.side_categories(ui, actions),
                    "rating" => self.side_rating(ui, actions),
                    "format" => self.side_format(ui, actions),
                    "places" => self.side_places(ui, actions),
                    "calendar" => self.side_calendar(ui, actions),
                    "roots" => self.side_roots(ui, actions),
                    "years" => self.side_years(ui, actions),
                    _ => {}
                })
                .response;
            rects.push(r.rect);
            // Überschrift (theme::section: 14 px Abstand, 16 px Zeile)
            let head =
                Rect::from_min_size(r.rect.min + vec2(0.0, 12.0), vec2(r.rect.width(), 20.0));
            let h = ui
                .interact(
                    head,
                    egui::Id::new(("side_head", key.as_str())),
                    Sense::click_and_drag(),
                )
                .on_hover_text(if collapsed {
                    "Klicken zum Ausklappen · Ziehen zum Verschieben · Rechtsklick: Optionen"
                } else {
                    "Klicken zum Einklappen · Ziehen zum Verschieben · Rechtsklick: Optionen"
                });
            // Pfeil rechts in der Überschrift: ▸ eingeklappt, ▾ ausgeklappt
            {
                let c = egui::pos2(head.right() - 7.0, head.center().y);
                let v = ui.visuals();
                let col = if h.hovered() {
                    v.strong_text_color()
                } else {
                    v.weak_text_color()
                };
                let p = ui.painter();
                p.rect_filled(
                    Rect::from_center_size(c, vec2(16.0, 14.0)),
                    0.0,
                    v.panel_fill,
                );
                let pts = if collapsed {
                    vec![
                        c + vec2(-2.5, -4.5),
                        c + vec2(3.5, 0.0),
                        c + vec2(-2.5, 4.5),
                    ]
                } else {
                    vec![
                        c + vec2(-4.5, -2.5),
                        c + vec2(4.5, -2.5),
                        c + vec2(0.0, 3.5),
                    ]
                };
                p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
            }
            if h.hovered() && self.side_drag.is_none() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if h.drag_started() {
                self.side_drag = Some(key.clone());
            }
            if h.clicked() {
                toggle = Some(key.clone());
            }
            h.context_menu(|ui| {
                ui.set_min_width(200.0);
                let label = if collapsed {
                    "Ausklappen"
                } else {
                    "Einklappen"
                };
                if ui.button(label).clicked() {
                    toggle = Some(key.clone());
                    ui.close_menu();
                }
                if ui.button("Alle einklappen").clicked() {
                    all_collapsed = Some(true);
                    ui.close_menu();
                }
                if ui.button("Alle ausklappen").clicked() {
                    all_collapsed = Some(false);
                    ui.close_menu();
                }
                ui.separator();
                if ui
                    .add_enabled(i > 0, egui::Button::new("▲  Nach oben"))
                    .clicked()
                {
                    step = Some((key.clone(), -1));
                    ui.close_menu();
                }
                if ui
                    .add_enabled(i + 1 < n, egui::Button::new("▼  Nach unten"))
                    .clicked()
                {
                    step = Some((key.clone(), 1));
                    ui.close_menu();
                }
                if key != "library" && ui.button("Ausblenden").clicked() {
                    hide = Some(key.clone());
                    ui.close_menu();
                }
                ui.separator();
                ui.menu_button("Seitenleiste anpassen …", |ui| self.side_customize(ui));
            });
        }

        // Ziehen: Einfügemarke zeigen, beim Loslassen einsortieren
        if let Some(drag) = self.side_drag.clone() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let pos = ui.ctx().pointer_interact_pos();
            let released = ui.input(|i| !i.pointer.primary_down());
            if let Some(p) = pos {
                // Ziel = erster Bereich, dessen Mitte unter dem Mauszeiger liegt
                let idx = rects.iter().filter(|r| r.center().y < p.y).count();
                let y = match idx {
                    0 => rects.first().map(|r| r.top() + 8.0),
                    _ => rects.get(idx - 1).map(|r| r.bottom() + 2.0),
                };
                if let Some(y) = y {
                    let x = ui.max_rect().x_range();
                    ui.painter()
                        .hline(x, y, Stroke::new(3.0_f32, theme::accent()));
                }
                if released {
                    let target = visible.get(idx).map(String::as_str);
                    move_before(&mut self.side_order, &drag, target);
                    self.save_side_order();
                }
            }
            if released {
                self.side_drag = None;
            }
        }
        if let Some((key, d)) = step {
            move_step(&mut self.side_order, &visible, &key, d);
            self.save_side_order();
        }
        if let Some(key) = hide {
            self.side_hidden.insert(key);
            self.save_side_hidden();
        }
        if let Some(key) = toggle {
            if !self.side_collapsed.remove(&key) {
                self.side_collapsed.insert(key);
            }
            self.save_side_collapsed();
        }
        if let Some(c) = all_collapsed {
            self.side_collapsed = if c {
                visible.into_iter().collect()
            } else {
                HashSet::new()
            };
            self.save_side_collapsed();
        }
    }

    fn save_side_collapsed(&mut self) {
        let mut v: Vec<&str> = self.side_collapsed.iter().map(String::as_str).collect();
        v.sort_unstable();
        let s = v.join(",");
        self.save_setting("side_collapsed", &s);
    }

    fn save_side_order(&mut self) {
        let s = self.side_order.join(",");
        self.save_setting("side_order", &s);
    }

    fn save_side_hidden(&mut self) {
        let mut v: Vec<&str> = self.side_hidden.iter().map(String::as_str).collect();
        v.sort_unstable();
        let s = v.join(",");
        self.save_setting("side_hidden", &s);
    }

    /// Reihenfolge (▲/▼) und Häkchen je Bereich (Bibliothek bleibt immer sichtbar).
    pub(super) fn side_customize(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(260.0);
        ui.label(RichText::new("SEITENLEISTE ANORDNEN").size(11.0).weak());
        let mut hidden_changed = false;
        let mut order_changed = false;
        let n = self.side_order.len();
        let mut step: Option<(String, isize)> = None;
        for (i, key) in self.side_order.clone().iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(i > 0, egui::Button::new("▲").small())
                    .on_hover_text("Nach oben")
                    .clicked()
                {
                    step = Some((key.clone(), -1));
                }
                if ui
                    .add_enabled(i + 1 < n, egui::Button::new("▼").small())
                    .on_hover_text("Nach unten")
                    .clicked()
                {
                    step = Some((key.clone(), 1));
                }
                let label = side_label(key);
                if key == "library" {
                    ui.add_enabled(false, egui::Checkbox::new(&mut true, label))
                        .on_disabled_hover_text("Bibliothek bleibt immer sichtbar");
                } else {
                    let mut on = !self.side_hidden.contains(key);
                    if ui.checkbox(&mut on, label).changed() {
                        if on {
                            self.side_hidden.remove(key);
                        } else {
                            self.side_hidden.insert(key.clone());
                        }
                        hidden_changed = true;
                    }
                }
            });
        }
        if let Some((key, d)) = step {
            // Im Menü zählen auch ausgeblendete Bereiche mit
            let all = self.side_order.clone();
            move_step(&mut self.side_order, &all, &key, d);
            order_changed = true;
        }
        ui.label(
            RichText::new(
                "Tipp: Überschriften in der Seitenleiste lassen sich auch direkt ziehen.",
            )
            .weak()
            .size(11.5),
        );
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Alle einblenden").clicked() {
                self.side_hidden.clear();
                hidden_changed = true;
            }
            if ui.button("Standard-Reihenfolge").clicked() {
                self.side_order = side_order_from("");
                order_changed = true;
            }
        });
        if hidden_changed {
            self.save_side_hidden();
        }
        if order_changed {
            self.save_side_order();
        }
    }

    /// Eingeklappte Seitenleiste: nur der ☰-Knopf.
    pub(super) fn sidebar_mini(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let frame = egui::Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(6, 4));
        egui::SidePanel::left("sidebar_mini")
            .resizable(false)
            .exact_width(46.0)
            .frame(frame)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.vertical_centered(|ui| {
                    if theme::hamburger(ui)
                        .on_hover_text("Seitenleiste ausklappen (Strg + B)")
                        .clicked()
                    {
                        actions.push(Action::ToggleSidebar);
                    }
                });
            });
    }

    fn side_library(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        section(ui, "Bibliothek");
        if nav_item(
            ui,
            NavItem {
                icon: Some("🖼"),
                label: "Alle Fotos",
                count: Some(self.stats.photos),
                selected: self.filter.is_default(),
                ..Default::default()
            },
        )
        .clicked()
        {
            actions.push(Action::ResetFilters);
        }
        if nav_item(
            ui,
            NavItem {
                icon: Some("📥"),
                label: "Unkategorisiert",
                count: Some(self.stats.uncategorized),
                selected: self.filter.category == CategoryFilter::Uncategorized,
                ..Default::default()
            },
        )
        .on_hover_text("Ideal zum Durcharbeiten: Fotos ohne Kategorie")
        .clicked()
        {
            actions.push(Action::CategoryFilter(
                if self.filter.category == CategoryFilter::Uncategorized {
                    CategoryFilter::All
                } else {
                    CategoryFilter::Uncategorized
                },
            ));
        }
        if nav_item(
            ui,
            NavItem {
                icon: Some("📍"),
                label: "Ohne Ort",
                count: Some(self.stats.no_location),
                selected: self.filter.no_location,
                ..Default::default()
            },
        )
        .on_hover_text(
            "Fotos ohne Standort (keine GPS-Daten, kein Ort zugewiesen).\n\
             Lässt sich mit „Unkategorisiert“ und Kategorien kombinieren.\n\
             In der Suche: ort:keiner",
        )
        .clicked()
        {
            actions.push(Action::ToggleNoLocation);
        }
    }

    /// Kategorien als Baum: Hauptkategorien mit ihren Unterkategorien.
    fn side_categories(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        section(ui, "Kategorien");
        let cats = self.categories.clone();
        let subs = self.tags.clone();
        if cats.is_empty() {
            ui.label(
                RichText::new("Lege unten eine Kategorie an, z. B. „Tiere“ – darunter dann Unterkategorien wie „Katze“.")
                    .weak()
                    .size(12.5),
            );
        }
        for c in &cats {
            if let Some(Rename::Category(rid, text)) = &mut self.rename {
                if *rid == c.id {
                    rename_field(ui, text, &mut self.focus_rename, actions);
                    continue;
                }
            }
            let children: Vec<&Tag> = subs.iter().filter(|t| t.parent == Some(c.id)).collect();
            // Standard: zugeklappt. Offen, wenn aufgeklappt oder eine Unterkategorie gefiltert ist.
            let filtered_child = self
                .filter
                .tag
                .is_some_and(|t| children.iter().any(|ch| ch.id == t));
            let expanded = self.expanded.contains(&c.id) || filtered_child;
            let selected = self.filter.category == CategoryFilter::Category(c.id);
            let excluded = self.filter.exclude_categories.contains(&c.id);
            let mut toggle_expand = false;
            let resp = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // Auf-/Zuklapp-Pfeil (nur mit Unterkategorien)
                    let (r, chev) = ui.allocate_exact_size(vec2(16.0, 28.0), Sense::click());
                    if !children.is_empty() {
                        let col = if chev.hovered() {
                            ui.visuals().strong_text_color()
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        // Gezeichnetes Dreieck (die Schrift hat kein ▾/▸)
                        let c = r.center();
                        let pts = if expanded {
                            vec![
                                c + vec2(-4.5, -2.5),
                                c + vec2(4.5, -2.5),
                                c + vec2(0.0, 3.5),
                            ]
                        } else {
                            vec![
                                c + vec2(-2.5, -4.5),
                                c + vec2(3.5, 0.0),
                                c + vec2(-2.5, 4.5),
                            ]
                        };
                        ui.painter()
                            .add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
                        if chev
                            .on_hover_text(if expanded { "Zuklappen" } else { "Aufklappen" })
                            .clicked()
                        {
                            toggle_expand = true;
                        }
                    }
                    nav_item(
                        ui,
                        NavItem {
                            dot: Some(cat_color(c.id)),
                            label: &c.name,
                            count: Some(c.count),
                            kbd: c.hotkey,
                            selected,
                            excluded,
                            ..Default::default()
                        },
                    )
                })
                .inner;
            if toggle_expand {
                if self.expanded.contains(&c.id) {
                    self.expanded.remove(&c.id);
                } else {
                    self.expanded.insert(c.id);
                }
            }
            if resp.clicked() {
                if ui.input(|i| i.modifiers.alt) {
                    actions.push(Action::ToggleExcludeCategory(c.id));
                } else {
                    actions.push(Action::CategoryFilter(if selected {
                        CategoryFilter::All
                    } else {
                        CategoryFilter::Category(c.id)
                    }));
                }
            }
            resp.on_hover_text(match (excluded, c.hotkey) {
                (true, _) => "Ausgeschlossen: Fotos dieser Kategorie werden nicht angezeigt\n\
                              Alt+Klick: wieder einbeziehen"
                    .into(),
                (false, Some(k)) => format!(
                    "Taste {k} weist die Auswahl zu · Alt+Klick: ausschließen · Rechtsklick für Optionen"
                ),
                (false, None) => "Alt+Klick: ausschließen · Rechtsklick für Optionen".into(),
            })
            .context_menu(|ui| {
                if ui.button("✔ Auswahl zuweisen / entfernen").clicked() {
                    actions.push(Action::ToggleCategory(c.id));
                    ui.close_menu();
                }
                if ui
                    .button(if excluded {
                        "↩ Wieder einbeziehen"
                    } else {
                        "🚫 Aus Ergebnissen ausschließen"
                    })
                    .clicked()
                {
                    actions.push(Action::ToggleExcludeCategory(c.id));
                    ui.close_menu();
                }
                if ui.button("➕ Unterkategorie anlegen …").clicked() {
                    actions.push(Action::StartNewSub(c.id));
                    ui.close_menu();
                }
                ui.menu_button("⌨ Tastenkürzel", |ui| {
                    for k in 1..=9u8 {
                        if ui
                            .selectable_label(c.hotkey == Some(k), k.to_string())
                            .clicked()
                        {
                            actions.push(Action::SetHotkey(c.id, Some(k)));
                            ui.close_menu();
                        }
                    }
                    if ui.button("keins").clicked() {
                        actions.push(Action::SetHotkey(c.id, None));
                        ui.close_menu();
                    }
                });
                if ui.button("✏ Umbenennen").clicked() {
                    actions.push(Action::StartRename(Rename::Category(c.id, c.name.clone())));
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("📤 Exportieren (kopieren) …").clicked() {
                    actions.push(Action::AskExport(
                        ExportSource::Category(c.id),
                        ExportMode::Copy,
                    ));
                    ui.close_menu();
                }
                if ui.button("📦 Exportieren (verschieben) …").clicked() {
                    actions.push(Action::AskExport(
                        ExportSource::Category(c.id),
                        ExportMode::Move,
                    ));
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("🗑 Löschen").clicked() {
                    actions.push(Action::AskDeleteCategory(c.id));
                    ui.close_menu();
                }
            });

            if expanded {
                let n = children.len();
                for (i, t) in children.iter().enumerate() {
                    self.side_sub_row(ui, actions, t, Some(c.id), i + 1 == n);
                }
            }
            // Eingabe für eine neue Unterkategorie (über Rechtsklick oder den Link unten)
            let adding = self.new_sub.as_ref().is_some_and(|(pid, _)| *pid == c.id);
            if adding {
                let mut close = false;
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    if let Some((_, text)) = &mut self.new_sub {
                        let resp = ui.add(
                            egui::TextEdit::singleline(text)
                                .hint_text(format!("Unterkategorie von {}", c.name))
                                .desired_width(ui.available_width()),
                        );
                        if self.focus_new_sub {
                            self.focus_new_sub = false;
                            resp.request_focus();
                        }
                        if resp.lost_focus() {
                            if ui.input(|i| i.key_pressed(Key::Enter)) {
                                actions.push(Action::CreateSub);
                            } else {
                                close = true;
                            }
                        }
                    }
                });
                if close {
                    self.new_sub = None;
                }
            } else if selected {
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    if ui
                        .add(
                            egui::Label::new(RichText::new("+ Unterkategorie").size(12.5).weak())
                                .sense(Sense::click()),
                        )
                        .on_hover_text(format!("Neue Unterkategorie unter „{}“", c.name))
                        .clicked()
                    {
                        actions.push(Action::StartNewSub(c.id));
                    }
                });
            }
        }

        // Ältere Tags ohne Hauptkategorie
        let loose: Vec<&Tag> = subs.iter().filter(|t| t.parent.is_none()).collect();
        if !loose.is_empty() {
            ui.add_space(6.0);
            ui.label(
                RichText::new("OHNE HAUPTKATEGORIE")
                    .monospace()
                    .size(10.0)
                    .weak(),
            )
            .on_hover_text("Rechtsklick → Hauptkategorie, um sie einer Kategorie zuzuordnen");
            let n = loose.len();
            for (i, t) in loose.iter().enumerate() {
                self.side_sub_row(ui, actions, t, None, i + 1 == n);
            }
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.new_category)
                    .hint_text("➕ Neue Kategorie  (Unter: „Tiere/Katze“)")
                    .desired_width(ui.available_width()),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                actions.push(Action::CreateCategory);
            }
        });
    }

    /// Eine Unterkategorie in der Seitenleiste (eingerückt, mit Verbindungslinie).
    fn side_sub_row(
        &mut self,
        ui: &mut egui::Ui,
        actions: &mut Vec<Action>,
        t: &Tag,
        parent: Option<i64>,
        last: bool,
    ) {
        if let Some(Rename::Tag(rid, text)) = &mut self.rename {
            if *rid == t.id {
                let focus = &mut self.focus_rename;
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    rename_field(ui, text, focus, actions);
                });
                return;
            }
        }
        let selected = self.filter.tag == Some(t.id);
        // Auch ausgeschlossen, wenn die Hauptkategorie ausgeschlossen ist
        let excluded = self.filter.exclude_tags.contains(&t.id)
            || parent.is_some_and(|p| self.filter.exclude_categories.contains(&p));
        let line_col = theme::line(ui.visuals());
        let dot = parent.map(|p| cat_color(p).gamma_multiply(0.55));
        let resp = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // Baumlinie: │ bzw. └ und kurzer Querstrich
                let (r, _) = ui.allocate_exact_size(vec2(26.0, 28.0), Sense::hover());
                let x = r.left() + 8.0;
                let p = ui.painter();
                let bottom = if last { r.center().y } else { r.bottom() };
                p.line_segment(
                    [pos2(x, r.top()), pos2(x, bottom)],
                    Stroke::new(1.0_f32, line_col),
                );
                p.line_segment(
                    [pos2(x, r.center().y), pos2(r.right() - 2.0, r.center().y)],
                    Stroke::new(1.0_f32, line_col),
                );
                nav_item(
                    ui,
                    NavItem {
                        dot,
                        label: &t.name,
                        count: Some(t.count),
                        selected,
                        excluded,
                        ..Default::default()
                    },
                )
            })
            .inner;
        let own_exclusion = self.filter.exclude_tags.contains(&t.id);
        if resp.clicked() {
            if ui.input(|i| i.modifiers.alt) {
                actions.push(Action::ToggleExcludeTag(t.id));
            } else {
                actions.push(Action::ToggleTagFilter(t.id));
            }
        }
        let cats = self.categories.clone();
        resp.on_hover_text(if excluded && !own_exclusion {
            "Ausgeschlossen über die Hauptkategorie · Rechtsklick für Optionen"
        } else if excluded {
            "Ausgeschlossen · Alt+Klick: wieder einbeziehen · Rechtsklick für Optionen"
        } else {
            "Klick: filtern · Alt+Klick: ausschließen · Rechtsklick für Optionen"
        })
        .context_menu(|ui| {
            if ui.button("✔ Auswahl zuordnen / entfernen").clicked() {
                actions.push(Action::ToggleTag(t.id));
                ui.close_menu();
            }
            if ui
                .button(if own_exclusion {
                    "↩ Wieder einbeziehen"
                } else {
                    "🚫 Aus Ergebnissen ausschließen"
                })
                .clicked()
            {
                actions.push(Action::ToggleExcludeTag(t.id));
                ui.close_menu();
            }
            if ui.button("✏ Umbenennen").clicked() {
                actions.push(Action::StartRename(Rename::Tag(t.id, t.name.clone())));
                ui.close_menu();
            }
            ui.menu_button("↪ Hauptkategorie", |ui| {
                for c in &cats {
                    if ui
                        .selectable_label(t.parent == Some(c.id), &c.name)
                        .clicked()
                    {
                        actions.push(Action::SetSubParent(t.id, Some(c.id)));
                        ui.close_menu();
                    }
                }
                ui.separator();
                if ui
                    .selectable_label(t.parent.is_none(), "Ohne Hauptkategorie")
                    .clicked()
                {
                    actions.push(Action::SetSubParent(t.id, None));
                    ui.close_menu();
                }
            });
            ui.separator();
            if ui.button("📤 Exportieren (kopieren) …").clicked() {
                actions.push(Action::AskExport(ExportSource::Tag(t.id), ExportMode::Copy));
                ui.close_menu();
            }
            if ui.button("📦 Exportieren (verschieben) …").clicked() {
                actions.push(Action::AskExport(ExportSource::Tag(t.id), ExportMode::Move));
                ui.close_menu();
            }
            ui.separator();
            if ui.button("🗑 Unterkategorie löschen").clicked() {
                actions.push(Action::AskDeleteTag(t.id));
                ui.close_menu();
            }
        });
    }

    /// Filter nach Sternen und Farbmarke (setzt Suchbegriffe sterne:/farbe:).
    fn side_rating(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        section(ui, "Bewertung");
        let terms = search::parse(&self.filter.query, self.filter.scope);
        let cur_r = terms
            .iter()
            .find(|t| t.scope == SearchScope::Rating && !t.negate)
            .map(|t| t.value.clone());
        let cur_l = terms
            .iter()
            .find(|t| t.scope == SearchScope::Label && !t.negate)
            .and_then(|t| phototool::db::label_from_str(&t.value));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let v = ui.visuals().clone();
            for n in 1..=5u8 {
                let active = cur_r.as_deref() == Some(&n.to_string());
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 22.0), Sense::click());
                let p = ui.painter();
                let (bg, fg) = if active {
                    theme::selected_colors(&v)
                } else {
                    (v.widgets.inactive.weak_bg_fill, v.text_color())
                };
                p.rect_filled(r, 0.0, bg);
                if resp.hovered() {
                    p.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0_f32, v.strong_text_color()),
                        egui::StrokeKind::Inside,
                    );
                }
                p.text(
                    r.left_center() + vec2(5.0, 0.0),
                    Align2::LEFT_CENTER,
                    if n == 5 { "5" } else { "≥" },
                    FontId::monospace(10.0),
                    fg,
                );
                if n < 5 {
                    p.text(
                        r.left_center() + vec2(13.0, 0.0),
                        Align2::LEFT_CENTER,
                        n.to_string(),
                        FontId::monospace(10.0),
                        fg,
                    );
                }
                theme::star(p, r.right_center() - vec2(10.0, 0.0), 6.5, theme::accent());
                let tip = if n == 5 {
                    "Nur 5 Sterne".to_string()
                } else {
                    format!("Mindestens {n} Sterne")
                };
                if resp.on_hover_text(tip).clicked() {
                    let value = if n == 5 {
                        "=5".to_string()
                    } else {
                        n.to_string()
                    };
                    let same = cur_r.as_deref() == Some(value.as_str())
                        || (n == 5 && cur_r.as_deref() == Some("=5"));
                    actions.push(Action::SetScopeTerm(
                        SearchScope::Rating,
                        (!same).then_some(value),
                    ));
                }
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (l, name, _) in phototool::db::LABELS {
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 16.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(r, 0.0, theme::label_color(l));
                if cur_l == Some(l) {
                    p.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(2.5_f32, ui.visuals().strong_text_color()),
                        egui::StrokeKind::Inside,
                    );
                } else if resp.hovered() {
                    p.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0_f32, ui.visuals().strong_text_color()),
                        egui::StrokeKind::Inside,
                    );
                }
                if resp.on_hover_text(format!("Farbmarke {name}")).clicked() {
                    let same = cur_l == Some(l);
                    actions.push(Action::SetScopeTerm(
                        SearchScope::Label,
                        (!same).then(|| name.to_lowercase()),
                    ));
                }
            }
        });
    }

    fn side_roots(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        section(ui, "Ordner");
        let scanning = self.scan.is_some();
        for r in &self.roots {
            let reachable = std::path::Path::new(&r.path).is_dir();
            let label = root_label(&r.path);
            let selected = self.filter.root == Some(r.id);
            let resp = nav_item(
                ui,
                NavItem {
                    icon: Some("📁"),
                    label: &label,
                    count: Some(r.count),
                    selected,
                    warn: !reachable,
                    ..Default::default()
                },
            );
            if resp.clicked() {
                actions.push(Action::ToggleRoot(r.id));
            }
            let raw_links = self.raw.for_root(r.id);
            let mut tip = match (&r.last_scan, reachable) {
                (_, false) => format!("{}\nNicht erreichbar – Laufwerk getrennt?", r.path),
                (Some(s), _) => format!("{}\nZuletzt gescannt: {s} (UTC)", r.path),
                (None, _) => format!("{}\nNoch nie gescannt", r.path),
            };
            for (_, d) in &raw_links {
                tip.push_str(&format!("\nRAW-Ordner: {}", d.display()));
            }
            resp.on_hover_text(tip).context_menu(|ui| {
                if ui
                    .add_enabled(!scanning, egui::Button::new("🔄 Neu scannen"))
                    .clicked()
                {
                    actions.push(Action::Scan(vec![r.id]));
                    ui.close_menu();
                }
                if ui.button("📂 Im Explorer öffnen").clicked() {
                    actions.push(Action::Reveal(r.path.clone()));
                    ui.close_menu();
                }
                ui.separator();
                // RAW-Ordner dieses Bibliotheksordners
                for (i, d) in &raw_links {
                    let name = d
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| d.display().to_string());
                    ui.menu_button(format!("📷 RAW: {name}"), |ui| {
                        ui.label(RichText::new(d.display().to_string()).monospace().size(11.0).weak());
                        if ui.button("📂 Im Explorer öffnen").clicked() {
                            actions.push(Action::Reveal(d.to_string_lossy().to_string()));
                            ui.close_menu();
                        }
                        if ui.button("✖ Verknüpfung lösen").clicked() {
                            actions.push(Action::UnlinkRaw(*i));
                            ui.close_menu();
                        }
                    });
                }
                if ui
                    .button(if raw_links.is_empty() {
                        "📷 RAW-Ordner verknüpfen …"
                    } else {
                        "📷 Weiteren RAW-Ordner verknüpfen …"
                    })
                    .on_hover_text(
                        "Ordner mit den RAW-Dateien zu diesen Fotos wählen.\n\
                         Dann öffnet Taste E bzw. „RAW bearbeiten“ zum JPG/PNG die passende RAW-Datei.",
                    )
                    .clicked()
                {
                    actions.push(Action::LinkRaw(Some(r.id)));
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("✖ Aus Bibliothek entfernen").clicked() {
                    actions.push(Action::AskRemoveRoot(r.id));
                    ui.close_menu();
                }
            });
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            if ui.button("➕ Hinzufügen").clicked() {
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

    fn side_years(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.years.is_empty() {
            return;
        }
        section(ui, "Jahre");
        for (y, n) in &self.years {
            let label = y.to_string();
            if nav_item(
                ui,
                NavItem {
                    icon: Some("📅"),
                    label: &label,
                    count: Some(*n),
                    selected: self.filter.year == Some(*y),
                    ..Default::default()
                },
            )
            .clicked()
            {
                actions.push(Action::ToggleYear(*y));
            }
        }
    }

    // ================================================================ Info-Bereich

    pub(super) fn inspector(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let frame =
            egui::Frame::side_top_panel(&ctx.style()).inner_margin(Margin::symmetric(14, 10));
        egui::SidePanel::right("inspector")
            .resizable(true)
            .default_width(300.0)
            .width_range(240.0..=480.0)
            .frame(frame)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.inspector_body(ui, actions);
                    });
            });
    }

    fn inspector_body(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let targets = self.targets();
        let n = targets.len();
        if n == 0 {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("ℹ").size(36.0).weak());
                ui.label(
                    RichText::new("Wähle ein Foto aus, um Details und Kategorien zu sehen.").weak(),
                );
            });
            return;
        }
        let inspect = n <= INSPECT_LIMIT;
        if inspect {
            self.ensure_meta(&targets);
        }
        let metas: Vec<&Photo> = if inspect {
            targets.iter().filter_map(|id| self.meta.get(id)).collect()
        } else {
            Vec::new()
        };
        let v = ui.visuals().clone();

        // ---- Kopf: Bild + Details
        if n == 1 {
            let id = targets[0];
            let tex = self
                .preview
                .as_ref()
                .and_then(|p| p.tex.as_ref())
                .filter(|(tid, _)| *tid == id)
                .map(|(_, t)| t)
                .or_else(|| self.textures.get(&id).map(|(t, _)| t));
            if let Some(tex) = tex {
                let ts = tex.size_vec2();
                let w = ui.available_width();
                let h = (w * ts.y / ts.x).min(w * 1.2);
                let size = ts * (h / ts.y).min(w / ts.x);
                let resp = ui
                    .vertical_centered(|ui| ui.add(egui::Image::new((tex.id(), size))))
                    .inner;
                theme::corner_brackets(
                    ui.painter(),
                    resp.rect.expand(4.0),
                    12.0,
                    Stroke::new(2.0_f32, v.strong_text_color()),
                );
                ui.add_space(8.0);
            }
            if let Some(m) = metas.first() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("[").size(18.0).color(v.weak_text_color()));
                    ui.label(
                        RichText::new(&m.name)
                            .size(16.0)
                            .strong()
                            .color(v.strong_text_color()),
                    );
                    ui.label(RichText::new("]").size(18.0).color(v.weak_text_color()));
                });
                ui.add_space(4.0);
                let shape = phototool::db::Shape::of(m.width, m.height, m.orientation);
                let loc = m.gps.map(|g| self.location_text(m, g));
                egui::Grid::new("details")
                    .num_columns(2)
                    .spacing([10.0, 5.0])
                    .show(ui, |ui| {
                        let row = |ui: &mut egui::Ui, k: &str, val: String| {
                            ui.label(
                                RichText::new(k.to_uppercase())
                                    .monospace()
                                    .size(10.5)
                                    .weak(),
                            );
                            ui.add(egui::Label::new(val).wrap());
                            ui.end_row();
                        };
                        row(
                            ui,
                            "Datum",
                            format!("{}{}", m.date, if m.date_exif { "" } else { " (Datei)" }),
                        );
                        row(ui, "Kamera", m.camera.clone().unwrap_or_else(|| "–".into()));
                        row(ui, "Objektiv", m.lens.clone().unwrap_or_else(|| "–".into()));
                        if let (Some(w), Some(h)) = (m.width, m.height) {
                            row(
                                ui,
                                "Auflösung",
                                format!("{w} × {h} px ({:.1} MP)", w as f64 * h as f64 / 1e6)
                                    .replace('.', ","),
                            );
                        }
                        if let Some(s) = shape {
                            row(ui, "Format", s.label().to_string());
                        }
                        row(ui, "Größe", human_bytes(m.size));
                        row(ui, "Ordner", m.dir.clone());
                        row(ui, "Standort", loc.unwrap_or_else(|| "–".into()));
                    });
                self.raw_row(ui, m, actions);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("📂 Explorer")
                        .on_hover_text("Im Explorer zeigen")
                        .clicked()
                    {
                        actions.push(Action::Reveal(m.path.clone()));
                    }
                    if m.gps.is_some()
                        && ui
                            .button("🌍 Karte")
                            .on_hover_text("Auf Karte zeigen")
                            .clicked()
                    {
                        actions.push(Action::ShowOnMap(m.id));
                    }
                    ui.menu_button("📍 Ort", |ui| {
                        self.place_menu(ui, std::slice::from_ref(m), 1, actions);
                    })
                    .response
                    .on_hover_text("Ort zuweisen oder Standort von Hand setzen");
                    if ui
                        .button("ℹ Eigenschaften")
                        .on_hover_text("Alt + Enter")
                        .clicked()
                    {
                        actions.push(Action::OpenProps(m.id));
                    }
                });
            }
        } else {
            ui.label(
                RichText::new(format!("{} Fotos ausgewählt", fmt_count(n as u64)))
                    .size(16.0)
                    .strong(),
            );
            if inspect && metas.len() == n {
                let bytes: u64 = metas.iter().map(|m| m.size).sum();
                let min = metas.iter().map(|m| m.date.as_str()).min().unwrap_or("");
                let max = metas.iter().map(|m| m.date.as_str()).max().unwrap_or("");
                ui.label(
                    RichText::new(format!(
                        "{} · {} bis {}",
                        human_bytes(bytes),
                        &min[..min.len().min(10)],
                        &max[..max.len().min(10)]
                    ))
                    .weak(),
                );
            }
            if ui
                .button("✖  Auswahl aufheben")
                .on_hover_text("Esc")
                .clicked()
            {
                actions.push(Action::ClearSelection);
            }
        }

        // ---- Bewertung & Farbmarke
        section(ui, "Bewertung");
        let same = |f: &dyn Fn(&Photo) -> u8| -> Option<u8> {
            let first = metas.first().map(|m| f(m))?;
            metas.iter().all(|m| f(m) == first).then_some(first)
        };
        let cur_rating = same(&|m: &Photo| m.rating);
        let cur_label = same(&|m: &Photo| m.label);
        ui.horizontal(|ui| {
            if let Some(r) = theme::star_rating(ui, cur_rating) {
                actions.push(Action::SetRating(r));
            }
            ui.label(RichText::new("STRG+0–5").monospace().size(9.5).weak());
        });
        ui.horizontal(|ui| {
            if let Some(l) = theme::label_picker(ui, cur_label) {
                actions.push(Action::SetLabel(l));
            }
            ui.label(RichText::new("ALT+0–5").monospace().size(9.5).weak());
        });

        // ---- Kategorien
        section(ui, "Kategorien");
        if self.categories.is_empty() {
            ui.label(
                RichText::new(
                    "Lege links Kategorien an – sie bekommen automatisch die Tasten 1–9.",
                )
                .weak()
                .size(12.5),
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            for c in &self.categories {
                let have = metas
                    .iter()
                    .filter(|m| m.categories.contains(&c.id))
                    .count();
                let col = cat_color(c.id);
                let key = c.hotkey.map(|k| format!("{k} · ")).unwrap_or_default();
                let (fill, fg, label) = if inspect && have == n {
                    (col, theme::on_color(col), format!("■ {key}{}", c.name))
                } else if have > 0 {
                    (
                        col.gamma_multiply(0.3),
                        v.strong_text_color(),
                        format!("◩ {key}{}  {have}/{n}", c.name),
                    )
                } else {
                    (
                        Color32::TRANSPARENT,
                        v.text_color(),
                        format!("□ {key}{}", c.name),
                    )
                };
                if chip(ui, label, fill, fg, Stroke::new(1.0_f32, col))
                    .on_hover_text("Klicken zum Zuweisen/Entfernen")
                    .clicked()
                {
                    actions.push(Action::ToggleCategory(c.id));
                }
            }
        });
        if metas.iter().any(|m| !m.categories.is_empty())
            && ui.small_button("Alle Kategorien entfernen (0)").clicked()
        {
            actions.push(Action::ClearCategories);
        }

        // ---- Unterkategorien (gruppiert nach Hauptkategorie)
        section(ui, "Unterkategorien");
        let have_of = |id: i64| metas.iter().filter(|m| m.tags.contains(&id)).count();
        let groups: Vec<(Option<i64>, String)> = self
            .categories
            .iter()
            .map(|c| (Some(c.id), c.name.clone()))
            .chain(std::iter::once((None, "Ohne Hauptkategorie".to_string())))
            .collect();
        let mut any = false;
        for (pid, pname) in &groups {
            let subs: Vec<&Tag> = self.tags.iter().filter(|t| t.parent == *pid).collect();
            if subs.is_empty() {
                continue;
            }
            any = true;
            let col = pid.map(cat_color).unwrap_or(v.weak_text_color());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, col);
                ui.label(
                    RichText::new(pname.to_uppercase())
                        .monospace()
                        .size(10.0)
                        .weak(),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                for t in subs {
                    let have = have_of(t.id);
                    let (fill, fg, label) = if inspect && have == n && n > 0 {
                        (col, theme::on_color(col), format!("■ {}", t.name))
                    } else if have > 0 {
                        (col.gamma_multiply(0.3), v.strong_text_color(), format!("◩ {}  {have}/{n}", t.name))
                    } else {
                        (Color32::TRANSPARENT, v.text_color(), format!("□ {}", t.name))
                    };
                    if chip(ui, label, fill, fg, Stroke::new(1.0_f32, col))
                        .on_hover_text(if pid.is_some() {
                            "Klicken zum Zuordnen/Entfernen (die Hauptkategorie kommt automatisch mit)"
                        } else {
                            "Klicken zum Zuordnen/Entfernen"
                        })
                        .clicked()
                    {
                        actions.push(Action::ToggleTag(t.id));
                    }
                }
            });
            ui.add_space(2.0);
        }
        if !any {
            ui.label(
                RichText::new("Noch keine Unterkategorien. Rechtsklick auf eine Kategorie → „Unterkategorie anlegen“ oder hier „Tiere/Katze“ eingeben.")
                    .weak()
                    .size(12.5),
            );
        }
        // Schnelleingabe (Taste T): vorhandene Unterkategorie zuordnen oder „Haupt/Unter“ anlegen
        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.tag_input)
                .id(egui::Id::new("tag_input"))
                .hint_text("➕ Unterkategorie zuordnen … (T)  z. B. Tiere/Katze")
                .desired_width(f32::INFINITY),
        );
        if self.focus_tag {
            self.focus_tag = false;
            resp.request_focus();
        }
        if resp.lost_focus()
            && ui.input(|i| i.key_pressed(Key::Enter))
            && !self.tag_input.trim().is_empty()
        {
            actions.push(Action::AddTag(std::mem::take(&mut self.tag_input)));
            self.focus_tag = true; // direkt die nächste eingeben
        }
        // Vorschläge beim Tippen
        let typed = self.tag_input.trim().trim_start_matches('#').to_lowercase();
        if !typed.is_empty() {
            let mut sugg: Vec<&Tag> = self
                .tags
                .iter()
                .filter(|t| {
                    // „Katze/n“ als Ganzes oder der Teil hinter „Tiere/“
                    let n = t.name.to_lowercase();
                    n.contains(&typed)
                        || typed
                            .split_once('/')
                            .is_some_and(|(_, rest)| n.contains(rest.trim()))
                })
                .collect();
            sugg.sort_by_key(|t| std::cmp::Reverse(t.count));
            sugg.truncate(8);
            // Eigene Kopien, damit `self` im Schleifenrumpf veränderbar bleibt
            let sugg: Vec<(String, String)> = sugg
                .iter()
                .map(|t| (self.sub_label(t.id), t.name.clone()))
                .collect();
            if !sugg.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                    for (label, name) in &sugg {
                        if chip(
                            ui,
                            format!("+ {label}"),
                            Color32::TRANSPARENT,
                            v.text_color(),
                            Stroke::new(1.0_f32, theme::line(&v)),
                        )
                        .clicked()
                        {
                            actions.push(Action::AddTag(name.clone()));
                            self.tag_input.clear();
                        }
                    }
                });
            }
        }
        if !inspect {
            ui.label(RichText::new("Sehr große Auswahl: Zuordnungen werden nicht einzeln angezeigt, Zuordnen funktioniert aber.").weak().size(12.0));
        }
    }

    // ================================================================ Raster

    pub(super) fn grid(&mut self, ui: &mut egui::Ui) {
        let n = self.ids.len();
        ui.spacing_mut().item_spacing = vec2(SPACING, SPACING);
        // Spaltenzahl aus der Wunschgröße, dann Kacheln auf die volle Breite verteilen
        let avail = ui.available_width() - 2.0;
        let cols = ((avail + SPACING) / (self.thumb_px + SPACING))
            .floor()
            .max(1.0) as usize;
        let cell = ((avail + SPACING) / cols as f32 - SPACING)
            .floor()
            .max(40.0);
        self.cols = cols;
        self.cell_px = cell;
        let rows = n.div_ceil(cols);
        // Benötigte Bildpunkte je Kachel: beim Zuschneiden füllt die kurze Kante
        // die Kachel, bei 3:2-Fotos braucht die lange Kante also das 1,5-Fache.
        let need = cell * ui.ctx().pixels_per_point() * if self.crop_tiles { 1.5 } else { 1.0 };
        let want_large = need > THUMB_SIZE as f32 * 1.15;

        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(off) = self.pending_scroll.take() {
            area = area.vertical_scroll_offset(off);
        }
        let out = area.show_rows(ui, cell, rows, |ui, range| {
            let first = range.start * cols;
            let visible_end = (range.end * cols).min(n);
            let prefetch_end = ((range.end + 2) * cols).min(n);
            let ids: Vec<i64> = self.ids[first..prefetch_end].to_vec();
            self.ensure_meta(&ids);
            let mut wanted: Vec<(i64, u32)> = ids
                .iter()
                .copied()
                .filter(|id| !self.textures.contains_key(id) && !self.failed.contains(id))
                .map(|id| (id, THUMB_SIZE))
                .collect();
            if want_large {
                // Erst alle kleinen (schnell, meist im Cache), danach die großen
                wanted.extend(
                    self.ids[first..visible_end]
                        .iter()
                        .filter(|id| !self.hires.contains(id) && !self.failed.contains(id))
                        .map(|&id| (id, THUMB_LARGE)),
                );
            }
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
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
        if ui.is_rect_visible(rect) {
            let v = ui.visuals().clone();
            let selected = self.selection.contains(&id);
            let hovered = resp.hovered();
            let painter = ui.painter().clone();
            painter.rect_filled(rect, 0.0, theme::tile(&v));

            if let Some((tex, used)) = self.textures.get_mut(&id) {
                *used = self.frame_no;
                let ts = tex.size_vec2();
                if self.crop_tiles {
                    // Quadratisch zuschneiden (zentriert) – ruhiges, lückenloses Raster
                    let a = ts.x / ts.y;
                    let uv = if a > 1.0 {
                        Rect::from_min_max(
                            pos2((1.0 - 1.0 / a) / 2.0, 0.0),
                            pos2((1.0 + 1.0 / a) / 2.0, 1.0),
                        )
                    } else {
                        Rect::from_min_max(pos2(0.0, (1.0 - a) / 2.0), pos2(1.0, (1.0 + a) / 2.0))
                    };
                    egui::Image::new((tex.id(), rect.size()))
                        .uv(uv)
                        .paint_at(ui, rect);
                } else {
                    let inner = rect.shrink(6.0);
                    let scale = (inner.width() / ts.x).min(inner.height() / ts.y);
                    let r = Rect::from_center_size(inner.center(), ts * scale);
                    egui::Image::new((tex.id(), r.size())).paint_at(ui, r);
                }
            } else {
                // Platzhalter: Schraffur + Dateityp
                theme::hatch(&painter, rect, theme::line(&v), 9.0);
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
                    "LADEN …".to_string()
                };
                let g = painter.layout_no_wrap(label, FontId::monospace(11.0), v.weak_text_color());
                let br = Rect::from_center_size(rect.center(), g.size() + vec2(12.0, 6.0));
                painter.rect_filled(br, 0.0, theme::tile(&v));
                painter.galley(br.center() - g.size() / 2.0, g, v.weak_text_color());
            }

            let meta = self.meta.get(&id);
            let mut dots_y = rect.bottom() - 12.0;
            if hovered {
                // Eckmarkierungen + Namensleiste
                if !selected {
                    theme::corner_brackets(
                        &painter,
                        rect.shrink(4.0),
                        14.0,
                        Stroke::new(2.0_f32, theme::accent()),
                    );
                }
                if let Some(m) = meta {
                    let bar = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 24.0), rect.max);
                    painter.rect_filled(bar, 0.0, Color32::from_rgba_unmultiplied(12, 12, 14, 215));
                    painter.rect_filled(
                        Rect::from_min_size(bar.min, vec2(4.0, bar.height())),
                        0.0,
                        theme::accent(),
                    );
                    let g = theme::elide(
                        ui,
                        &m.name,
                        FontId::monospace(11.0),
                        Color32::WHITE,
                        bar.width() - 20.0,
                    );
                    painter.galley(
                        pos2(bar.left() + 10.0, bar.center().y - g.size().y / 2.0),
                        g,
                        Color32::WHITE,
                    );
                    dots_y = bar.top() - 9.0;
                }
            }
            if let Some(m) = meta {
                // Farbmarke: Streifen am oberen Rand
                if m.label > 0 {
                    painter.rect_filled(
                        Rect::from_min_size(rect.min, vec2(rect.width(), 5.0)),
                        0.0,
                        theme::label_color(m.label),
                    );
                }
                // Sterne unten rechts
                if m.rating > 0 {
                    let r = 5.5;
                    let w = 5.0 * r * 2.2 + 8.0;
                    let pill = Rect::from_min_size(
                        pos2(rect.right() - w - 6.0, dots_y - 8.0),
                        vec2(w, 16.0),
                    );
                    painter.rect_filled(
                        pill,
                        0.0,
                        Color32::from_rgba_unmultiplied(12, 12, 14, 200),
                    );
                    theme::stars(
                        &painter,
                        pill.left_center() + vec2(4.0, 0.0),
                        r,
                        m.rating,
                        theme::accent(),
                        Color32::from_gray(80),
                    );
                }
                // Kategorie-Marker: kleine Quadrate unten links
                let mut x = rect.left() + 8.0;
                for cid in &m.categories {
                    let r = Rect::from_min_size(pos2(x, dots_y - 5.0), vec2(10.0, 10.0));
                    painter.rect_filled(r.expand(1.5), 0.0, theme::INK);
                    painter.rect_filled(r, 0.0, cat_color(*cid));
                    x += 14.0;
                }
                // Tag-Anzahl oben links als Label-Paar
                if !m.tags.is_empty() {
                    let g = painter.layout_no_wrap(
                        m.tags.len().to_string(),
                        FontId::monospace(10.5),
                        Color32::WHITE,
                    );
                    let key =
                        Rect::from_min_size(rect.left_top() + vec2(6.0, 6.0), vec2(16.0, 18.0));
                    let val = Rect::from_min_size(key.right_top(), vec2(g.size().x + 10.0, 18.0));
                    painter.rect_filled(key, 0.0, theme::accent());
                    painter.text(
                        key.center(),
                        Align2::CENTER_CENTER,
                        "#",
                        FontId::monospace(10.5),
                        theme::on_accent(),
                    );
                    painter.rect_filled(val, 0.0, Color32::from_rgba_unmultiplied(12, 12, 14, 210));
                    painter.galley(val.center() - g.size() / 2.0, g, Color32::WHITE);
                }
            }
            if selected {
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(4.0_f32, theme::accent()),
                    egui::StrokeKind::Inside,
                );
                painter.rect_stroke(
                    rect.shrink(4.0),
                    0.0,
                    Stroke::new(1.0_f32, theme::INK),
                    egui::StrokeKind::Inside,
                );
                let badge =
                    Rect::from_min_size(rect.right_top() + vec2(-26.0, 0.0), vec2(26.0, 22.0));
                painter.rect_filled(badge, 0.0, theme::accent());
                painter.text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    "✔",
                    FontId::proportional(13.0),
                    theme::on_accent(),
                );
            } else if self.cursor == Some(idx) {
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(2.0_f32, v.strong_text_color()),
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
        // Rechtsklick wie im Explorer: nicht ausgewähltes Foto wird zur Auswahl
        if resp.secondary_clicked() && !self.selection.contains(&id) {
            self.click(idx, Modifiers::NONE);
        }
        resp.context_menu(|ui| self.photo_menu(ui, idx));
    }

    // ================================================================ Leerer Zustand

    pub(super) fn empty_state(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // Schraffierter Hintergrund mit Rahmen und Eckmarken
        let area = ui.available_rect_before_wrap();
        let v = ui.visuals().clone();
        theme::hatch(
            ui.painter(),
            area,
            theme::line(&v).gamma_multiply(0.5),
            14.0,
        );
        theme::corner_brackets(
            ui.painter(),
            area.shrink(10.0),
            28.0,
            Stroke::new(2.0_f32, v.strong_text_color()),
        );
        let card_w = 520.0_f32.min(area.width() - 40.0);
        let card = Rect::from_center_size(area.center(), vec2(card_w, 230.0));
        ui.painter().rect_filled(card, 0.0, v.panel_fill);
        ui.painter().rect_stroke(
            card,
            0.0,
            Stroke::new(1.0_f32, v.strong_text_color()),
            egui::StrokeKind::Inside,
        );
        ui.painter().rect_filled(
            Rect::from_min_size(card.min, vec2(card.width(), 6.0)),
            0.0,
            theme::accent(),
        );
        let mut child =
            ui.new_child(egui::UiBuilder::new().max_rect(card.shrink2(vec2(28.0, 26.0))));
        let ui = &mut child;
        if self.roots.is_empty() {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new((self.logo.id(), vec2(56.0, 56.0))));
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("// INITIALISIERUNG")
                            .monospace()
                            .size(10.5)
                            .weak(),
                    );
                    ui.label(
                        RichText::new("[ WILLKOMMEN ]")
                            .size(26.0)
                            .strong()
                            .color(v.strong_text_color()),
                    );
                });
            });
            ui.add_space(10.0);
            ui.label("Füge einen Fotoordner hinzu – auch mehrere Terabyte sind kein Problem. Der Scan startet automatisch und läuft im Hintergrund.");
            ui.add_space(16.0);
            if ui
                .add(theme::primary_button("📁  FOTOORDNER HINZUFÜGEN").min_size(vec2(260.0, 40.0)))
                .clicked()
            {
                actions.push(Action::AddRoot);
            }
        } else if self.scan.is_some() {
            ui.label(RichText::new("// SCAN LÄUFT").monospace().size(10.5).weak());
            ui.label(
                RichText::new("[ FOTOS WERDEN EINGELESEN ]")
                    .size(22.0)
                    .strong()
                    .color(v.strong_text_color()),
            );
            ui.add_space(10.0);
            ui.spinner();
        } else {
            ui.label(RichText::new("// 0 TREFFER").monospace().size(10.5).weak());
            ui.label(
                RichText::new("[ KEINE FOTOS GEFUNDEN ]")
                    .size(22.0)
                    .strong()
                    .color(v.strong_text_color()),
            );
            ui.add_space(8.0);
            ui.label("Für diese Filter- und Suchkombination gibt es keine Treffer.");
            ui.add_space(14.0);
            if ui
                .add(theme::primary_button("FILTER ZURÜCKSETZEN").min_size(vec2(200.0, 34.0)))
                .clicked()
            {
                actions.push(Action::ResetFilters);
            }
        }
    }
    // ================================================================ Einzelansicht

    pub(super) fn preview_view(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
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

        ui.horizontal(|ui| {
            if ui
                .add(theme::primary_button("⬅ ÜBERSICHT"))
                .on_hover_text("Esc")
                .clicked()
            {
                close = true;
            }
            ui.label(
                RichText::new(format!(
                    "{:0>3} / {}",
                    fmt_count(idx as u64 + 1),
                    fmt_count(n as u64)
                ))
                .monospace()
                .weak(),
            );
            if let Some(m) = &meta {
                ui.separator();
                ui.label(
                    RichText::new(format!("[ {} ]", m.name))
                        .strong()
                        .color(ui.visuals().strong_text_color()),
                );
                ui.label(RichText::new(&m.date).monospace().size(11.5).weak());
            }
        });
        ui.add_space(4.0);
        // Kategorie-Leiste
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
            let v = ui.visuals().clone();
            for c in &self.categories {
                let on = meta.as_ref().is_some_and(|m| m.categories.contains(&c.id));
                let key = c.hotkey.map(|k| format!("{k} · ")).unwrap_or_default();
                let col = cat_color(c.id);
                let (fill, fg, mark) = if on {
                    (col, theme::on_color(col), "■")
                } else {
                    (Color32::TRANSPARENT, v.text_color(), "□")
                };
                if chip(
                    ui,
                    format!("{mark} {key}{}", c.name),
                    fill,
                    fg,
                    Stroke::new(1.0_f32, col),
                )
                .clicked()
                {
                    actions.push(Action::ToggleCategory(c.id));
                }
            }
            if let Some(m) = &meta {
                for t in &m.tags {
                    theme::tag_chip(ui, &self.tag_name(*t), None, false);
                }
            }
        });
        ui.add_space(6.0);

        let avail = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(avail, Sense::click_and_drag());
        let max_side = ui.ctx().input(|i| i.max_texture_side).min(8192) as u32;
        let mut want_hires = false;
        let mut toggle_at: Option<egui::Vec2> = None;
        {
            let p = self.preview.as_mut().expect("Vorschau offen");
            // Klon des Handles (günstig), damit p veränderbar bleibt
            let tex = p
                .tex
                .as_ref()
                .filter(|(tid, _)| *tid == id)
                .map(|(_, t)| t.clone())
                .or_else(|| self.textures.get(&id).map(|(t, _)| t.clone()));
            if let Some(tex) = &tex {
                let ts = tex.size_vec2();
                // Eingepasste Größe (zoom = 1); unabhängig von der Texturauflösung
                let fit = ts * (avail.width() / ts.x).min(avail.height() / ts.y);
                // 100 %: echte Bildgröße (Breite/Höhe ggf. wegen Drehung tauschen)
                let natural = meta.as_ref().and_then(|m| {
                    let (w, h) = (m.width? as f32, m.height? as f32);
                    let landscape_tex = ts.x >= ts.y;
                    Some(if (w >= h) == landscape_tex {
                        vec2(w, h)
                    } else {
                        vec2(h, w)
                    })
                });
                p.one_to_one = natural.map(|n| n.x / fit.x).unwrap_or(ts.x / fit.x);
                let max_zoom = (p.one_to_one * 4.0).clamp(4.0, 32.0);

                // ---- Mausrad / Pinch: Zoom zur Mausposition
                if resp.hovered() {
                    let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
                    let factor = (scroll * 0.0018).exp() * pinch;
                    if (factor - 1.0).abs() > 1e-4 {
                        let anchor = resp
                            .hover_pos()
                            .map(|h| h - avail.center())
                            .unwrap_or_default();
                        p.zoom_by(factor, anchor, max_zoom);
                    }
                }
                // ---- Ziehen: Ausschnitt verschieben
                if resp.dragged() && p.zoom > 1.001 {
                    p.pan += resp.drag_delta();
                }
                let size = fit * p.zoom;
                // Bild nicht aus dem Sichtbereich schieben lassen
                let slack = ((size - avail.size()) * 0.5).max(egui::Vec2::ZERO);
                p.pan = p.pan.clamp(-slack, slack);
                let r = Rect::from_center_size(avail.center() + p.pan, size);
                let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter_at(avail)
                    .image(tex.id(), r, full, Color32::WHITE);
                if p.zoom <= 1.001 {
                    theme::corner_brackets(
                        ui.painter(),
                        r.expand(6.0),
                        22.0,
                        Stroke::new(2.0_f32, theme::accent()),
                    );
                }
                // Schärfer nachladen, sobald die Textur vergrößert dargestellt wird
                if size.x > ts.x * 1.05 && !p.hires_requested {
                    want_hires = true;
                }

                // ---- Zoom-Leiste oben rechts
                let pct = (p.zoom / p.one_to_one * 100.0).round();
                let bar =
                    Rect::from_min_size(avail.right_top() + vec2(-250.0, 8.0), vec2(242.0, 28.0));
                let mut zoom_cmd: Option<ZoomCmd> = None;
                ui.put(bar, |ui: &mut egui::Ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if ui
                            .add(egui::Button::new("−").min_size(vec2(26.0, 24.0)))
                            .on_hover_text("Herauszoomen (−)")
                            .clicked()
                        {
                            zoom_cmd = Some(ZoomCmd::By(0.8));
                        }
                        let (lr, _) = ui.allocate_exact_size(vec2(58.0, 24.0), Sense::hover());
                        ui.painter().rect_filled(lr, 0.0, theme::INK);
                        ui.painter().text(
                            lr.center(),
                            Align2::CENTER_CENTER,
                            format!("{pct:.0} %"),
                            FontId::monospace(11.0),
                            theme::accent(),
                        );
                        if ui
                            .add(egui::Button::new("+").min_size(vec2(26.0, 24.0)))
                            .on_hover_text("Hineinzoomen (+)")
                            .clicked()
                        {
                            zoom_cmd = Some(ZoomCmd::By(1.25));
                        }
                        if ui
                            .add(egui::Button::new("EINPASSEN").min_size(vec2(0.0, 24.0)))
                            .on_hover_text("Ganzes Bild (Esc)")
                            .clicked()
                        {
                            zoom_cmd = Some(ZoomCmd::Fit);
                        }
                        if ui
                            .add(egui::Button::new("1:1").min_size(vec2(0.0, 24.0)))
                            .on_hover_text("Originalgröße (Z oder Doppelklick)")
                            .clicked()
                        {
                            zoom_cmd = Some(ZoomCmd::OneToOne);
                        }
                    })
                    .response
                });
                match zoom_cmd {
                    Some(ZoomCmd::By(f)) => p.zoom_by(f, egui::Vec2::ZERO, max_zoom),
                    Some(ZoomCmd::Fit) => p.reset_zoom(),
                    Some(ZoomCmd::OneToOne) => {
                        let target = if p.one_to_one > 1.05 {
                            p.one_to_one
                        } else {
                            2.0
                        };
                        p.zoom_by(target / p.zoom, egui::Vec2::ZERO, max_zoom);
                    }
                    None => {}
                }
                // Mini-Übersicht beim Zoomen: sichtbarer Ausschnitt im Gesamtbild
                if p.zoom > 1.001 {
                    let mini_w = 140.0;
                    let mini = Rect::from_min_size(
                        avail.right_bottom() - vec2(mini_w + 10.0, mini_w * ts.y / ts.x + 10.0),
                        vec2(mini_w, mini_w * ts.y / ts.x),
                    );
                    let painter = ui.painter_at(avail);
                    painter.rect_filled(mini.expand(3.0), 0.0, theme::INK);
                    painter.image(tex.id(), mini, full, Color32::WHITE);
                    let vis = avail.intersect(r);
                    let to_mini = |pt: egui::Pos2| mini.min + (pt - r.min) / size * mini.size();
                    let view = Rect::from_min_max(to_mini(vis.min), to_mini(vis.max));
                    painter.rect_stroke(
                        view,
                        0.0,
                        Stroke::new(2.0_f32, theme::accent()),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            let loading = p.tex.as_ref().is_none_or(|(tid, _)| *tid != id);
            if let Some((eid, err)) = &p.error {
                if *eid == id && tex.is_none() {
                    ui.painter().text(
                        avail.center(),
                        Align2::CENTER_CENTER,
                        format!("Vorschau nicht möglich:\n{err}"),
                        FontId::proportional(16.0),
                        ui.visuals().warn_fg_color,
                    );
                }
            } else if loading {
                ui.put(
                    Rect::from_center_size(avail.left_top() + vec2(24.0, 24.0), vec2(20.0, 20.0)),
                    egui::Spinner::new(),
                );
            }
        }
        if want_hires {
            self.request_hires_preview(max_side);
        }
        let zoomed = self.preview.as_ref().is_some_and(|p| p.zoom > 1.001);

        // Navigationsknöpfe (nur ohne Zoom – dann gehört das Ziehen dem Bild)
        let hover_pos = ui.input(|i| i.pointer.hover_pos());
        if !zoomed {
            for (dir, x, glyph) in [
                (-1isize, avail.left() + 30.0, "◀"),
                (1, avail.right() - 30.0, "▶"),
            ] {
                let enabled = if dir < 0 { idx > 0 } else { idx + 1 < n };
                if !enabled {
                    continue;
                }
                let c = pos2(x, avail.center().y);
                let near = hover_pos
                    .is_some_and(|p| (p.x - x).abs() < avail.width() * 0.2 && avail.contains(p));
                let r = Rect::from_center_size(c, vec2(40.0, 56.0));
                if near {
                    ui.painter().rect_filled(r, 0.0, theme::accent());
                    ui.painter().text(
                        c,
                        Align2::CENTER_CENTER,
                        glyph,
                        FontId::proportional(18.0),
                        theme::on_accent(),
                    );
                } else {
                    ui.painter().rect_filled(
                        r,
                        0.0,
                        Color32::from_rgba_unmultiplied(12, 12, 14, 150),
                    );
                    ui.painter().text(
                        c,
                        Align2::CENTER_CENTER,
                        glyph,
                        FontId::proportional(18.0),
                        Color32::WHITE,
                    );
                }
            }
        }
        if resp.double_clicked() {
            // Doppelklick: Einpassen ↔ 100 % an der Mausposition
            toggle_at = Some(
                resp.interact_pointer_pos()
                    .map(|p| p - avail.center())
                    .unwrap_or_default(),
            );
        } else if resp.clicked() && !zoomed {
            if let Some(pos) = resp.interact_pointer_pos() {
                let rel = (pos.x - avail.left()) / avail.width();
                if rel < 0.2 {
                    nav = Some(-1);
                } else if rel > 0.8 {
                    nav = Some(1);
                }
            }
        }
        if let Some(a) = toggle_at {
            self.toggle_zoom(Some(a));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(if zoomed {
                if resp.dragged() {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                }
            } else {
                egui::CursorIcon::ZoomIn
            });
        }
        if let Some(d) = nav {
            self.move_cursor(d, false);
        }
        if close {
            self.preview = None;
        }
    }

    // ================================================================ Dialoge

    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut c) = self.confirm.take() else {
            return;
        };
        let mut decision: Option<bool> = None;
        egui::Window::new("Bitte bestätigen")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                match &mut c {
                    Confirm::Trash { ids, bytes } => {
                        ui.label(
                            RichText::new(format!(
                                "{} Fotos ({}) in den Papierkorb verschieben?",
                                fmt_count(ids.len() as u64),
                                human_bytes(*bytes)
                            ))
                            .strong(),
                        );
                        ui.label("Die Dateien landen im Papierkorb von Windows und lassen sich dort wiederherstellen. Kategorien, Unterkategorien und Bewertungen dieser Fotos werden aus der Bibliothek entfernt.");
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "Auf Netzlaufwerken gibt es oft keinen Papierkorb – solche Dateien werden nicht gelöscht, sondern übersprungen.",
                        );
                    }
                    Confirm::RemoveRoot { path, .. } => {
                        ui.label(RichText::new(format!("Ordner „{path}“ aus der Bibliothek entfernen?")).strong());
                        ui.label("Die Dateien bleiben unangetastet, aber die Kategorie-Zuordnungen dieser Fotos gehen verloren.");
                    }
                    Confirm::DeleteCategory { id, name, count } => {
                        let subs: Vec<String> = self.tags.iter().filter(|t| t.parent == Some(*id)).map(|t| t.name.clone()).collect();
                        ui.label(RichText::new(format!("Kategorie „{name}“ löschen?")).strong());
                        ui.label(format!("{} Zuordnungen werden entfernt. Die Dateien bleiben erhalten.", fmt_count(*count)));
                        if !subs.is_empty() {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                format!("Auch die {} Unterkategorien werden gelöscht: {}", subs.len(), subs.join(", ")),
                            );
                        }
                    }
                    Confirm::DeleteTag { name, count, .. } => {
                        ui.label(RichText::new(format!("Unterkategorie „{name}“ löschen?")).strong());
                        ui.label(format!("Sie wird von {} Fotos entfernt; die Hauptkategorie bleibt erhalten. Die Dateien bleiben unangetastet.", fmt_count(*count)));
                    }
                    Confirm::Export { source, name, count, dest, mode, by_year } => {
                        let verb = if *mode == ExportMode::Move { "verschieben" } else { "kopieren" };
                        let target = if source.uses_subfolder() {
                            ui.label(RichText::new(format!("{} Fotos aus „{name}“ {verb} nach:", fmt_count(*count))).strong());
                            dest.join(sanitize_filename(name))
                        } else {
                            ui.label(RichText::new(format!("{} ausgewählte Fotos {verb} nach:", fmt_count(*count))).strong());
                            dest.clone()
                        };
                        ui.monospace(target.display().to_string());
                        ui.label(RichText::new("Gleichnamige Dateien im Ziel werden nicht überschrieben, sondern als „name_1.jpg“ abgelegt.").weak().size(12.0));
                        ui.checkbox(by_year, "Unterordner pro Jahr anlegen");
                        if *mode == ExportMode::Move {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "Die Originaldateien werden verschoben. Der Zielordner wird automatisch in die \
                                 Bibliothek aufgenommen, damit Kategorien und Tags erhalten bleiben.",
                            );
                        }
                    }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let yes = theme::primary_button("JA, AUSFÜHREN");
                    if ui.add(yes).clicked() {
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
            Some(true) => self.confirm_yes(c),
        }
    }

    pub(super) fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_help;
        egui::Window::new("⌨ Tastenkürzel & Suche")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Grid::new("keys").num_columns(2).spacing([24.0, 6.0]).striped(true).show(ui, |ui| {
                    for (k, d) in HOTKEY_HELP {
                        ui.label(RichText::new(k).monospace().strong());
                        ui.label(d);
                        ui.end_row();
                    }
                });
                ui.add_space(10.0);
                ui.label(RichText::new("Such-Syntax").strong());
                egui::Grid::new("syntax").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                    for (k, d) in [
                        ("kamera:sony", "Kameramodell enthält „sony“"),
                        ("objektiv:\"24-70\"", "Objektiv (Anführungszeichen bei Leerzeichen)"),
                        ("kategorie:urlaub", "Kategorie"),
                        ("kategorie:tiere", "Haupt- oder Unterkategorie"),
                        ("sub:katze  oder  #katze", "Nur Unterkategorie"),
                        ("name:IMG_12", "Dateiname"),
                        ("pfad:2023", "Ordnerpfad"),
                        ("01.01.2026  oder  2026-01-01", "Genauer Tag"),
                        ("03.2026  ·  datum:2026", "Ganzer Monat bzw. ganzes Jahr"),
                        ("01.06.2025..15.06.2025", "Zeitraum"),
                        ("sterne:4  ·  sterne:=5", "Mindestens 4 / genau 5 Sterne"),
                        ("farbe:rot", "Farbmarke"),
                        ("format:hoch  ·  quer  ·  quadrat", "Hoch-/Querformat"),
                        ("ort:nürburgring", "Gespeicherter Ort"),
                        ("ort:keiner  ·  -ort:keiner", "Ohne bzw. mit Standort"),
                        ("-sub:privat", "Ausschließen"),
                        (
                            "-kategorie:motorsport",
                            "Kategorie samt Unterkategorien ausschließen (oder Alt+Klick in der Seitenleiste)",
                        ),
                    ] {
                        ui.label(RichText::new(k).monospace());
                        ui.label(d);
                        ui.end_row();
                    }
                });
                ui.label(RichText::new("Mehrere Begriffe müssen alle zutreffen. Freie Wörter werden im links neben dem Suchfeld gewählten Bereich gesucht.").weak().size(12.5));
            });
        self.show_help = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, PointerButton, Pos2, RawInput, Rect};

    fn keys(v: &[String]) -> String {
        v.join(",")
    }

    #[test]
    fn side_order() {
        // Leer = Standard; Unbekanntes/Doppeltes fällt weg, Fehlendes hinten an
        let d = side_order_from("");
        assert_eq!(d.len(), SIDE_SECTIONS.len());
        assert_eq!(d[0], "library");
        let o = side_order_from("years,foo,roots,years");
        assert_eq!(&o[..3], ["years", "roots", "library"]);
        assert_eq!(o.len(), SIDE_SECTIONS.len());

        let mut o: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        move_before(&mut o, "d", Some("a"));
        assert_eq!(keys(&o), "d,a,b,c");
        move_before(&mut o, "d", None);
        assert_eq!(keys(&o), "a,b,c,d");
        move_before(&mut o, "b", Some("b"));
        assert_eq!(keys(&o), "a,b,c,d");
        move_before(&mut o, "b", Some("c")); // gleiche Stelle
        assert_eq!(keys(&o), "a,b,c,d");

        // Schritt über sichtbare Bereiche: „b“ ist ausgeblendet und bleibt stehen
        let vis: Vec<String> = ["a", "c", "d"].iter().map(|s| s.to_string()).collect();
        move_step(&mut o, &vis, "c", -1);
        assert_eq!(keys(&o), "c,b,a,d");
        let vis: Vec<String> = ["c", "a", "d"].iter().map(|s| s.to_string()).collect();
        move_step(&mut o, &vis, "c", -1); // ganz oben: nichts
        assert_eq!(keys(&o), "c,b,a,d");
        move_step(&mut o, &vis, "d", 1); // ganz unten: nichts
        assert_eq!(keys(&o), "c,b,a,d");
    }

    /// Ein Frame mit dem Umbenennen-Feld oben links; liefert die erzeugten Aktionen.
    fn frame(
        ctx: &egui::Context,
        events: Vec<Event>,
        text: &mut String,
        focus: &mut bool,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(200.0);
                rename_field(ui, text, focus, &mut actions);
            });
        });
        actions
    }

    fn click(pos: Pos2) -> Vec<Event> {
        let b = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        vec![Event::PointerMoved(pos), b(true), b(false)]
    }

    fn key(k: Key) -> Vec<Event> {
        vec![Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]
    }

    /// Feld öffnen und zwei ruhige Frames laufen lassen (Fokus ist dann gesetzt).
    fn open(ctx: &egui::Context, text: &mut String) {
        let mut focus = true;
        for _ in 0..3 {
            assert!(frame(ctx, vec![], text, &mut focus).is_empty());
        }
    }

    #[test]
    fn rename_field_finishes_and_cancels() {
        for (events, want_finish) in [
            (click(Pos2::new(350.0, 250.0)), true), // Klick daneben übernimmt
            (key(Key::Enter), true),                // Enter übernimmt
            (key(Key::Escape), false),              // Esc bricht ab
        ] {
            let ctx = egui::Context::default();
            let mut text = "Ferrari".to_string();
            let mut focus = false;
            open(&ctx, &mut text);
            let a = frame(&ctx, events, &mut text, &mut focus);
            assert_eq!(a.len(), 1, "genau eine Aktion erwartet");
            if want_finish {
                assert!(matches!(a[0], Action::FinishRename));
            } else {
                assert!(matches!(a[0], Action::CancelRename));
            }
            // Danach bleibt es ruhig (keine Endlosschleife)
            assert!(frame(&ctx, vec![], &mut text, &mut focus).is_empty());
        }
    }

    #[test]
    fn rename_field_click_inside_keeps_editing() {
        let ctx = egui::Context::default();
        let mut text = "Ferrari".to_string();
        let mut focus = false;
        open(&ctx, &mut text);
        assert!(frame(&ctx, click(Pos2::new(30.0, 18.0)), &mut text, &mut focus).is_empty());
    }
}
