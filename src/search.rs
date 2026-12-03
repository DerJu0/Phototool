//! Such-Syntax.
//!
//! Freie Wörter werden im gewählten Standardbereich gesucht. Zusätzlich lassen
//! sich Bereiche gezielt ansprechen und kombinieren (alle Bedingungen gelten zugleich):
//!
//! ```text
//! kamera:sony  objektiv:"FE 24-70"  kategorie:urlaub  tag:natur  #berge  name:IMG_12  pfad:2023
//! -tag:privat          (Ausschluss)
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
}

impl SearchScope {
    pub const ALL: [SearchScope; 7] = [
        SearchScope::All,
        SearchScope::Name,
        SearchScope::Camera,
        SearchScope::Lens,
        SearchScope::Category,
        SearchScope::Tag,
        SearchScope::Path,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SearchScope::All => "Alles",
            SearchScope::Name => "Name",
            SearchScope::Camera => "Kamera",
            SearchScope::Lens => "Objektiv",
            SearchScope::Category => "Kategorie",
            SearchScope::Tag => "Tag",
            SearchScope::Path => "Pfad",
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
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Some(match k.to_lowercase().as_str() {
            "alles" | "all" => SearchScope::All,
            "name" | "datei" | "file" | "dateiname" => SearchScope::Name,
            "kamera" | "camera" | "cam" | "modell" | "model" => SearchScope::Camera,
            "objektiv" | "lens" | "linse" => SearchScope::Lens,
            "kategorie" | "category" | "kat" | "cat" => SearchScope::Category,
            "tag" | "tags" => SearchScope::Tag,
            "pfad" | "path" | "ordner" | "folder" => SearchScope::Path,
            _ => return None,
        })
    }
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
        let (scope, value) = if let Some(rest) = tok.strip_prefix('#') {
            (SearchScope::Tag, rest.to_string())
        } else if let Some((k, v)) = tok.split_once(':') {
            match SearchScope::from_key(k) {
                Some(s) => (s, v.to_string()),
                None => (default, tok.clone()),
            }
        } else {
            (default, tok)
        };
        let value = value.replace('"', "").trim().to_string();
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
    fn roundtrip_and_word() {
        let term = t(SearchScope::Lens, "FE 24-70", false);
        assert_eq!(term.to_query(), r#"objektiv:"FE 24-70""#);
        assert_eq!(parse(&term.to_query(), SearchScope::All), vec![term]);
        assert_eq!(current_word("tag:natur kam"), (10, "kam"));
        assert_eq!(current_word(r#"kamera:"Sony A"#), (0, r#"kamera:"Sony A"#));
        assert_eq!(current_word("abc "), (4, ""));
    }
}
