<p align="center"><img src="assets/icon.png" width="128" alt="Phototool-Icon"></p>

# Phototool

Schnelles, in Rust geschriebenes Desktop-Tool zum **Kategorisieren sehr großer Fotoordner** – ausgelegt für Bestände von mehreren Terabyte und hunderttausenden bis Millionen Fotos.

* **Sofort startklar:** Die Oberfläche öffnet in Sekundenbruchteilen, auch bei riesigen Bibliotheken.
* **Inkrementeller Scan:** Nur neue oder geänderte Dateien werden gelesen. Ein erneuter Scan dauert dadurch nur so lange wie das Auflisten der Verzeichnisse.
* **Schnelle Thumbnails:** Eingebettete EXIF-Vorschauen, JPEG-DCT-Skalierung und ein persistenter Thumbnail-Cache.
* **Mit der Tastatur arbeiten:** Kategorien liegen auf den Tasten `1`–`9`; nach jeder Zuweisung springt die Auswahl zum nächsten Foto.
* **Tags:** Freie Schlagwörter wie „Natur“, „Oma“ oder „Sonnenuntergang“, beliebig viele pro Foto, mit Vorschlägen beim Tippen.
* **Leistungsfähige Suche:** nach Kameramodell, Objektiv, Kategorie, Tag, Dateiname, Pfad und Aufnahmedatum (`01.01.2026`, Monat, Jahr, Zeitraum), kombinierbar und mit Ausschluss (`kamera:sony #natur -tag:privat`).
* **Kalender:** Monatsansicht in der Seitenleiste, Tage mit Fotos sind gelb hinterlegt; ein Klick zeigt die Fotos dieses Tages.
* **Karte:** zeigt anhand der GPS-Daten, wo wie viele Fotos aufgenommen wurden; ein Klick auf einen Punkt zeigt genau diese Fotos.
* **Wie im Explorer:** Mehrfachauswahl mit Umschalt/Strg, Rechtsklick-Menü mit Bild-Infos und ein Eigenschaften-Fenster mit allen EXIF-Details.
* **Auswahl kopieren:** beliebig viele markierte Fotos in einem Rutsch in einen anderen Ordner kopieren oder verschieben.
* **Industrie-Design:** kantige Flächen in Papiergrau und Tintenschwarz, Mono-Beschriftungen, Eckmarkierungen; frei wählbare Akzentfarbe (Standard: Signalgelb, unter ⚙ zehn Vorgaben oder jede beliebige Farbe – die Schrift auf der Akzentfläche passt sich automatisch an); helles und dunkles Design, einklappbare Seitenleiste (☰), Info-Bereich mit Bild, EXIF-Daten, Kategorien und Tags, Filter als entfernbare Chips.
* **Ordnen statt nur markieren:** Kategorien und Tags lassen sich als Ordnerstruktur `Ziel/Name/Jahr/` exportieren, entweder als Kopie oder durch Verschieben.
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

1. **Ordner hinzufügen**: Im Startbildschirm auf „Fotoordner hinzufügen“ klicken (später: linke Leiste → Ordner → „➕ Hinzufügen“). Der Scan startet automatisch, und die Fotos erscheinen schon während des Scans.
2. **Kategorien anlegen**: Einen Namen eingeben und Enter drücken. Die Kategorie bekommt automatisch die nächste freie Taste `1`–`9`.
3. **Kategorisieren**: Fotos auswählen und die Zifferntaste drücken. Mit derselben Taste wird die Kategorie wieder entfernt.
4. **Taggen**: `T` drücken (oder ins Feld „Tag hinzufügen“ im Info-Bereich klicken), Namen eingeben, Enter. Bereits verwendete Tags werden vorgeschlagen; ein Klick auf einen Tag-Chip entfernt ihn wieder.
5. **Filtern**: Kategorie, Tag, Ordner oder Jahr in der linken Leiste anklicken. Aktive Filter erscheinen als Chips unter der Suchleiste und lassen sich einzeln entfernen.
6. **Exportieren**: Rechtsklick auf eine Kategorie oder einen Tag → „Exportieren (kopieren/verschieben)“.

Der **Info-Bereich** rechts (`I`) zeigt Vorschau, Datum, Kamera, Objektiv, Auflösung und Ordner des ausgewählten Fotos. Bei Mehrfachauswahl zeigt er, wie viele der Fotos eine Kategorie bzw. einen Tag schon haben (z. B. „Natur 3/5“). Unter ⚙ lassen sich Design (System/Dunkel/Hell), zugeschnittene Kacheln und „Nach Zuweisung weiter“ einstellen. Die linke Seitenleiste klappt über ☰ (oder `Strg + B`) auf einen schmalen Streifen zusammen.

### Mehrfachauswahl und Rechtsklick

Die Auswahl funktioniert wie im Windows-Explorer: **Klick** wählt ein Foto, **Strg + Klick** nimmt einzelne Fotos hinzu oder heraus, **Umschalt + Klick** wählt alles vom zuletzt angeklickten Foto bis zum angeklickten (z. B. 5. bis 10. Foto), **Strg + Umschalt + Klick** ergänzt einen weiteren Bereich, **Strg + A** wählt alles. Sobald mehrere Fotos ausgewählt sind, erscheint über dem Raster eine Leiste, mit der sich Kategorien und Tags für alle auf einmal setzen lassen. Tasten `1`–`9`, `0` und `T` wirken ebenfalls auf die gesamte Auswahl.

Ein **Rechtsklick** auf ein Foto zeigt Dateityp, Größe, Auflösung, Aufnahmedatum, Kamera, Objektiv, Standort und Ordner und bietet: Einzelansicht, mit Standard-App öffnen, im Explorer zeigen, Pfad kopieren, auf Karte zeigen, Kategorien und Tags (☑ alle, ◩ einige, ☐ keine) sowie **Eigenschaften** (`Alt + Enter`). Das Eigenschaften-Fenster hat wie unter Windows die Registerkarten „Allgemein“ (Ort, Größe in Bytes, Erstellt/Geändert/Letzter Zugriff) und „Details“ (Blende, Belichtungszeit, ISO, Brennweite, Blitz, Weißabgleich, GPS u. v. m.).

### Auswahl in einen Ordner kopieren

Markierte Fotos lassen sich gemeinsam in einen beliebigen Ordner kopieren: in der gelben Auswahlleiste auf **📤 Kopieren …**, per Rechtsklick → **In Ordner kopieren …** oder mit `Strg + Umschalt + C`. Nach der Ordnerwahl zeigt ein Dialog Ziel und Anzahl; optional entstehen Unterordner pro Jahr. Die Originale bleiben unverändert, gleichnamige Dateien im Ziel werden nie überschrieben (stattdessen `name_1.jpg`). **📦 Verschieben …** verschiebt die Dateien stattdessen und nimmt den Zielordner in die Bibliothek auf, damit Kategorien und Tags erhalten bleiben.

### Kalender

In der Seitenleiste zeigt der **Kalender** einen Monat. Tage, an denen Fotos aufgenommen wurden, sind gelb hinterlegt – je mehr Fotos, desto kräftiger; ein schmaler Balken am unteren Rand zeigt die Menge, der Tooltip die genaue Anzahl. Der heutige Tag ist umrahmt.

* **Klick** auf einen Tag zeigt die Fotos dieses Tages (erneuter Klick hebt den Filter auf).
* **Umschalt + Klick** auf einen zweiten Tag wählt den ganzen Zeitraum dazwischen.
* **Klick auf den Monatsnamen** zeigt den ganzen Monat.
* `‹` / `›` blättern monatsweise, `«` / `»` springen zum vorherigen bzw. nächsten Monat **mit** Fotos.
* Wird in der Suche ein Datum eingegeben, springt der Kalender automatisch zu diesem Monat. Der Datumsfilter erscheint wie jeder Suchbegriff als Chip (`DATUM: 01.01.2026 ✖`) und lässt sich mit Kategorien, Tags, Kamera usw. kombinieren.

Als Datum gilt das EXIF-Aufnahmedatum; fehlt es, das Änderungsdatum der Datei.

### Karte

Über **🌍 Karte** in der Werkzeugleiste (oder `M`) erscheint eine Weltkarte. Fotos mit GPS-Daten werden je Zoomstufe zu Punkten zusammengefasst; die Zahl zeigt, wie viele Fotos dort entstanden sind. Mausrad oder `+`/`−` zoomen, Ziehen verschiebt, ein Klick auf einen Punkt zeigt genau diese Fotos im Raster (Filter „📍 Kartenausschnitt“). Die Karte berücksichtigt alle übrigen Filter, z. B. nur `#natur` oder nur eine Kategorie.

* Kartenmaterial: © OpenStreetMap-Mitwirkende. Kacheln werden im Bibliotheksordner unter `tiles\` 30 Tage zwischengespeichert, sodass einmal angesehene Gebiete auch offline erscheinen. Ohne Internet bleiben die Foto-Punkte nutzbar.
* Mit der Umgebungsvariable `PHOTOTOOL_TILE_URL` (z. B. `https://example.org/{z}/{x}/{y}.png`) lässt sich ein anderer Kachelserver verwenden.
* GPS-Daten werden beim Scan gelesen. Bibliotheken aus einer früheren Version werden beim nächsten Scan automatisch ergänzt; die Statusleiste weist darauf hin.

### Suche

Die Suchleiste (`Strg + F` oder `/`) durchsucht ohne Präfix alles auf einmal. Links daneben lässt sich der Standardbereich festlegen (Alles, Name, Kamera, Objektiv, Kategorie, Tag, Pfad). Beim Tippen erscheinen Vorschläge aus vorhandenen Kameras, Objektiven, Kategorien und Tags (`↑`/`↓` und `Tab`/`Enter`).

| Eingabe | Findet |
|---|---|
| `kamera:sony` | Kameramodell enthält „sony“ |
| `objektiv:"24-70"` | Objektiv (Anführungszeichen bei Leerzeichen) |
| `kategorie:urlaub` | Fotos in passenden Kategorien |
| `tag:natur` oder `#natur` | Fotos mit passendem Tag |
| `name:IMG_12` | Dateiname |
| `pfad:2023` | Ordnerpfad |
| `01.01.2026` oder `2026-01-01` | Aufnahmen von genau diesem Tag |
| `03.2026` / `datum:2026` | ganzer Monat / ganzes Jahr |
| `01.06.2025..15.06.2025` | Zeitraum (beide Tage eingeschlossen) |
| `-tag:privat` | Ausschluss |

Mehrere Begriffe müssen alle zutreffen. Englische Präfixe (`camera:`, `lens:`, `category:`, `path:`) funktionieren ebenfalls. Groß- und Kleinschreibung spielt keine Rolle.

> Objektiv-Angaben werden beim Scan aus den EXIF-Daten gelesen. Bibliotheken aus der Vorversion werden beim nächsten Scan automatisch ergänzt; die Statusleiste weist darauf hin.

Tipp für große Bestände: Mit dem Filter **„Unkategorisiert“** und der Einzelansicht (`Enter`) lässt sich der Bestand Foto für Foto mit den Zifferntasten durcharbeiten.

### Tastenkürzel

| Taste | Aktion |
|---|---|
| `1`–`9` | Kategorie umschalten (Auswahl bzw. aktuelles Foto) |
| `0` | Alle Kategorien entfernen |
| `T` | Tag hinzufügen |
| `Strg + F` / `/` | Suchen |
| `I` | Info-Bereich ein/aus |
| Pfeiltasten, Bild ↑/↓, Pos1/Ende | Navigieren |
| Umschalt + Pfeile / Umschalt + Klick | Auswahl erweitern |
| Strg + Klick | Einzelnes Foto (ab)wählen |
| Strg + A | Alles auswählen |
| Enter / Leertaste | Einzelansicht öffnen/schließen |
| Esc | Zurück bzw. Auswahl aufheben |
| F5 | Ansicht aktualisieren |
| `M` | Zwischen Fotos und Karte wechseln |
| `Strg + B` | Seitenleiste ein-/ausklappen |
| `Alt + Enter` | Eigenschaften |
| `Strg + Umschalt + C` | Auswahl in Ordner kopieren |
| Rechtsklick | Infos und Aktionen zum Foto bzw. zur Auswahl |
| F1 | Tastenkürzel und Such-Syntax |

In der Einzelansicht blättern auch Klicks ins linke oder rechte Bilddrittel.

### Kommandozeile

Ohne Argumente startet die Oberfläche. Für Automatisierung, Server und das Vorbereiten über Nacht gibt es zusätzlich:

```powershell
phototool add D:\Fotos            # Ordner hinzufügen
phototool scan --threads 4        # alle Ordner inkrementell scannen
phototool thumbs                  # alle fehlenden Thumbnails vorab erzeugen
phototool stats                   # Statistik
phototool categories              # Kategorien auflisten
phototool categories --add Urlaub # Kategorie anlegen
phototool tags                    # Tags auflisten
phototool search "kamera:sony #natur"            # Fotos suchen
phototool tag Natur "pfad:Wanderungen"           # allen Treffern einen Tag geben
phototool tag Natur "pfad:Stadt" --remove        # Tag wieder entfernen
phototool export -c Urlaub -t E:\Sortiert          # Kategorie kopieren
phototool export -c Urlaub -t E:\Sortiert --move   # Kategorie verschieben
phototool export --tag Natur -t E:\Sortiert        # Tag exportieren
phototool copy "#natur kamera:sony" --to E:\Auswahl   # Suchtreffer kopieren (--move, --by-year)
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
# mit Kamera, Objektiv und GPS-Positionen (für Suche und Karte):
cargo run --release --example gen_testdata -- D:\Testfotos 2000 1600 --exif
```

## Architektur

```
src/
├── main.rs        CLI (clap) und Start der GUI
├── gui/
│   ├── mod.rs     Zustand und Logik der Oberfläche (Auswahl, Filter, Jobs, Tastatur)
│   ├── views.rs   Darstellung: Suchleiste, Seitenleiste, Raster, Info-Bereich, Einzelansicht
│   ├── menus.rs   Rechtsklick-Menü und Aktionsleiste für Mehrfachauswahl
│   ├── props.rs   Eigenschaften-Fenster (Allgemein / Details)
│   ├── map.rs     Weltkarte: OSM-Kacheln mit Disk-Cache, Foto-Cluster
│   ├── theme.rs   Dunkles/helles Design, Chips, Navigationszeilen, Toasts
│   └── loader.rs  Thread-Pool für Thumbnails/Vorschauen mit „nur Sichtbares“-Warteschlange
├── db.rs          SQLite-Index (WAL), Filterabfragen, Kategorien, Tags, Einstellungen
├── search.rs      Such-Syntax (kamera:, objektiv:, kategorie:, tag:, name:, pfad:, -Ausschluss)
├── scanner.rs     Paralleler, inkrementeller Scan (jwalk + rayon)
├── exifinfo.rs    EXIF: Datum, Kamera, Objektiv, GPS, Ausrichtung, Detail-Eigenschaften, Vorschauen
├── thumbs.rs      Thumbnail-Erzeugung und -Cache
├── export.rs      Kategorien und Tags als Ordnerstruktur exportieren
├── library.rs     Speicherorte
└── util.rs        Dateitypen, Datums- und Zahlenformatierung
assets/            App-Icon (ICO/PNG), erzeugt mit `cargo run --example make_icon`,
                   unter Windows per build.rs in die .exe eingebettet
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
