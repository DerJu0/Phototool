//! Erzeugt einen synthetischen Fotobestand für Last- und Geschwindigkeitstests.
//!
//! ```text
//! cargo run --release --example gen_testdata -- <ZIELORDNER> [ANZAHL] [BREITE]
//! ```
//!
//! Die Bilder haben kein EXIF – das ist der *langsamste* Fall für Phototool
//! (keine eingebettete Vorschau, volle JPEG-Dekodierung mit DCT-Skalierung).

use image::{Rgb, RgbImage};
use rayon::prelude::*;
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let dest = PathBuf::from(args.next().expect("Zielordner angeben"));
    let count: usize = args
        .next()
        .map(|s| s.parse().expect("Anzahl"))
        .unwrap_or(2000);
    let width: u32 = args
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
        img.save(dir.join(format!("IMG_{i:06}.jpg"))).unwrap();
    });
    println!("{count} Testbilder in {} erzeugt", dest.display());
}
