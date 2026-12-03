# 📷 Phototool

Schnelles, in Rust geschriebenes Desktop-Tool zum **Kategorisieren sehr großer Fotoordner** – ausgelegt für Bestände von mehreren Terabyte und hunderttausenden bis Millionen Fotos.

* **Sofort startklar:** Die Oberfläche öffnet in Sekundenbruchteilen, auch bei riesigen Bibliotheken.
* **Inkrementeller Scan:** Nur neue oder geänderte Dateien werden gelesen. Ein erneuter Scan dauert dadurch nur so lange wie das Auflisten der Verzeichnisse.
* **Schnelle Thumbnails:** Eingebettete EXIF-Vorschauen, JPEG-DCT-Skalierung und ein persistenter Thumbnail-Cache.
* **Mit der Tastatur arbeiten:** Kategorien liegen auf den Tasten `1`–`9`; nach jeder Zuweisung springt die Auswahl zum nächsten Foto.
* **Ordnen statt nur markieren:** Kategorien lassen sich als Ordnerstruktur `Ziel/Kategorie/Jahr/` exportieren, entweder als Kopie oder durch Verschieben.
* **Sicher:** Originaldateien werden nur beim ausdrücklichen „Verschieben“-Export angefasst. Abgesteckte Laufwerke bleiben samt Kategorien im Index.

## Installation

Voraussetzung ist eine aktuelle [Rust-Toolchain](https://rustup.rs) (≥ 1.82).

```powershell
git clone https://github.com/<user>/phototool.git
cd phototool
cargo build --release
.\target\release\phototool.exe
```

Unter Linux werden zusätzlich die GTK-Header für den Ordnerdialog benötigt:
`sudo apt install libgtk-3-dev libxkbcommon-dev`.

## Bedienung

1. **Ordner hinzufügen**: In der linken Leiste auf „➕ Ordner hinzufügen …“ klicken. Der Scan startet automatisch, und die Fotos erscheinen schon während des Scans.
2. **Kategorien anlegen**: Einen Namen eingeben und Enter drücken. Die Kategorie bekommt automatisch die nächste freie Taste `1`–`9`.
3. **Kategorisieren**: Fotos auswählen und die Zifferntaste drücken. Mit derselben Taste wird die Kategorie wieder entfernt.
4. **Filtern**: nach Kategorie, „Unkategorisiert“, Jahr, Ordner oder Pfad-Teilstring.
5. **Exportieren**: Rechtsklick auf eine Kategorie → „Exportieren (kopieren/verschieben)“.

Tipp für große Bestände: Mit dem Filter **„Unkategorisiert“** und der Einzelansicht (`Enter`) lässt sich der Bestand Foto für Foto mit den Zifferntasten durcharbeiten.

### Tastenkürzel

| Taste | Aktion |
|---|---|
| `1`–`9` | Kategorie umschalten (Auswahl bzw. aktuelles Foto) |
| `0` | Alle Kategorien entfernen |
| Pfeiltasten, Bild ↑/↓, Pos1/Ende | Navigieren |
| Umschalt + Pfeile / Umschalt + Klick | Auswahl erweitern |
| Strg + Klick | Einzelnes Foto (ab)wählen |
| Strg + A | Alles auswählen |
| Enter / Leertaste | Einzelansicht öffnen/schließen |
| Esc | Zurück bzw. Auswahl aufheben |
| F5 | Ansicht aktualisieren |

In der Einzelansicht blättern auch Klicks ins linke oder rechte Bilddrittel.

### Kommandozeile

Ohne Argumente startet die Oberfläche. Für Automatisierung, Server und das Vorbereiten über Nacht gibt es zusätzlich:

```powershell
phototool add D:\Fotos            # Ordner hinzufügen
phototool scan --threads 4        # alle Ordner inkrementell scannen
phototool thumbs                  # alle fehlenden Thumbnails vorab erzeugen
phototool stats                   # Statistik
phototool categories              # Kategorien auflisten
phototool export -c Urlaub -t E:\Sortiert          # kopieren
phototool export -c Urlaub -t E:\Sortiert --move   # verschieben
```

Mit `--library <ORDNER>` oder der Umgebungsvariable `PHOTOTOOL_LIBRARY` liegen Datenbank und Cache an einem anderen Ort.

## Hinweise für 3 TB+

| Thema | Empfehlung |
|---|---|
| **Speicherort der Bibliothek** | Datenbank und Thumbnail-Cache auf eine **SSD** legen (`--library`). Der Cache braucht etwa 10–20 kB pro Foto, bei 500.000 Fotos also rund 5–10 GB. |
| **Erster Scan** | Lässt sich jederzeit abbrechen und fortsetzen, weil der Fortschritt blockweise gespeichert wird. |
| **Thumbnails vorab** | `phototool thumbs` über Nacht laufen lassen. Danach ist das Scrollen auch bei langsamen NAS- oder USB-Laufwerken flüssig. |
| **HDD / NAS** | Bei einer einzelnen HDD bringen weniger Threads (`--threads 2–4`) oft mehr, weil sich die Lesezugriffe dann weniger gegenseitig behindern. |
| **Externe Laufwerke** | Ist ein Laufwerk nicht angeschlossen, wird der Ordner orange markiert und **nicht** aus dem Index gelöscht. |
| **NAS-Systemordner** | `@eaDir`, `#recycle`, `$RECYCLE.BIN`, `System Volume Information` und versteckte Ordner werden übersprungen. |

### Messwerte (Referenz)

Synthetischer Bestand aus 3.000 JPEGs (2400 × 1600 px, ohne EXIF, also der langsamste Fall), Release-Build, NVMe-SSD:

| Vorgang | Dauer |
|---|---|
| Erster Scan | 0,5 s |
| Erneuter Scan (unverändert) | 0,5 s |
| Alle Thumbnails erzeugen | 6,1 s (≈ 490 Fotos/s) |

Bei echten Kamerafotos mit EXIF-Vorschau ist die Thumbnail-Erzeugung noch einmal deutlich schneller, weil nur der Dateianfang gelesen wird. Eigene Messungen sind so möglich:

```powershell
cargo run --release --example gen_testdata -- D:\Testfotos 20000
```

## Architektur

```
src/
├── main.rs        CLI (clap) und Start der GUI
├── gui/
│   ├── mod.rs     egui-Oberfläche: virtualisiertes Raster, Filter, Einzelansicht
│   └── loader.rs  Thread-Pool für Thumbnails/Vorschauen mit „nur Sichtbares“-Warteschlange
├── db.rs          SQLite-Index (WAL), Filterabfragen, Kategorien
├── scanner.rs     Paralleler, inkrementeller Scan (jwalk + rayon)
├── exifinfo.rs    EXIF: Datum, Kamera, Ausrichtung, eingebettete JPEG-Vorschauen
├── thumbs.rs      Thumbnail-Erzeugung und -Cache
├── export.rs      Kategorien als Ordnerstruktur exportieren
├── library.rs     Speicherorte
└── util.rs        Dateitypen, Datums- und Zahlenformatierung
```

**Warum ist Phototool schnell?**

* **Index statt Dateisystem:** Alle Metadaten liegen in einer SQLite-Datenbank mit Indizes auf Datum, Ordner und Kategorie. Filtern bedeutet eine Datenbankabfrage, kein Durchsuchen der Platte.
* **Nur IDs im Speicher:** Die Ansicht hält pro Foto 8 Byte. Bei 1 Million Fotos sind das 8 MB. Details werden nur für die sichtbaren Kacheln geladen.
* **Virtualisiertes Raster:** Gezeichnet werden nur die sichtbaren Zeilen, egal wie viele Fotos gefiltert sind.
* **Prioritäts-Warteschlange:** Beim Scrollen wird die Lade-Warteschlange in jedem Frame durch die aktuell sichtbaren Fotos ersetzt. Überscrollte Fotos werden nie unnötig dekodiert.
* **Günstigster Dekodierweg:** Cache → eingebettete EXIF-Vorschau → JPEG mit 1/8-DCT-Skalierung → volle Dekodierung.
* **GPU-Speicher begrenzt:** Höchstens 2.000 Thumbnail-Texturen bleiben geladen (LRU).

### Unterstützte Formate

| Format | Vorschau |
|---|---|
| JPEG | ✅ schnell (EXIF-Vorschau / DCT-Skalierung) |
| PNG, WebP, TIFF, GIF, BMP | ✅ |
| RAW (CR2, NEF, ARW, DNG, ORF, …) | ✅ über die eingebettete JPEG-Vorschau, sofern lesbar |
| HEIC/HEIF, AVIF, CR3 | ⚠️ werden indiziert und kategorisiert, aber ohne Vorschaubild |

## Entwicklung

```powershell
cargo test                      # Tests
cargo clippy --all-targets      # Lints
cargo fmt                       # Formatierung
```

Release-Builds entstehen automatisch per GitHub Actions, wenn ein Tag `v*` gepusht wird.

## Lizenz

[MIT](LICENSE)
