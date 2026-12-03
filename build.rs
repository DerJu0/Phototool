//! Bettet unter Windows das App-Icon und die Versionsinfos in die .exe ein.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "Phototool")
            .set("FileDescription", "Phototool – Fotos kategorisieren")
            .set("CompanyName", "Phototool")
            .set("LegalCopyright", "MIT-Lizenz");
        if let Err(e) = res.compile() {
            // Ohne Windows-SDK (rc.exe) trotzdem bauen – nur eben ohne Icon.
            println!("cargo:warning=Icon konnte nicht eingebettet werden: {e}");
        }
    }
}
