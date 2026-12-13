//! Phototool – schnelles Kategorisieren sehr großer Fotobestände.
//!
//! Die Bibliothek ist in klar getrennte Bausteine aufgeteilt:
//!
//! * [`db`]        – SQLite-Index (WAL) mit Fotos, Ordnern und Kategorien
//! * [`scanner`]   – paralleler, inkrementeller Verzeichnis-Scan
//! * [`duplicates`] – identische und ähnliche Fotos finden
//! * [`exifinfo`]  – EXIF-Auswertung (Datum, Kamera, Ausrichtung, eingebettete Vorschauen)
//! * [`thumbs`]    – Thumbnail-Erzeugung und persistenter Thumbnail-Cache
//! * [`export`]    – Kategorien als Ordnerstruktur exportieren (kopieren / verschieben)
//! * [`library`]   – Speicherorte von Datenbank und Cache
//! * [`update`]    – Update-Hinweis (neuestes Release auf GitHub)

pub mod db;
pub mod duplicates;
pub mod exifinfo;
pub mod export;
pub mod library;
pub mod raw;
pub mod scanner;
pub mod search;
pub mod shell;
pub mod sync;
pub mod thumbs;
pub mod update;
pub mod util;
