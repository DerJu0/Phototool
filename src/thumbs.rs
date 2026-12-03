//! Thumbnail-Erzeugung und persistenter Thumbnail-Cache.
//!
//! Strategie (schnellster Weg zuerst):
//! 1. Fertiges Thumbnail aus dem Cache (kleines JPEG, ~10–20 kB)
//! 2. Eingebettete EXIF-Vorschau – es müssen nur die ersten Kilobytes der Datei
//!    gelesen werden, ideal für langsame HDDs/NAS
//! 3. JPEG mit DCT-Skalierung (1/2, 1/4, 1/8) dekodieren – ein Bruchteil der
//!    Arbeit einer vollständigen Dekodierung
//! 4. Andere Formate vollständig dekodieren

use crate::exifinfo::{embedded_jpegs, info_from_exif, read_exif};
use crate::util::{file_kind, FileKind};
use anyhow::{bail, Context, Result};
use image::{DynamicImage, GrayImage, RgbImage};
use std::fs::File;
use std::io::{BufReader, BufWriter, Cursor, Read};
use std::path::{Path, PathBuf};

/// Kantenlänge der gespeicherten Thumbnails (Pixel).
pub const THUMB_SIZE: u32 = 256;
/// Größere Stufe für große Kacheln – wird nur bei Bedarf (beim Ansehen) erzeugt.
pub const THUMB_LARGE: u32 = 768;
/// Eingebettete Vorschauen werden ab dieser Kantenlänge verwendet.
pub const MIN_EMBEDDED: u32 = 160;

pub struct ThumbCache {
    dir: PathBuf,
    size: u32,
}

impl ThumbCache {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            size: THUMB_SIZE,
        }
    }

    /// Cache-Datei für eine Fotodatei. Der Schlüssel enthält Pfad, Größe und
    /// Änderungszeit – geänderte Dateien bekommen automatisch neue Thumbnails.
    pub fn cache_path(&self, path: &str, size: u64, mtime: i64) -> PathBuf {
        self.cache_path_px(path, size, mtime, self.size)
    }

    /// Cache-Datei für eine bestimmte Stufe (Kantenlänge `px`).
    pub fn cache_path_px(&self, path: &str, size: u64, mtime: i64, px: u32) -> PathBuf {
        let mut key = Vec::with_capacity(path.len() + 20);
        key.extend_from_slice(path.as_bytes());
        key.extend_from_slice(&size.to_le_bytes());
        key.extend_from_slice(&mtime.to_le_bytes());
        key.extend_from_slice(&px.to_le_bytes());
        let h = format!("{:016x}", xxhash_rust::xxh3::xxh3_64(&key));
        self.dir.join(&h[..2]).join(format!("{h}.jpg"))
    }

    pub fn exists(&self, path: &str, size: u64, mtime: i64) -> bool {
        self.cache_path(path, size, mtime).exists()
    }

    /// Thumbnail laden; fehlt es im Cache, wird es erzeugt und gespeichert.
    pub fn get(&self, path: &str, size: u64, mtime: i64) -> Result<RgbImage> {
        self.get_px(path, size, mtime, self.size)
    }

    /// Wie [`Self::get`], aber für eine bestimmte Stufe (z. B. [`THUMB_LARGE`]).
    pub fn get_px(&self, path: &str, size: u64, mtime: i64, px: u32) -> Result<RgbImage> {
        let cp = self.cache_path_px(path, size, mtime, px);
        if let Ok(data) = std::fs::read(&cp) {
            if let Ok(img) = image::load_from_memory_with_format(&data, image::ImageFormat::Jpeg) {
                return Ok(img.to_rgb8());
            }
        }
        let img = generate_thumbnail(Path::new(path), px)?;
        // Ein Schreibfehler im Cache (z. B. voller Datenträger) soll die Anzeige nicht verhindern.
        let _ = save_jpeg(&cp, &img, if px > THUMB_SIZE { 85 } else { 82 });
        Ok(img)
    }

    /// Erzeugt das Thumbnail nur, falls es noch nicht existiert. `true` = neu erzeugt.
    pub fn ensure(&self, path: &str, size: u64, mtime: i64) -> Result<bool> {
        let cp = self.cache_path(path, size, mtime);
        if cp.exists() {
            return Ok(false);
        }
        let img = generate_thumbnail(Path::new(path), self.size)?;
        save_jpeg(&cp, &img, 82)?;
        Ok(true)
    }
}

fn save_jpeg(path: &Path, img: &RgbImage, quality: u8) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut w = BufWriter::new(File::create(&tmp)?);
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, quality);
        image::ImageEncoder::write_image(
            enc,
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgb8,
        )?;
    }
    std::fs::rename(&tmp, path).or_else(|e| {
        let _ = std::fs::remove_file(&tmp);
        // Ein paralleler Worker war schneller – kein Fehler.
        if path.exists() {
            Ok(())
        } else {
            Err(e)
        }
    })?;
    Ok(())
}

/// Dekodiert ein JPEG mit DCT-Skalierung, sodass die lange Kante mindestens
/// `target` Pixel hat. Ist das Bild kleiner als `min_dim`, wird `None` geliefert.
pub fn decode_jpeg<R: Read>(reader: R, target: u32, min_dim: u32) -> Result<Option<DynamicImage>> {
    let mut dec = jpeg_decoder::Decoder::new(reader);
    dec.read_info()?;
    let info = dec.info().context("JPEG ohne Header")?;
    let (w, h) = (info.width as u32, info.height as u32);
    if w.max(h) < min_dim || w == 0 || h == 0 {
        return Ok(None);
    }
    let s = (target as f32 / w.max(h) as f32).min(1.0);
    let rw = ((w as f32 * s).ceil() as u32).clamp(1, u16::MAX as u32) as u16;
    let rh = ((h as f32 * s).ceil() as u32).clamp(1, u16::MAX as u32) as u16;
    dec.scale(rw, rh)?;
    let pixels = dec.decode()?;
    let info = dec.info().context("JPEG ohne Header")?;
    let (w, h) = (info.width as u32, info.height as u32);
    use jpeg_decoder::PixelFormat;
    let img = match info.pixel_format {
        PixelFormat::RGB24 => DynamicImage::ImageRgb8(
            RgbImage::from_raw(w, h, pixels).context("Ungültige JPEG-Daten")?,
        ),
        PixelFormat::L8 => DynamicImage::ImageLuma8(
            GrayImage::from_raw(w, h, pixels).context("Ungültige JPEG-Daten")?,
        ),
        PixelFormat::L16 => {
            let px: Vec<u8> = pixels.chunks_exact(2).map(|c| c[0]).collect();
            DynamicImage::ImageLuma8(GrayImage::from_raw(w, h, px).context("Ungültige JPEG-Daten")?)
        }
        PixelFormat::CMYK32 => {
            let px: Vec<u8> = pixels
                .chunks_exact(4)
                .flat_map(|c| {
                    let k = c[3] as u32;
                    [
                        (c[0] as u32 * k / 255) as u8,
                        (c[1] as u32 * k / 255) as u8,
                        (c[2] as u32 * k / 255) as u8,
                    ]
                })
                .collect();
            DynamicImage::ImageRgb8(RgbImage::from_raw(w, h, px).context("Ungültige JPEG-Daten")?)
        }
    };
    Ok(Some(img))
}

/// Wendet die EXIF-Ausrichtung an.
pub fn apply_orientation(img: DynamicImage, orientation: u8) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Schneidet schwarze Balken eingebetteter Vorschauen weg (z. B. 160×120-Thumbnail
/// eines 3:2-Fotos), indem auf das Seitenverhältnis des Originals zentriert zugeschnitten wird.
fn crop_to_aspect(img: DynamicImage, width: Option<u32>, height: Option<u32>) -> DynamicImage {
    let (Some(ow), Some(oh)) = (width, height) else {
        return img;
    };
    if ow == 0 || oh == 0 {
        return img;
    }
    let target = ow as f32 / oh as f32;
    let (w, h) = (img.width(), img.height());
    let cur = w as f32 / h as f32;
    // Hoch-/Querformat-Vertauschung bei RAWs ignorieren
    if (cur - target).abs() < 0.02 || (cur > 1.0) != (target > 1.0) {
        return img;
    }
    if cur < target {
        let nh = ((w as f32 / target).round() as u32).clamp(1, h);
        img.crop_imm(0, (h - nh) / 2, w, nh)
    } else {
        let nw = ((h as f32 * target).round() as u32).clamp(1, w);
        img.crop_imm((w - nw) / 2, 0, nw, h)
    }
}

fn decode_any(path: &Path, kind: FileKind, target: u32, min_embedded: u32) -> Result<DynamicImage> {
    let exif = match kind {
        FileKind::Jpeg | FileKind::Raw => read_exif(path),
        FileKind::Other => {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if matches!(
                ext.as_str(),
                "tif" | "tiff" | "heic" | "heif" | "webp" | "png"
            ) {
                read_exif(path)
            } else {
                None
            }
        }
    };
    let info = exif.as_ref().map(info_from_exif).unwrap_or_default();

    let mut img = None;
    if let Some(ex) = &exif {
        let candidates = embedded_jpegs(ex);
        // Für Previews (großes target) nur die größte Vorschau probieren.
        let iter: Box<dyn Iterator<Item = &&[u8]>> = if target > THUMB_SIZE {
            Box::new(candidates.iter().rev().take(1))
        } else {
            Box::new(candidates.iter())
        };
        for c in iter {
            let min = if kind == FileKind::Raw && target > THUMB_SIZE {
                0
            } else {
                min_embedded
            };
            if let Ok(Some(i)) = decode_jpeg(Cursor::new(*c), target, min) {
                img = Some(crop_to_aspect(i, info.width, info.height));
                break;
            }
        }
    }

    let img = match img {
        Some(i) => i,
        None => match kind {
            FileKind::Jpeg => {
                let f = File::open(path)?;
                decode_jpeg(BufReader::with_capacity(256 * 1024, f), target, 0)?
                    .context("Leeres JPEG")?
            }
            FileKind::Other => image::ImageReader::open(path)?
                .with_guessed_format()?
                .decode()
                .with_context(|| format!("Format wird nicht unterstützt: {}", path.display()))?,
            FileKind::Raw => bail!("RAW-Datei ohne eingebettete Vorschau"),
        },
    };
    Ok(apply_orientation(img, info.orientation))
}

/// Erzeugt ein Thumbnail (lange Kante ≤ `max`).
pub fn generate_thumbnail(path: &Path, max: u32) -> Result<RgbImage> {
    let kind = file_kind(path).context("Unbekanntes Dateiformat")?;
    // Große Stufe: kleine EXIF-Vorschauen (meist 160 px) wären zu unscharf
    let min_embedded = if max > THUMB_SIZE { max } else { MIN_EMBEDDED };
    let img = decode_any(path, kind, max, min_embedded)?;
    Ok(if img.width() > max || img.height() > max {
        img.thumbnail(max, max).to_rgb8()
    } else {
        img.to_rgb8()
    })
}

/// Lädt eine große Vorschau (lange Kante ≤ `max`) für die Einzelansicht.
pub fn load_preview(path: &Path, max: u32) -> Result<RgbImage> {
    let kind = file_kind(path).context("Unbekanntes Dateiformat")?;
    let img = decode_any(path, kind, max, u32::MAX)?;
    Ok(if img.width() > max || img.height() > max {
        img.resize(max, max, image::imageops::FilterType::Triangle)
            .to_rgb8()
    } else {
        img.to_rgb8()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_jpeg(path: &Path, w: u32, h: u32) {
        let img = RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        img.save(path).unwrap();
    }

    #[test]
    fn thumbnail_and_cache() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("foto.jpg");
        write_jpeg(&src, 1600, 1200);

        let t = generate_thumbnail(&src, THUMB_SIZE).unwrap();
        assert_eq!(t.width(), 256);
        assert_eq!(t.height(), 192);

        let cache = ThumbCache::new(dir.path().join("cache"));
        let p = src.to_string_lossy().to_string();
        assert!(!cache.exists(&p, 1, 2));
        assert!(cache.ensure(&p, 1, 2).unwrap());
        assert!(cache.exists(&p, 1, 2));
        assert!(!cache.ensure(&p, 1, 2).unwrap());
        let img = cache.get(&p, 1, 2).unwrap();
        assert_eq!((img.width(), img.height()), (256, 192));
        // Geänderte Datei -> anderer Cache-Schlüssel
        assert!(!cache.exists(&p, 1, 3));
        // Große Stufe liegt getrennt im Cache
        let big = cache.get_px(&p, 1, 2, THUMB_LARGE).unwrap();
        assert_eq!((big.width(), big.height()), (768, 576));
        assert!(cache.cache_path_px(&p, 1, 2, THUMB_LARGE).exists());
        assert_ne!(
            cache.cache_path_px(&p, 1, 2, THUMB_LARGE),
            cache.cache_path(&p, 1, 2)
        );

        let prev = load_preview(&src, 800).unwrap();
        assert_eq!(prev.width(), 800);
    }

    #[test]
    fn png_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("bild.png");
        RgbImage::new(300, 600).save(&src).unwrap();
        let t = generate_thumbnail(&src, 100).unwrap();
        assert_eq!((t.width(), t.height()), (50, 100));
    }

    #[test]
    fn orientation() {
        let img = DynamicImage::ImageRgb8(RgbImage::new(40, 20));
        assert_eq!(apply_orientation(img.clone(), 6).width(), 20);
        assert_eq!(apply_orientation(img.clone(), 3).width(), 40);
        assert_eq!(apply_orientation(img, 8).height(), 40);
    }

    #[test]
    fn crop_letterbox() {
        let img = DynamicImage::ImageRgb8(RgbImage::new(160, 120));
        let c = crop_to_aspect(img, Some(6000), Some(4000));
        assert_eq!((c.width(), c.height()), (160, 107));
    }
}
