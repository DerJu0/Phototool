//! * Versionsnummer aus Git: Release-Builds auf GitHub erhalten den Tag
//!   (`v1.2.0` → `1.2.0`), lokale Builds den letzten Tag plus Commit
//!   (`1.2.0+3.abc1234`) bzw. ohne Tag `0.1.0-dev+abc1234`.
//!   Ergebnis steht im Programm als `env!("APP_VERSION")` bereit.
//! * Bettet unter Windows das App-Icon und die Versionsinfos in die .exe ein.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PHOTOTOOL_VERSION");
    // Neue Commits/Tags → Version neu bestimmen
    for p in [".git/HEAD", ".git/refs", ".git/packed-refs"] {
        if std::path::Path::new(p).exists() {
            println!("cargo:rerun-if-changed={p}");
        }
    }

    let pkg = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let version = match std::env::var("PHOTOTOOL_VERSION") {
        // Gesetzt vom Release-Workflow (Tag-Name, z. B. „v1.2.0“)
        Ok(v) if !v.trim().is_empty() => v.trim().trim_start_matches(['v', 'V']).to_string(),
        _ => git_describe()
            .map(|d| from_describe(&d, &pkg))
            .unwrap_or(pkg),
    };
    println!("cargo:rustc-env=APP_VERSION={version}");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "Phototool")
            .set("FileDescription", "Phototool \u{2013} Fotos kategorisieren")
            .set("ProductVersion", &version)
            .set("CompanyName", "Phototool")
            .set("LegalCopyright", "MIT-Lizenz");
        // Numerische Dateiversion aus „1.2.3…“ („1.2“ → 1.2.0)
        let core = version.split(['-', '+']).next().unwrap_or("");
        let mut nums: Vec<u64> = core
            .split('.')
            .take(3)
            .map(|s| s.parse().unwrap_or(0))
            .collect();
        nums.resize(3, 0);
        let v = (nums[0] << 48) | (nums[1] << 32) | (nums[2] << 16);
        res.set_version_info(winresource::VersionInfo::FILEVERSION, v);
        res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, v);
        if let Err(e) = res.compile() {
            // Ohne Windows-SDK (rc.exe) trotzdem bauen – nur eben ohne Icon.
            println!("cargo:warning=Icon konnte nicht eingebettet werden: {e}");
        }
    }
}

/// `git describe` – mit dem Git aus PATH oder (Windows) dem von GitHub Desktop.
fn git_describe() -> Option<String> {
    let mut candidates = vec![PathBuf::from("git")];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local).join("GitHubDesktop");
        if let Ok(rd) = std::fs::read_dir(&base) {
            let mut apps: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("app-"))
                })
                .collect();
            apps.sort();
            for a in apps.into_iter().rev() {
                candidates.push(a.join("resources/app/git/cmd/git.exe"));
            }
        }
    }
    for git in candidates {
        let out = Command::new(&git)
            .args([
                "describe", "--tags", "--match", "v[0-9]*", "--match", "V[0-9]*", "--always",
                "--dirty",
            ])
            .output();
        if let Ok(o) = out {
            if o.status.success() {
                let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

/// Wandelt die Ausgabe von `git describe` in eine Versionsnummer um.
fn from_describe(d: &str, pkg: &str) -> String {
    let (d, dirty) = match d.strip_suffix("-dirty") {
        Some(rest) => (rest, true),
        None => (d, false),
    };
    let dirty = if dirty { ".geaendert" } else { "" };
    match d.strip_prefix(['v', 'V']) {
        // „v1.2.0“ oder „v1.2.0-3-gabc1234“
        Some(rest) => {
            let parts: Vec<&str> = rest.rsplitn(3, '-').collect();
            if parts.len() == 3 && parts[0].starts_with('g') && parts[1].parse::<u32>().is_ok() {
                format!("{}+{}.{}{dirty}", parts[2], parts[1], &parts[0][1..])
            } else if dirty.is_empty() {
                rest.to_string()
            } else {
                format!("{rest}+{}", &dirty[1..])
            }
        }
        // Noch kein Tag: nur Commit-Hash
        None => format!("{pkg}-dev+{d}{dirty}"),
    }
}
