//! EXIF-Auswertung: Aufnahmedatum, Kamera, Ausrichtung, Abmessungen und
//! eingebettete JPEG-Vorschauen (die Grundlage für schnelle Thumbnails).

use crate::util::{parse_exif_datetime, FileKind};
use exif::{Exif, In, Reader, Tag, Value};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct ExifInfo {
    pub taken_at: Option<String>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    /// EXIF-Ausrichtung 1–8 (1 = normal).
    pub orientation: u8,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl Default for ExifInfo {
    fn default() -> Self {
        Self {
            taken_at: None,
            camera: None,
            lens: None,
            orientation: 1,
            width: None,
            height: None,
        }
    }
}

/// Liest den kompletten EXIF-Block einer Datei (JPEG, TIFF/RAW, PNG, WebP, HEIF).
pub fn read_exif(path: &Path) -> Option<Exif> {
    let f = File::open(path).ok()?;
    let mut r = BufReader::with_capacity(64 * 1024, f);
    Reader::new().read_from_container(&mut r).ok()
}

/// Wie [`read_exif`], liest bei TIFF-basierten RAW-Dateien aber zunächst nur
/// den Dateianfang – das spart beim Scan großer RAW-Sammlungen sehr viel I/O.
pub fn read_exif_fast(path: &Path, kind: FileKind) -> Option<Exif> {
    if kind == FileKind::Raw {
        if let Ok(f) = File::open(path) {
            let mut head = Vec::with_capacity(1 << 20);
            if f.take(1 << 20).read_to_end(&mut head).is_ok()
                && (head.starts_with(b"II*\0") || head.starts_with(b"MM\0*"))
            {
                if let Ok(e) = Reader::new().read_raw(head) {
                    return Some(e);
                }
            }
        }
    }
    read_exif(path)
}

fn ascii(exif: &Exif, tag: Tag, ifd: In) -> Option<String> {
    let f = exif.get_field(tag, ifd)?;
    if let Value::Ascii(ref v) = f.value {
        let first = v.first()?;
        let s = String::from_utf8_lossy(first)
            .trim_matches(|c: char| c == '\0' || c.is_whitespace())
            .to_string();
        (!s.is_empty()).then_some(s)
    } else {
        None
    }
}

fn uint(exif: &Exif, tag: Tag, ifd: In) -> Option<u32> {
    exif.get_field(tag, ifd)?.value.get_uint(0)
}

pub fn orientation(exif: &Exif) -> u8 {
    uint(exif, Tag::Orientation, In::PRIMARY)
        .filter(|o| (1..=8).contains(o))
        .unwrap_or(1) as u8
}

pub fn info_from_exif(exif: &Exif) -> ExifInfo {
    let taken_at = [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime]
        .iter()
        .find_map(|t| ascii(exif, *t, In::PRIMARY).and_then(|s| parse_exif_datetime(&s)));

    let make = ascii(exif, Tag::Make, In::PRIMARY);
    let model = ascii(exif, Tag::Model, In::PRIMARY);
    let camera = match (make, model) {
        (Some(mk), Some(md)) => {
            let brand = mk.split_whitespace().next().unwrap_or("").to_lowercase();
            if !brand.is_empty() && md.to_lowercase().starts_with(&brand) {
                Some(md)
            } else {
                Some(format!("{mk} {md}"))
            }
        }
        (None, Some(md)) => Some(md),
        (Some(mk), None) => Some(mk),
        _ => None,
    };

    let width = uint(exif, Tag::PixelXDimension, In::PRIMARY)
        .or_else(|| uint(exif, Tag::ImageWidth, In::PRIMARY));
    let height = uint(exif, Tag::PixelYDimension, In::PRIMARY)
        .or_else(|| uint(exif, Tag::ImageLength, In::PRIMARY));

    ExifInfo {
        taken_at,
        camera,
        lens: ascii(exif, Tag::LensModel, In::PRIMARY)
            .filter(|l| l != "----" && !l.chars().all(|c| c == '0'))
            .or_else(|| ascii(exif, Tag::LensMake, In::PRIMARY)),
        orientation: orientation(exif),
        width,
        height,
    }
}

fn jpeg_slice(buf: &[u8], off: u32, len: u32) -> Option<&[u8]> {
    let start = off as usize;
    let end = start.checked_add(len as usize)?;
    let d = buf.get(start..end)?;
    (d.len() > 4 && d[0] == 0xFF && d[1] == 0xD8).then_some(d)
}

/// Alle eingebetteten JPEG-Vorschauen, aufsteigend nach Größe sortiert.
///
/// * IFD1-Thumbnail (bei fast allen Kamera-JPEGs vorhanden, meist 160×120)
/// * Bei TIFF-basierten RAWs (z. B. CR2) zusätzlich die große Vorschau aus IFD0
pub fn embedded_jpegs(exif: &Exif) -> Vec<&[u8]> {
    let buf = exif.buf();
    let mut out = Vec::new();
    for ifd in [In::THUMBNAIL, In::PRIMARY] {
        if let (Some(o), Some(l)) = (
            uint(exif, Tag::JPEGInterchangeFormat, ifd),
            uint(exif, Tag::JPEGInterchangeFormatLength, ifd),
        ) {
            out.extend(jpeg_slice(buf, o, l));
        }
    }
    if let (Some(o), Some(l)) = (
        uint(exif, Tag::StripOffsets, In::PRIMARY),
        uint(exif, Tag::StripByteCounts, In::PRIMARY),
    ) {
        if exif
            .get_field(Tag::StripOffsets, In::PRIMARY)
            .map(|f| f.value.get_uint(1).is_none())
            .unwrap_or(false)
        {
            out.extend(jpeg_slice(buf, o, l));
        }
    }
    out.sort_by_key(|s| s.len());
    out.dedup_by_key(|s| s.as_ptr());
    out
}
