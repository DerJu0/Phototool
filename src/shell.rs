//! Dateien und Ordner im Dateimanager bzw. Standardprogramm öffnen.
//!
//! Unter Windows wird `explorer.exe` mit vollem Pfad gestartet (nicht über PATH
//! oder das Programmverzeichnis gesucht) und vorher das Recht abgegeben, sich in
//! den Vordergrund zu holen – sonst öffnet Windows das Explorer-Fenster oft
//! unbemerkt hinter Phototool.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Was [`reveal`] tatsächlich geöffnet hat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Revealed {
    /// Datei markiert bzw. Ordner geöffnet
    Exact,
    /// Datei fehlt, stattdessen der (noch vorhandene) Ordner
    Parent(PathBuf),
}

/// Zeigt eine Datei markiert im Dateimanager; Ordner werden direkt geöffnet.
/// Fehlt die Datei, wird – falls vorhanden – ihr Ordner geöffnet.
pub fn reveal(path: &Path) -> Result<Revealed> {
    if path.is_dir() {
        open_dir(path)?;
        return Ok(Revealed::Exact);
    }
    if !path.exists() {
        return match path.parent().filter(|d| d.is_dir()) {
            Some(dir) => {
                open_dir(dir)?;
                Ok(Revealed::Parent(dir.to_path_buf()))
            }
            None => bail!("{} wurde nicht gefunden", path.display()),
        };
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(explorer());
        // Eigene Kommandozeilen-Syntax des Explorers: /select,"Pfad"
        c.raw_arg(format!("/select,\"{}\"", path.display()));
        spawn(c)
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("open");
        c.arg("-R").arg(path);
        spawn(c)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        open_dir(path.parent().unwrap_or(path))?;
        Ok(Revealed::Exact)
    }
}

/// Öffnet eine Datei mit dem Standardprogramm bzw. einen Ordner im Dateimanager.
pub fn open(path: &Path) -> Result<()> {
    if !path.exists() {
        bail!("{} wurde nicht gefunden", path.display());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(explorer());
        c.raw_arg(format!("\"{}\"", path.display()));
        spawn(c).map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("open");
        c.arg(path);
        spawn(c).map(|_| ())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut c = Command::new("xdg-open");
        c.arg(path);
        spawn(c).map(|_| ())
    }
}

/// Öffnet eine Web-Adresse (nur http/https) im Standardbrowser.
pub fn open_url(url: &str) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains('"') {
        bail!("Keine gültige Web-Adresse: {url}");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(explorer());
        c.raw_arg(format!("\"{url}\""));
        spawn(c).map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = Command::new("open");
        c.arg(url);
        spawn(c).map(|_| ())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        spawn(c).map(|_| ())
    }
}

fn open_dir(dir: &Path) -> Result<()> {
    open(dir)
}

fn spawn(mut c: Command) -> Result<Revealed> {
    allow_foreground();
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Dateimanager lässt sich nicht starten")?;
    Ok(Revealed::Exact)
}

/// `C:\Windows\explorer.exe` (aus `%SystemRoot%`), sonst „explorer“.
#[cfg(windows)]
fn explorer() -> PathBuf {
    std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("windir"))
        .map(|w| PathBuf::from(w).join("explorer.exe"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("explorer.exe"))
}

/// Erlaubt dem gleich gestarteten Programm, sein Fenster nach vorn zu holen.
fn allow_foreground() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Öffnet echte Explorer-Fenster: `PHOTOTOOL_REVEAL=<Datei> cargo test -- --ignored reveal_manual`
    #[test]
    #[ignore]
    fn reveal_manual() {
        let f = PathBuf::from(std::env::var("PHOTOTOOL_REVEAL").unwrap());
        assert_eq!(reveal(&f).unwrap(), Revealed::Exact);
        assert_eq!(reveal(f.parent().unwrap()).unwrap(), Revealed::Exact);
        let gone = f.with_file_name("gibt_es_nicht.jpg");
        assert_eq!(
            reveal(&gone).unwrap(),
            Revealed::Parent(f.parent().unwrap().to_path_buf())
        );
    }

    #[test]
    fn missing_file() {
        // Weder Datei noch Ordner vorhanden → Fehler statt stillem Nichts
        let none = std::env::temp_dir()
            .join("phototool_gibt_es_nicht")
            .join("x.jpg");
        assert!(reveal(&none).is_err());
        assert!(open(&none).is_err());
    }
}
