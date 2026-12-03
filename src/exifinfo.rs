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
    /// GPS-Position (Breite, Länge) in Dezimalgrad
    pub gps: Option<(f64, f64)>,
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
            gps: None,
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
        gps: gps(exif),
    }
}

fn gps_coord(exif: &Exif, tag: Tag, ref_tag: Tag) -> Option<f64> {
    let f = exif.get_field(tag, In::PRIMARY)?;
    let Value::Rational(ref v) = f.value else {
        return None;
    };
    let part = |i: usize| v.get(i).map(|r| r.to_f64()).unwrap_or(0.0);
    let deg = part(0) + part(1) / 60.0 + part(2) / 3600.0;
    if !deg.is_finite() || v.is_empty() {
        return None;
    }
    let r = ascii(exif, ref_tag, In::PRIMARY).unwrap_or_default();
    Some(if r.starts_with(['S', 's', 'W', 'w']) {
        -deg
    } else {
        deg
    })
}

/// GPS-Position (Breite, Länge) in Dezimalgrad; `None` bei fehlenden oder unsinnigen Werten.
pub fn gps(exif: &Exif) -> Option<(f64, f64)> {
    let lat = gps_coord(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef)?;
    let lon = gps_coord(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef)?;
    let valid = (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
    // 0/0 ist fast immer ein Platzhalter von Kameras ohne GPS-Fix
    (valid && (lat.abs() > 1e-6 || lon.abs() > 1e-6)).then_some((lat, lon))
}

/// Eine Zeile im Eigenschaften-Dialog.
#[derive(Debug, Clone)]
pub struct Property {
    pub group: &'static str,
    pub label: &'static str,
    pub value: String,
}

/// Alle für Menschen interessanten EXIF-Angaben – gruppiert wie im
/// Windows-Eigenschaften-Dialog („Details“).
pub fn properties(exif: &Exif) -> Vec<Property> {
    const FIELDS: &[(&str, Tag, &str)] = &[
        ("Bild", Tag::DateTimeOriginal, "Aufnahmedatum"),
        ("Bild", Tag::PixelXDimension, "Breite"),
        ("Bild", Tag::PixelYDimension, "Höhe"),
        ("Bild", Tag::Orientation, "Ausrichtung"),
        ("Bild", Tag::ColorSpace, "Farbraum"),
        ("Bild", Tag::ImageDescription, "Beschreibung"),
        ("Kamera", Tag::Make, "Hersteller"),
        ("Kamera", Tag::Model, "Modell"),
        ("Kamera", Tag::LensModel, "Objektiv"),
        ("Kamera", Tag::FNumber, "Blende"),
        ("Kamera", Tag::ExposureTime, "Belichtungszeit"),
        ("Kamera", Tag::PhotographicSensitivity, "ISO"),
        ("Kamera", Tag::ExposureBiasValue, "Belichtungskorrektur"),
        ("Kamera", Tag::FocalLength, "Brennweite"),
        ("Kamera", Tag::FocalLengthIn35mmFilm, "Brennweite (KB)"),
        ("Kamera", Tag::Flash, "Blitz"),
        ("Kamera", Tag::ExposureProgram, "Belichtungsprogramm"),
        ("Kamera", Tag::MeteringMode, "Messmethode"),
        ("Kamera", Tag::WhiteBalance, "Weißabgleich"),
        ("Ursprung", Tag::Artist, "Autor"),
        ("Ursprung", Tag::Copyright, "Copyright"),
        ("Ursprung", Tag::Software, "Software"),
        ("GPS", Tag::GPSAltitude, "Höhe"),
    ];
    let mut out = Vec::new();
    for (group, tag, label) in FIELDS {
        if let Some(f) = exif.get_field(*tag, In::PRIMARY) {
            let v = f.display_value().with_unit(exif).to_string();
            let v = v.trim().trim_matches('"').trim().to_string();
            if !v.is_empty() && v != "0" {
                out.push(Property {
                    group,
                    label,
                    value: v,
                });
            }
        }
    }
    if let Some((lat, lon)) = gps(exif) {
        let ns = if lat >= 0.0 { "N" } else { "S" };
        let ew = if lon >= 0.0 { "O" } else { "W" };
        out.push(Property {
            group: "GPS",
            label: "Breitengrad",
            value: format!("{:.6}° {ns}", lat.abs()),
        });
        out.push(Property {
            group: "GPS",
            label: "Längengrad",
            value: format!("{:.6}° {ew}", lon.abs()),
        });
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;
    use exif::{experimental::Writer, Field, Rational};

    fn rat(v: &[u32]) -> Value {
        Value::Rational(v.iter().map(|n| Rational { num: *n, denom: 1 }).collect())
    }

    #[test]
    fn gps_and_properties() {
        let fields = [
            Field {
                tag: Tag::GPSLatitudeRef,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"S".to_vec()]),
            },
            Field {
                tag: Tag::GPSLatitude,
                ifd_num: In::PRIMARY,
                value: rat(&[33, 51, 36]),
            },
            Field {
                tag: Tag::GPSLongitudeRef,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"E".to_vec()]),
            },
            Field {
                tag: Tag::GPSLongitude,
                ifd_num: In::PRIMARY,
                value: rat(&[151, 12, 36]),
            },
            Field {
                tag: Tag::Model,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"ILCE-7M3".to_vec()]),
            },
            Field {
                tag: Tag::LensModel,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"FE 24-70mm F2.8 GM".to_vec()]),
            },
        ];
        let mut w = Writer::new();
        for f in &fields {
            w.push_field(f);
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        w.write(&mut buf, false).unwrap();
        let exif = Reader::new().read_raw(buf.into_inner()).unwrap();

        let (lat, lon) = gps(&exif).unwrap();
        assert!((lat + 33.86).abs() < 1e-6, "{lat}");
        assert!((lon - 151.21).abs() < 1e-6, "{lon}");
        let info = info_from_exif(&exif);
        assert_eq!(info.lens.as_deref(), Some("FE 24-70mm F2.8 GM"));
        assert_eq!(info.gps, Some((lat, lon)));

        let props = properties(&exif);
        let get = |l: &str| props.iter().find(|p| p.label == l).map(|p| p.value.clone());
        assert_eq!(get("Modell").as_deref(), Some("ILCE-7M3"));
        assert_eq!(get("Breitengrad").as_deref(), Some("33.860000° S"));
        assert_eq!(get("Längengrad").as_deref(), Some("151.210000° O"));
    }
}
