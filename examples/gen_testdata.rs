//! Erzeugt einen synthetischen Fotobestand für Last- und Geschwindigkeitstests.
//!
//! ```text
//! cargo run --release --example gen_testdata -- <ZIELORDNER> [ANZAHL] [BREITE] [--exif]
//! ```
//!
//! Ohne `--exif` haben die Bilder keine Metadaten – das ist der *langsamste* Fall
//! für Phototool (keine eingebettete Vorschau, volle JPEG-Dekodierung).
//! Mit `--exif` bekommen sie Aufnahmedatum, Kamera, Objektiv und – bei etwa 80 % –
//! eine GPS-Position in einer von mehreren Städten (zum Testen der Karte).

use exif::experimental::Writer;
use exif::{Field, In, Rational, Tag, Value};
use image::{Rgb, RgbImage};
use rayon::prelude::*;
use std::io::Cursor;
use std::path::PathBuf;

const PLACES: &[(f64, f64)] = &[
    (52.5200, 13.4050),   // Berlin
    (48.1374, 11.5755),   // München
    (53.5511, 9.9937),    // Hamburg
    (47.3769, 8.5417),    // Zürich
    (46.0207, 7.7491),    // Zermatt
    (48.8566, 2.3522),    // Paris
    (41.9028, 12.4964),   // Rom
    (41.3874, 2.1686),    // Barcelona
    (64.1466, -21.9426),  // Reykjavík
    (40.7128, -74.0060),  // New York
    (35.6762, 139.6503),  // Tokio
    (-33.8688, 151.2093), // Sydney
    (-33.9249, 18.4241),  // Kapstadt
];
const CAMERAS: &[(&str, &str, &str)] = &[
    ("SONY", "ILCE-7M3", "FE 24-70mm F2.8 GM"),
    ("Canon", "Canon EOS R6", "RF24-105mm F4 L IS USM"),
    ("FUJIFILM", "X-T4", "XF16-55mmF2.8 R LM WR"),
    (
        "Apple",
        "iPhone 13",
        "iPhone 13 back dual wide camera 5.1mm f/1.6",
    ),
];

fn ascii(tag: Tag, s: &str) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Ascii(vec![s.as_bytes().to_vec()]),
    }
}

/// Dezimalgrad → (Grad, Minuten, Sekunden×1000/1000) als EXIF-Rationalzahlen.
fn dms(v: f64) -> Value {
    let v = v.abs();
    let d = v.floor();
    let m = ((v - d) * 60.0).floor();
    let s = ((v - d) * 60.0 - m) * 60.0;
    Value::Rational(vec![
        Rational {
            num: d as u32,
            denom: 1,
        },
        Rational {
            num: m as u32,
            denom: 1,
        },
        Rational {
            num: (s * 1000.0).round() as u32,
            denom: 1000,
        },
    ])
}

fn exif_block(i: usize, year: usize, month: usize) -> Vec<u8> {
    let (make, model, lens) = CAMERAS[i % CAMERAS.len()];
    let date = format!(
        "{year}:{month:02}:{:02} {:02}:{:02}:00",
        1 + i % 28,
        8 + i % 12,
        i % 60
    );
    let mut fields = vec![
        ascii(Tag::Make, make),
        ascii(Tag::Model, model),
        ascii(Tag::LensModel, lens),
        ascii(Tag::DateTimeOriginal, &date),
    ];
    if i % 5 != 0 {
        let (lat, lon) = PLACES[(i * 7) % PLACES.len()];
        // Streuung von einigen Kilometern, damit beim Hineinzoomen Gruppen zerfallen
        let jl = ((i * 2654435761) % 1000) as f64 / 1000.0 - 0.5;
        let jo = ((i * 40503) % 1000) as f64 / 1000.0 - 0.5;
        let (lat, lon) = (lat + jl * 0.08, lon + jo * 0.12);
        fields.push(ascii(
            Tag::GPSLatitudeRef,
            if lat >= 0.0 { "N" } else { "S" },
        ));
        fields.push(Field {
            tag: Tag::GPSLatitude,
            ifd_num: In::PRIMARY,
            value: dms(lat),
        });
        fields.push(ascii(
            Tag::GPSLongitudeRef,
            if lon >= 0.0 { "E" } else { "W" },
        ));
        fields.push(Field {
            tag: Tag::GPSLongitude,
            ifd_num: In::PRIMARY,
            value: dms(lon),
        });
    }
    let mut w = Writer::new();
    for f in &fields {
        w.push_field(f);
    }
    let mut buf = Cursor::new(Vec::new());
    w.write(&mut buf, false).expect("EXIF schreiben");
    buf.into_inner()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let with_exif = args.iter().any(|a| a == "--exif");
    let mut pos = args.iter().filter(|a| !a.starts_with("--"));
    let dest = PathBuf::from(pos.next().expect("Zielordner angeben"));
    let count: usize = pos
        .next()
        .map(|s| s.parse().expect("Anzahl"))
        .unwrap_or(2000);
    let width: u32 = pos
        .next()
        .map(|s| s.parse().expect("Breite"))
        .unwrap_or(2400);
    let height = width * 2 / 3;

    (0..count).into_par_iter().for_each(|i| {
        let year = 2015 + (i % 10);
        let month = 1 + (i / 10) % 12;
        let dir = dest.join(year.to_string()).join(format!("{month:02}"));
        std::fs::create_dir_all(&dir).unwrap();
        let hue = (i * 37 % 360) as f32;
        let img = RgbImage::from_fn(width, height, |x, y| {
            let fx = x as f32 / width as f32;
            let fy = y as f32 / height as f32;
            let r = ((hue / 360.0 + fx) * 255.0) as u8;
            let g = (fy * 255.0) as u8;
            let b = (((x / 64 + y / 64 + i as u32) % 2) * 120 + 60) as u8;
            Rgb([r, g, b])
        });
        let mut jpeg = Vec::new();
        img.write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .unwrap();
        if with_exif {
            // APP1-Segment „Exif\0\0“ direkt hinter dem SOI-Marker einfügen
            let tiff = exif_block(i, year, month);
            let len = (tiff.len() + 8) as u16;
            let mut seg = vec![0xFF, 0xE1];
            seg.extend_from_slice(&len.to_be_bytes());
            seg.extend_from_slice(b"Exif\0\0");
            seg.extend_from_slice(&tiff);
            jpeg.splice(2..2, seg);
        }
        std::fs::write(dir.join(format!("IMG_{i:06}.jpg")), jpeg).unwrap();
    });
    println!("{count} Testbilder in {} erzeugt", dest.display());
}
