//! Update-Hinweis: fragt das neueste Release auf GitHub ab und vergleicht es
//! mit der eigenen Version.
//!
//! Es wird nur die öffentliche Release-Seite des Projekts abgerufen – ohne
//! Anmeldung und ohne Daten über die Bibliothek oder den Rechner.

use anyhow::{bail, Context, Result};
use std::time::Duration;

/// GitHub-Projekt aus `Cargo.toml` (`repository`).
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Eigene Version (aus dem Git-Tag, siehe build.rs).
pub const VERSION: &str = env!("APP_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// z. B. „0.2.0“
    pub version: String,
    /// Release-Seite auf GitHub
    pub url: String,
}

/// „v1.2.3“, „1.2.3-dev+abc“, „1.2“ → (1, 2, 3, Vorabversion?)
pub fn parse_version(s: &str) -> Option<(u64, u64, u64, bool)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core_end = s.find(['-', '+']).unwrap_or(s.len());
    let pre = s[core_end..].starts_with('-');
    let mut it = s[..core_end].split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next().map_or(Some(0), |x| x.parse().ok())?;
    let patch = it.next().map_or(Some(0), |x| x.parse().ok())?;
    Some((major, minor, patch, pre))
}

/// Ist `latest` neuer als `current`? Eine Entwicklerversion („0.2.0-dev“) gilt
/// als älter als das fertige Release „0.2.0“; „0.2.0+3.abc“ (nach dem Release
/// gebaut) dagegen nicht.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some((a, b, c, _)), Some((x, y, z, pre))) => {
            (a, b, c) > (x, y, z) || ((a, b, c) == (x, y, z) && pre)
        }
        _ => false,
    }
}

/// Liest einen Text-Wert aus einfachem JSON (`"key": "wert"`).
fn json_str(body: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let rest = &body[body.find(&pat)? + pat.len()..];
    let rest = rest
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// Neuestes veröffentlichtes Release (ohne Entwürfe/Vorabversionen).
/// `Ok(None)`, wenn es noch keines gibt.
pub fn latest_release() -> Result<Option<Release>> {
    let path = REPOSITORY
        .trim_end_matches('/')
        .strip_prefix("https://github.com/")
        .context("Kein GitHub-Projekt hinterlegt")?;
    let url = format!("https://api.github.com/repos/{path}/releases/latest");
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .user_agent(&format!("Phototool/{VERSION}"))
        .build();
    let body = match agent
        .get(&url)
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(r) => r.into_string()?,
        // 404 = noch kein Release veröffentlicht
        Err(ureq::Error::Status(404, _)) => return Ok(None),
        Err(ureq::Error::Status(code, _)) => bail!("GitHub antwortet mit Fehler {code}"),
        Err(e) => return Err(e).context("GitHub nicht erreichbar"),
    };
    let tag = json_str(&body, "tag_name").context("Unerwartete Antwort von GitHub")?;
    let page = json_str(&body, "html_url").unwrap_or_else(|| format!("{REPOSITORY}/releases"));
    Ok(Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        url: page,
    }))
}

/// Prüft auf ein neueres Release als die eigene Version.
pub fn check() -> Result<Option<Release>> {
    Ok(latest_release()?.filter(|r| is_newer(&r.version, VERSION)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3, false)));
        assert_eq!(parse_version("0.1.0-dev+abc"), Some((0, 1, 0, true)));
        assert_eq!(parse_version("0.2.0+3.abc1234"), Some((0, 2, 0, false)));
        assert_eq!(parse_version("2.1"), Some((2, 1, 0, false)));
        assert_eq!(parse_version("abc"), None);

        assert!(is_newer("v0.2.0", "0.1.0-dev+abc"));
        assert!(is_newer("0.1.0", "0.1.0-dev+abc")); // fertiges Release > Entwicklerstand
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.2.0+3.abc")); // nach dem Release gebaut
        assert!(!is_newer("0.1.9", "0.2.0"));
        assert!(is_newer("1.10.0", "1.9.9"));
        assert!(!is_newer("kaputt", "0.1.0"));
    }

    #[test]
    fn json() {
        let body = r#"{"url":"x","html_url": "https://github.com/a/b/releases/tag/v0.2.0",
                       "tag_name" : "v0.2.0","name":"Version \"2\" ä"}"#;
        assert_eq!(json_str(body, "tag_name").as_deref(), Some("v0.2.0"));
        assert_eq!(
            json_str(body, "html_url").as_deref(),
            Some("https://github.com/a/b/releases/tag/v0.2.0")
        );
        assert_eq!(json_str(body, "name").as_deref(), Some("Version \"2\" ä"));
        assert_eq!(json_str(body, "fehlt"), None);
    }
}
