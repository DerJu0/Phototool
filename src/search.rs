//! Such-Syntax.
//!
//! Freie Wörter werden im gewählten Standardbereich gesucht. Zusätzlich lassen
//! sich Bereiche gezielt ansprechen und kombinieren (alle Bedingungen gelten zugleich):
//!
//! ```text
//! kamera:sony  objektiv:"FE 24-70"  kategorie:urlaub  tag:natur  #berge  name:IMG_12  pfad:2023
//! -tag:privat          (Ausschluss)
//! 01.01.2026  datum:03.2026  datum:2025  01.06.2025..15.06.2025   (Datum / Zeitraum)
//! ```

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SearchScope {
    #[default]
    All,
    Name,
    Camera,
    Lens,
    Category,
    Tag,
    Path,
    /// Aufnahmedatum: Tag, Monat, Jahr oder Zeitraum
    Date,
    /// Mindestanzahl Sterne (`sterne:3`, genau: `sterne:=3`)
    Rating,
    /// Farbmarke (`farbe:rot`)
    Label,
    /// Bildformat (`format:quer`, `format:hoch`, `format:quadrat`)
    Format,
    /// Gespeicherter Ort (`ort:nürburgring`)
    Place,
}

impl SearchScope {
    pub const ALL: [SearchScope; 12] = [
        SearchScope::All,
        SearchScope::Name,
        SearchScope::Camera,
        SearchScope::Lens,
        SearchScope::Category,
        SearchScope::Tag,
        SearchScope::Path,
        SearchScope::Date,
        SearchScope::Rating,
        SearchScope::Label,
        SearchScope::Format,
        SearchScope::Place,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SearchScope::All => "Alles",
            SearchScope::Name => "Name",
            SearchScope::Camera => "Kamera",
            SearchScope::Lens => "Objektiv",
            SearchScope::Category => "Kategorie",
            SearchScope::Tag => "Unterkategorie",
            SearchScope::Path => "Pfad",
            SearchScope::Date => "Datum",
            SearchScope::Rating => "Sterne",
            SearchScope::Label => "Farbe",
            SearchScope::Format => "Format",
            SearchScope::Place => "Ort",
        }
    }

    /// Präfix für die Such-Syntax (`kamera:` …).
    pub fn key(self) -> &'static str {
        match self {
            SearchScope::All => "alles",
            SearchScope::Name => "name",
            SearchScope::Camera => "kamera",
            SearchScope::Lens => "objektiv",
            SearchScope::Category => "kategorie",
            SearchScope::Tag => "tag",
            SearchScope::Path => "pfad",
            SearchScope::Date => "datum",
            SearchScope::Rating => "sterne",
            SearchScope::Label => "farbe",
            SearchScope::Format => "format",
            SearchScope::Place => "ort",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Some(match k.to_lowercase().as_str() {
            "alles" | "all" => SearchScope::All,
            "name" | "datei" | "file" | "dateiname" => SearchScope::Name,
            "kamera" | "camera" | "cam" | "modell" | "model" => SearchScope::Camera,
            "objektiv" | "lens" | "linse" => SearchScope::Lens,
            "kategorie" | "category" | "kat" | "cat" => SearchScope::Category,
            "tag" | "tags" | "unterkategorie" | "unterkat" | "sub" => SearchScope::Tag,
            "pfad" | "path" | "ordner" | "folder" => SearchScope::Path,
            "datum" | "date" | "am" | "zeitraum" => SearchScope::Date,
            "sterne" | "stern" | "stars" | "rating" | "bewertung" => SearchScope::Rating,
            "farbe" | "color" | "label" | "farbmarke" => SearchScope::Label,
            "format" | "ausrichtung" | "orientation" | "seitenformat" => SearchScope::Format,
            "ort" | "orte" | "place" | "location" | "standort" => SearchScope::Place,
            _ => return None,
        })
    }
}

/// `ort:keiner` (bzw. `ohne`, `kein`, `none`, `-`) meint Fotos ohne Standort.
pub fn is_no_place(value: &str) -> bool {
    matches!(
        value.trim().to_lowercase().as_str(),
        "keiner" | "kein" | "keine" | "ohne" | "none" | "-"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub scope: SearchScope,
    pub value: String,
    pub negate: bool,
}

impl Term {
    /// Darstellung in Such-Syntax (mit Anführungszeichen bei Leerzeichen).
    pub fn to_query(&self) -> String {
        let v = if self.value.contains(char::is_whitespace) {
            format!("\"{}\"", self.value)
        } else {
            self.value.clone()
        };
        let neg = if self.negate { "-" } else { "" };
        format!("{neg}{}:{v}", self.scope.key())
    }
}

/// Zerlegt eine Eingabe in Wörter; Anführungszeichen halten Leerzeichen zusammen.
fn tokenize(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in input.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn parse(input: &str, default: SearchScope) -> Vec<Term> {
    let mut terms = Vec::new();
    for tok in tokenize(input) {
        let (negate, tok) = match tok.strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (true, rest.to_string()),
            _ => (false, tok),
        };
        let (mut scope, value, explicit) = if let Some(rest) = tok.strip_prefix('#') {
            (SearchScope::Tag, rest.to_string(), true)
        } else if let Some((k, v)) = tok.split_once(':') {
            match SearchScope::from_key(k) {
                Some(s) => (s, v.to_string(), true),
                None => (default, tok.clone(), false),
            }
        } else {
            (default, tok, false)
        };
        let value = value.replace('"', "").trim().to_string();
        // Ein freies Wort, das wie ein Datum aussieht (01.01.2026, 2026-01-01, 03.2026,
        // Zeiträume mit ".."), wird automatisch als Datum gesucht.
        if !explicit && scope == SearchScope::All && parse_date_range(&value, false).is_some() {
            scope = SearchScope::Date;
        }
        if !value.is_empty() {
            terms.push(Term {
                scope,
                value,
                negate,
            });
        }
    }
    terms
}

// ------------------------------------------------------------------ Datum

/// Kalenderdatum (Jahr, Monat, Tag).
pub type Ymd = (i32, u32, u32);

/// Zeitraum [start, end) – end ist exklusiv.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    pub start: Ymd,
    pub end: Ymd,
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

pub fn next_day((y, m, d): Ymd) -> Ymd {
    if d < days_in_month(y, m) {
        (y, m, d + 1)
    } else if m < 12 {
        (y, m + 1, 1)
    } else {
        (y + 1, 1, 1)
    }
}

pub fn next_month((y, m, _): Ymd) -> Ymd {
    if m < 12 {
        (y, m + 1, 1)
    } else {
        (y + 1, 1, 1)
    }
}

/// Wochentag, 0 = Montag … 6 = Sonntag.
pub fn weekday((y, m, d): Ymd) -> u32 {
    // Zeller-artige Formel (Sakamoto)
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let w = (y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d as i32).rem_euclid(7);
    ((w + 6) % 7) as u32
}

/// YYYY-MM-DD – direkt vergleichbar mit der Datumsspalte der Datenbank.
pub fn ymd_key((y, m, d): Ymd) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

/// TT.MM.JJJJ
pub fn ymd_de((y, m, d): Ymd) -> String {
    format!("{d:02}.{m:02}.{y:04}")
}

fn num(s: &str, max_len: usize) -> Option<u32> {
    (!s.is_empty() && s.len() <= max_len && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn year(s: &str) -> Option<i32> {
    let y = num(s, 4)? as i32;
    let y = match s.len() {
        2 => {
            if y < 70 {
                2000 + y
            } else {
                1900 + y
            }
        }
        4 => y,
        _ => return None,
    };
    (1800..=2200).contains(&y).then_some(y)
}

fn valid(y: i32, m: u32, d: u32) -> Option<Ymd> {
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then_some((y, m, d))
}

/// Ein einzelner Zeitpunkt: Tag, Monat oder (mit `allow_year`) Jahr.
fn parse_point(s: &str, allow_year: bool) -> Option<DateRange> {
    let s = s.trim().trim_end_matches('.');
    let dot: Vec<&str> = s.split('.').collect();
    let dash: Vec<&str> = s.split(['-', '/']).collect();
    let day = |ymd: Ymd| DateRange {
        start: ymd,
        end: next_day(ymd),
    };
    let month = |y: i32, m: u32| {
        valid(y, m, 1).map(|s| DateRange {
            start: s,
            end: next_month(s),
        })
    };
    match (dot.len(), dash.len()) {
        // 01.01.2026 / 1.1.26
        (3, 1) => valid(year(dot[2])?, num(dot[1], 2)?, num(dot[0], 2)?).map(day),
        // 03.2026
        (2, 1) if dot[1].len() == 4 => month(year(dot[1])?, num(dot[0], 2)?),
        // 2026-01-01
        (1, 3) if dash[0].len() == 4 => {
            valid(year(dash[0])?, num(dash[1], 2)?, num(dash[2], 2)?).map(day)
        }
        // 2026-03
        (1, 2) if dash[0].len() == 4 => month(year(dash[0])?, num(dash[1], 2)?),
        // 2026
        (1, 1) if allow_year && s.len() == 4 => {
            let y = year(s)?;
            Some(DateRange {
                start: (y, 1, 1),
                end: (y + 1, 1, 1),
            })
        }
        _ => None,
    }
}

/// Datum oder Zeitraum: `01.01.2026`, `03.2026`, `2026-01-01`, `2026` (nur mit
/// `allow_year`), `01.06.2025..15.06.2025`.
pub fn parse_date_range(s: &str, allow_year: bool) -> Option<DateRange> {
    let s = s.trim();
    if let Some((a, b)) = s.split_once("..").or_else(|| s.split_once('–')) {
        let a = parse_point(a, true)?;
        let b = parse_point(b, true)?;
        return (a.start < b.end).then_some(DateRange {
            start: a.start,
            end: b.end,
        });
    }
    parse_point(s, allow_year)
}

/// Das Wort, an dem gerade getippt wird (für Vorschläge): (Startindex in Bytes, Wort).
pub fn current_word(input: &str) -> (usize, &str) {
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in input.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c.is_whitespace() && !quoted {
            start = i + c.len_utf8();
        }
    }
    (start, &input[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(scope: SearchScope, v: &str, negate: bool) -> Term {
        Term {
            scope,
            value: v.into(),
            negate,
        }
    }

    #[test]
    fn parsing() {
        use SearchScope::*;
        assert_eq!(parse("", All), vec![]);
        assert_eq!(parse("  urlaub  ", Name), vec![t(Name, "urlaub", false)]);
        assert_eq!(
            parse(
                r#"kamera:"Sony ILCE-7M3" Objektiv:50mm #natur -tag:privat"#,
                All
            ),
            vec![
                t(Camera, "Sony ILCE-7M3", false),
                t(Lens, "50mm", false),
                t(Tag, "natur", false),
                t(Tag, "privat", true),
            ]
        );
        // Unbekannter Präfix bleibt Freitext
        assert_eq!(parse("12:30", All), vec![t(All, "12:30", false)]);
        assert_eq!(parse("kat:", All), vec![]);
        assert_eq!(parse("-", All), vec![t(All, "-", false)]);
    }

    #[test]
    fn dates() {
        use SearchScope::*;
        let r = parse_date_range("01.01.2026", false).unwrap();
        assert_eq!((r.start, r.end), ((2026, 1, 1), (2026, 1, 2)));
        assert_eq!(
            parse_date_range("31.12.2025", false).unwrap().end,
            (2026, 1, 1)
        );
        assert_eq!(
            parse_date_range("1.2.24", false).unwrap().start,
            (2024, 2, 1)
        );
        assert_eq!(
            parse_date_range("29.02.2024", false).unwrap().end,
            (2024, 3, 1)
        );
        assert!(parse_date_range("29.02.2025", false).is_none());
        assert!(parse_date_range("32.01.2026", false).is_none());
        let m = parse_date_range("12.2025", false).unwrap();
        assert_eq!((m.start, m.end), ((2025, 12, 1), (2026, 1, 1)));
        assert_eq!(
            parse_date_range("2026-03", false).unwrap().end,
            (2026, 4, 1)
        );
        assert!(parse_date_range("2026", false).is_none());
        assert_eq!(parse_date_range("2026", true).unwrap().end, (2027, 1, 1));
        let z = parse_date_range("01.06.2025..15.06.2025", false).unwrap();
        assert_eq!((z.start, z.end), ((2025, 6, 1), (2025, 6, 16)));
        assert!(parse_date_range("15.06.2025..01.06.2025", false).is_none());
        // Automatische Erkennung im Bereich „Alles“, nicht bei Name
        assert_eq!(parse("01.01.2026", All)[0].scope, Date);
        assert_eq!(parse("01.01.2026", Name)[0].scope, Name);
        assert_eq!(parse("datum:2026", All)[0].scope, Date);
        assert_eq!(parse("IMG_2026", All)[0].scope, All);
        assert_eq!(weekday((2026, 1, 1)), 3); // Donnerstag
        assert_eq!(weekday((2024, 2, 26)), 0); // Montag
    }

    #[test]
    fn roundtrip_and_word() {
        let term = t(SearchScope::Lens, "FE 24-70", false);
        assert_eq!(term.to_query(), r#"objektiv:"FE 24-70""#);
        assert_eq!(parse(&term.to_query(), SearchScope::All), vec![term]);
        assert_eq!(current_word("tag:natur kam"), (10, "kam"));
        assert_eq!(current_word(r#"kamera:"Sony A"#), (0, r#"kamera:"Sony A"#));
        assert_eq!(current_word("abc "), (4, ""));
    }
}
