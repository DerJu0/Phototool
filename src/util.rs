//! Kleine Hilfsfunktionen: Dateitypen, Datumsformatierung, Zahlenformatierung.

use std::path::Path;

/// JPEG-Endungen – werden mit DCT-Skalierung besonders schnell dekodiert.
pub const JPEG_EXT: &[&str] = &["jpg", "jpeg", "jpe", "jfif"];
/// RAW-Formate – Vorschau stammt aus dem eingebetteten JPEG.
pub const RAW_EXT: &[&str] = &[
    "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "dng", "orf", "rw2", "raf", "pef", "srw",
    "3fr", "iiq", "x3f",
];
/// Sonstige Bildformate.
pub const OTHER_EXT: &[&str] = &[
    "png", "webp", "tif", "tiff", "gif", "bmp", "heic", "heif", "avif",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Jpeg,
    Raw,
    Other,
}

/// Ermittelt anhand der Dateiendung, ob (und welche Art von) Foto vorliegt.
pub fn file_kind(path: &Path) -> Option<FileKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let ext = ext.as_str();
    if JPEG_EXT.contains(&ext) {
        Some(FileKind::Jpeg)
    } else if RAW_EXT.contains(&ext) {
        Some(FileKind::Raw)
    } else if OTHER_EXT.contains(&ext) {
        Some(FileKind::Other)
    } else {
        None
    }
}

/// Verzeichnisse, die beim Scan übersprungen werden (Systemordner, NAS-Thumbnails …).
pub fn is_ignored_dir(name: &str) -> bool {
    name.starts_with('.')
        || name.eq_ignore_ascii_case("@eaDir")
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
        || name.eq_ignore_ascii_case("#recycle")
        || name.eq_ignore_ascii_case("#snapshot")
}

/// Tage seit 1970-01-01 → (Jahr, Monat, Tag). Algorithmus nach Howard Hinnant.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Unix-Zeitstempel (UTC) → `YYYY-MM-DD HH:MM:SS`.
pub fn format_unix(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Aktuelle Zeit als `YYYY-MM-DD HH:MM:SS` (UTC).
pub fn now_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_unix(secs)
}

/// EXIF-Datum (`2021:05:03 12:34:56`) → `2021-05-03 12:34:56`.
/// Liefert `None` für leere oder offensichtlich ungültige Werte (`0000:00:00 …`).
pub fn parse_exif_datetime(s: &str) -> Option<String> {
    let s = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let b = s.as_bytes();
    if b.len() < 10 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> {
        let part = b.get(r)?;
        if part.iter().all(u8::is_ascii_digit) {
            std::str::from_utf8(part).ok()?.parse().ok()
        } else {
            None
        }
    };
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    if !(1800..=2200).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let (h, mi, se) = if b.len() >= 19 {
        (num(11..13)?, num(14..16)?, num(17..19)?)
    } else {
        (0, 0, 0)
    };
    if h > 23 || mi > 59 || se > 60 {
        return None;
    }
    Some(format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{se:02}"))
}

/// Entfernt Zeichen, die in Datei-/Ordnernamen nicht erlaubt sind.
pub fn sanitize_filename(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    if trimmed.is_empty() {
        "_".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 1234567 → "1.234.567"
pub fn fmt_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Bytes → menschenlesbar (metrische Präfixe, Basis 1000).
pub fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 6] = ["B", "kB", "MB", "GB", "TB", "PB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", UNITS[u]).replace('.', ",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(file_kind(Path::new("a/B.JPG")), Some(FileKind::Jpeg));
        assert_eq!(file_kind(Path::new("x.nef")), Some(FileKind::Raw));
        assert_eq!(file_kind(Path::new("x.png")), Some(FileKind::Other));
        assert_eq!(file_kind(Path::new("x.txt")), None);
        assert_eq!(file_kind(Path::new("noext")), None);
    }

    #[test]
    fn dates() {
        assert_eq!(format_unix(0), "1970-01-01 00:00:00");
        assert_eq!(format_unix(951_782_400), "2000-02-29 00:00:00");
        assert_eq!(format_unix(1_700_000_000), "2023-11-14 22:13:20");
        assert_eq!(
            parse_exif_datetime("2021:05:03 12:34:56\0").as_deref(),
            Some("2021-05-03 12:34:56")
        );
        assert_eq!(
            parse_exif_datetime("2021:05:03").as_deref(),
            Some("2021-05-03 00:00:00")
        );
        assert_eq!(parse_exif_datetime("0000:00:00 00:00:00"), None);
        assert_eq!(parse_exif_datetime("    :  :     :  :  "), None);
    }

    #[test]
    fn formatting() {
        assert_eq!(fmt_count(0), "0");
        assert_eq!(fmt_count(1234), "1.234");
        assert_eq!(fmt_count(1234567), "1.234.567");
        assert_eq!(human_bytes(999), "999 B");
        assert_eq!(human_bytes(3_000_000_000_000), "3,0 TB");
        assert_eq!(
            sanitize_filename("Urlaub: 2024/Teil 1?"),
            "Urlaub_ 2024_Teil 1_"
        );
    }

    #[test]
    fn ignored() {
        assert!(is_ignored_dir("@eaDir"));
        assert!(is_ignored_dir(".git"));
        assert!(!is_ignored_dir("Urlaub"));
    }
}
