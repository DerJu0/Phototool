# Phototool – Designbeschreibung

Diese Datei beschreibt das Erscheinungsbild von Phototool und das Programm-Icon so,
dass es sich in andere Programme übernehmen lässt – unabhängig von Rust/egui.
Alle Werte stammen direkt aus dem Code (`src/gui/theme.rs`) bzw. aus `assets/`.
Maße in Pixeln (logische Pixel bei 100 % Skalierung).

---

## 1. Leitidee

**Industrie-/Tech-Stil:** wie ein technisches Datenblatt oder ein Messgerät.

* **Drei Grundfarben:** Papiergrau, Tintenschwarz, Signalgelb. Weitere Farben nur als Signal (Kategorien, Fehler).
* **Kantig:** keine abgerundeten Ecken – nirgends (Ausnahme: das App-Icon).
* **Haarlinien** (1 px) statt Flächen zur Gliederung.
* **Harte Schatten:** versetzt, ohne Unschärfe – wie gedruckt.
* **Mono-Beschriftungen in GROSSBUCHSTABEN** für Abschnitte, Status und Kennungen, z. B. `// FOTO-ARCHIV`, `FILTER //`, `[ KEINE FOTOS GEFUNDEN ]`.
* **Gelb bedeutet „aktiv / ausgewählt / Hauptaktion“** – und sonst nichts.

---

## 2. Farben

### 2.1 Markenfarben

| Name | Hex | RGB | Verwendung |
|---|---|---|---|
| Signalgelb (Akzent) | `#FFE400` | 255, 228, 0 | Auswahl, aktive Elemente, Hauptknopf, Abschnittsbalken, Sterne |
| Tintenschwarz | `#141416` | 20, 20, 22 | Text auf Gelb, Statusleiste, Toasts, Kennfelder, Rahmen (hell) |
| Cyan (Signallinie) | `#00B0E6` | 0, 176, 230 | nur Zierlinie |
| Magenta (Signallinie) | `#E8007A` | 232, 0, 122 | nur Zierlinie |

**Text auf farbigen Flächen:** Helligkeit `L = 0,299·R + 0,587·G + 0,114·B` berechnen.
Bei `L > 150` Tintenschwarz `#141416`, sonst Weiß `#FFFFFF`.

Die Akzentfarbe ist in Phototool wählbar (Standard Signalgelb). Vorgaben:

| Name | Hex | | Name | Hex |
|---|---|---|---|---|
| Signalgelb | `#FFE400` | | Blau | `#1E78FF` |
| Orange | `#FF7A1A` | | Cyan | `#00BEE6` |
| Rot | `#EB3434` | | Grün | `#28C85A` |
| Magenta | `#E8007A` | | Lime | `#BEEB1E` |
| Violett | `#8260FF` | | Weiß | `#ECECE6` |

### 2.2 Helles Design

| Rolle | Hex |
|---|---|
| Fensterfläche / Panels | `#F4F4F1` |
| Dialoge, Eingabefelder | `#FFFFFF` |
| Leicht abgesetzte Fläche | `#ECECE8` |
| Code-/Kennfeld-Hintergrund | `#E6E6E2` |
| Foto-Fläche (Raster-Hintergrund) | `#E2E2DD` |
| Foto-Kachel (Platzhalter) | `#D6D6D0` |
| Haarlinie | `#D0D0CA` |
| Fensterrahmen (Dialoge) | `#141416` |
| Text normal | `#3C3C3A` |
| Text stark | `#141416` |
| Knopf: normal / Hover / gedrückt | `#EAEAE6` / `#DEDED9` / `#CDCDC7` |
| Knopf-Rahmen: normal / Hover | `#D0D0CA` / `#141416` |
| Ausgewählter Listeneintrag | Fläche `#141416`, Text `#FFFFFF`, Kante Akzent |
| Warnung | `#C46200` |
| Fehler | `#C81E1E` |
| Links | `#141416` |

### 2.3 Dunkles Design

| Rolle | Hex |
|---|---|
| Fensterfläche / Panels | `#141518` |
| Dialoge | `#1B1C20` |
| Eingabefelder (tiefste Ebene) | `#0D0E10` |
| Code-/Kennfeld-Hintergrund | `#222428` |
| Foto-Fläche | `#0A0B0C` |
| Foto-Kachel | `#1A1B1E` |
| Haarlinie | `#303238` |
| Fensterrahmen (Dialoge) | `#46484E` |
| Text normal | `#AAAAA4` |
| Text stark / Knopftext | `#D6D6D0` → Hover `#FAFAF6` |
| Knopf: normal / Hover / gedrückt | `#1E1F23` / `#282A2F` / `#34363C` |
| Knopf-Rahmen: normal / Hover | `#303238` / `#787872` |
| Ausgewählter Listeneintrag | Fläche `#26282D`, Text `#FFFFFF`, Kante Akzent |
| Warnung | `#FFAA28` |
| Fehler | `#FF5656` |
| Links | Akzentfarbe |

### 2.4 Kategorie-Farben

Zehn kräftige Signalfarben, reihum nach Kategorie-ID vergeben (`ID mod 10`).
Gelb fehlt absichtlich – es ist der Auswahl vorbehalten.

`#E8007A` · `#00A0E9` · `#2DB84D` · `#FF6A13` · `#7B5CFF` · `#E53935` · `#00897B` · `#8D6E63` · `#546E7A` · `#AABE1E`

Unterkategorien verwenden die Farbe ihrer Hauptkategorie mit 55 % Deckkraft.

### 2.5 Farbmarken (Fotos)

| Taste | Name | Hex |
|---|---|---|
| Alt+1 | Rot | `#E63232` |
| Alt+2 | Gelb | `#F5C800` |
| Alt+3 | Grün | `#28B450` |
| Alt+4 | Blau | `#1E78F0` |
| Alt+5 | Violett | `#9650E6` |

---

## 3. Schrift

| Stil | Schrift | Größe |
|---|---|---|
| Überschrift | Ubuntu Light | 19 px |
| Fließtext, Knöpfe, Listen | Ubuntu Light | 14 px |
| Chips | Ubuntu Light | 13 px |
| Klein | Ubuntu Light | 11,5 px |
| Mono (Werte, Pfade) | Hack | 12 px |
| Mono-Kennungen (Abschnitte, Zähler, Status) | Hack, GROSS | 10,5–11 px |
| Untertitel neben dem Logo | Hack, GROSS, blass | 9,5 px |
| Leerzustand („[ KEINE FOTOS GEFUNDEN ]“) | Ubuntu Light, GROSS | 22 px |

Beide Schriften sind die Standardschriften von egui und frei verfügbar
(Ubuntu Font Licence bzw. MIT/Bitstream Vera). Ersatz in anderen Umgebungen:
proportional → *Ubuntu*, *Inter* oder *Segoe UI*; mono → *Hack*, *JetBrains Mono* oder *Consolas*.

Zahlen mit Tausenderpunkt: `4.508`.

---

## 4. Abstände und Formen

| Element | Wert |
|---|---|
| Eckenradius | **0** überall |
| Abstand zwischen Elementen | 8 px waagerecht, 6 px senkrecht |
| Knopf-Innenabstand | 10 × 5 px |
| Mindesthöhe interaktiver Elemente | 26 px |
| Zeilenhöhe Seitenleiste | 28 px |
| Chip-Höhe | 24 px (Kennfeld-Chip 22 px) |
| Dialog-Innenrand | 14 px |
| Menü-Innenrand | 6 px |
| Linienstärke | 1 px (Haarlinie), 1,5 px Symbole, 2 px Auswahlrahmen, 3 px Signallinie |
| Schatten Dialoge | Versatz 6/6 px, Unschärfe 0, Schwarz 24 % (Alpha 60) |
| Schatten Menüs | Versatz 4/4 px, Unschärfe 0, Schwarz 20 % (Alpha 50) |
| Schieberegler-Griff | Rechteck, Seitenverhältnis 1 : 2, Spur links gefüllt |
| Bildlaufleisten | schwebend (erscheinen über dem Inhalt) |

---

## 5. Bausteine

**Abschnittsüberschrift** – 4 × 10 px Balken in Akzentfarbe, 10 px Abstand,
Titel Hack 11 px GROSS in starker Textfarbe, danach Haarlinie bis zum rechten Rand
mit einem 6 px hohen senkrechten Endstrich. 14 px Abstand darüber.

```
▌ KATEGORIEN ─────────────────────────────┤
```

**Zeile der Seitenleiste (28 px)**
* Normal: transparent. Hover: Knopf-Hover-Fläche + 2 px Kante links in starker Textfarbe.
* Ausgewählt: Fläche Tintenschwarz (dunkel: `#26282D`), weißer Text, **4 px Akzentkante links**, Zähler in Akzentfarbe.
* Ausgeschlossen: blasser Text, rote Durchstreichung (1,5 px, Fehlerfarbe), 4 px rote Kante links.
* Aufbau von links: 12 px Rand · 8 × 8 px Farbquadrat oder Symbol · Text 14 px · rechts Tastenkürzel (16 × 16 px Rahmen, Mono 10,5 px) · Zähler Mono 11 px blass.
* Unterkategorien eingerückt mit Baumlinien (`│`, `└`) in Haarlinienfarbe.

**Hauptknopf** – Fläche Akzent, Text in Kontrastfarbe (fett), 1 px Rahmen Tintenschwarz, eckig.

**Chip (aktiver Filter)** – eckig, 24 px hoch, Text 13 px, endet auf `  ✖`.
* Normal: Fläche der Eingabefelder, Rahmen und Text in starker Textfarbe.
* Kategorie: Fläche in Kategoriefarbe, Text in Kontrastfarbe.
* Ausschluss: Text und Rahmen in Fehlerfarbe, beginnt mit `OHNE …`.

**Kennfeld-Chip** (`[# | Natur 12]`) – links 18 px breites Kennfeld in Tintenschwarz
(dunkel `#080809`) mit `#` in Akzentfarbe, rechts Wertfeld in Knopffarbe; ausgewählt
wird das Wertfeld gelb.

**Toast (Meldung unten rechts)** – Fläche Tintenschwarz in beiden Designs, 4 px Kante links
(Akzent bzw. Rot `#FF4646`), Kennung `OK` / `FEHLER` in Hack 10,5 px in Kantenfarbe,
Text `#EBEBEB`. Innenabstand 16/14/9/9 px, harter Schatten 4/4 px. Max. 440 px breit,
18 px vom rechten, 46 px vom unteren Rand. 4 s sichtbar, 0,15 s ein-, 0,4 s ausblenden.

**Statusleiste** – Fläche Tintenschwarz (dunkles Design `#060607`), Innenabstand 14 × 5 px,
Text immer hell `#CDCDCD`, Mono 10,5 px; links `■ SYS` und `◉ LIVE` in Akzentfarbe,
rechts Kennzahlen (`4.094 / 4.508 FOTOS · 513,0 MB`).

**Kopfzeile** – Logo 30 × 30 px, daneben `PHOTOTOOL` und darunter `// FOTO-ARCHIV vX.Y.Z`
(Hack 9,5 px blass). Bereichsumschalter als schwarzes Kennfeld (`SUCHE`).

**Signallinie** – Haarlinie über die volle Breite, am rechten Ende drei 3 px dicke
Segmente von rechts nach links: Magenta 28 px · 4 px Lücke · Cyan 56 px · 4 px Lücke · Akzent 150 px.

```
──────────────────────────────── ━━━━━━━━━━━━  ━━━━━━  ━━━
                                 Akzent        Cyan    Magenta
```

**Eckmarkierungen** – L-förmige Winkel an allen vier Ecken (z. B. Vorschau, Leerzustand).
**Schraffur** – diagonale 1-px-Linien in festem Abstand für gesperrte/leere Flächen.

**Sterne** – fünfzackig, Innenradius 45 % des Außenradius; vergeben = Akzentfarbe,
offen = Haarlinienfarbe. Auf Kacheln auf dunklem Band unten rechts.

**Foto-Kachel** – Bild auf Kachelfarbe; oben ein Farbstreifen der Farbmarke;
unten links 10 × 10 px Quadrate in Kategoriefarbe (mit 1,5 px Tintenschwarz-Rand);
oben links Kennfeld `#` (Akzent) + Anzahl Unterkategorien (Weiß auf `#0C0C0E`, 82 % deckend);
unten rechts das Sterneband (offene Sterne `#505050`).
Nicht ausgewählt: Eckmarkierungen 14 px, 4 px eingerückt.
Ausgewählt: 4 px Rahmen in Akzentfarbe, innen 1 px Tintenschwarz, oben rechts 26 × 22 px Akzent-Abzeichen.

---

## 6. Programm-Icon

![Phototool-Icon](assets/icon.png)

### 6.1 Dateien

| Datei | Inhalt | Verwendung |
|---|---|---|
| `assets/icon-1024.png` | 1024 × 1024 px, RGBA, transparenter Rand | Vorlage / Store / Web |
| `assets/icon.png` | 256 × 256 px, RGBA | Fenster-Icon und Logo zur Laufzeit |
| `assets/icon.ico` | 256, 128, 64, 48, 32, 24, 16 px, je 32 Bit | in die `.exe` eingebettet |

**In ein anderes Programm übernehmen:**

* **Rust (Windows):** `build.rs` mit `winresource`:
  ```rust
  let mut res = winresource::WindowsResource::new();
  res.set_icon("assets/icon.ico")
      .set("ProductName", "Meinprogramm")
      .set("FileDescription", "…");
  res.compile().ok(); // ohne Windows-SDK trotzdem bauen
  ```
  In `Cargo.toml`: `[target.'cfg(windows)'.build-dependencies] winresource = "0.1"`.
* **Fenster-Icon (eframe):** `ViewportBuilder::default().with_icon(icon_data())` – siehe `icon_data()` in `src/gui/theme.rs`.
* **C#/.NET:** `<ApplicationIcon>icon.ico</ApplicationIcon>` in der `.csproj`.
* **Electron / Tauri:** `icon.ico` bzw. `icon-1024.png` als Quelle angeben.
* **Neue .ico aus der 1024er-Vorlage** (z. B. mit ImageMagick):
  ```powershell
  magick assets\icon-1024.png -define icon:auto-resize=256,128,64,48,32,24,16 icon.ico
  ```

### 6.2 Aufbau (1024er-Raster)

Von hinten nach vorne:

1. **Grundfläche** – abgerundetes Quadrat von (41, 41) bis (983, 983), also 942 px
   (≈ 92 % der Fläche), Eckenradius ≈ 92 px. Senkrechter Verlauf
   `#313135` (oben) → `#212225` (Mitte) → `#161619` (unten). Rand transparent.
2. **Hinteres Foto** – graue Karte `#7E7E80` → `#777779`, ca. 11° im Uhrzeigersinn
   gedreht, ragt oben und rechts hinter dem vorderen Foto hervor. Kleine Rundung.
3. **Vorderes Foto** – weißer Rahmen `#FFFFFF` (≈ 45 px breit), ca. 7° gegen den
   Uhrzeigersinn gedreht, Ecken etwa bei (157, 297), (708, 231), (757, 668), (208, 730).
   Bildfläche hellgrau mit leichtem Verlauf `#E9E9E4` (oben) → `#F2F2EE` (unten).
   Leichter dunkler Schatten unter dem Rahmen.
4. **Motiv** im Foto
   * **Sonne:** Kreis `#FFE400`, Mittelpunkt ≈ (562, 380), Radius ≈ 46 px.
   * **Großer Berg:** Dreieck in Tintenschwarz `#1B1C1F`, Spitze ≈ (382, 430).
   * **Kleiner Berg:** Dreieck grau `#68696E`, Spitze ≈ (582, 467), liegt rechts hinter dem großen.
5. **Etikett** (Anhänger, „Kategorie“) – unten rechts über dem Fotorand, ca. 37° gedreht,
   Spitze nach links unten. Weißer Rand ≈ 22 px. Füllung Verlauf `#FFD500` (oben rechts)
   → `#FFEA00` (unten links). Weißes Loch ≈ (772, 675), Radius ≈ 22 px. Glanzstreifen als
   abgerundete Linie `#FFEC59` von ≈ (612, 752) nach (718, 672).

**Aussage:** Fotostapel + Etikett = Fotos sortieren und kategorisieren.
**Farben** sind dieselben wie in der Oberfläche: Tintenschwarz-Grund, Papiergrau,
Signalgelb als einziger Farbakzent.

### 6.3 Regeln für abgeleitete Icons

* Grundfläche immer dunkel (Tintenschwarz-Verlauf), Gelb nur für **ein** Element (hier Sonne + Etikett).
* Motiv bleibt bei 16 px erkennbar: wenige große Formen, kräftiger weißer Rand.
* Ein abgeleitetes Programm tauscht das Motiv aus (z. B. Dokument statt Foto), behält
  Grundfläche, Rahmen, Drehung und das gelbe Etikett als Familienmerkmal.

---

## 7. Für andere Umgebungen

### CSS-Variablen

```css
:root {
  --accent: #FFE400;  --ink: #141416;  --cyan: #00B0E6;  --magenta: #E8007A;
  --panel: #F4F4F1;   --window: #FFFFFF; --faint: #ECECE8; --code: #E6E6E2;
  --canvas: #E2E2DD;  --tile: #D6D6D0;   --line: #D0D0CA;
  --text: #3C3C3A;    --text-strong: #141416;
  --btn: #EAEAE6;     --btn-hover: #DEDED9; --btn-active: #CDCDC7;
  --sel-bg: #141416;  --sel-fg: #FFFFFF;
  --warn: #C46200;    --error: #C81E1E;
  --radius: 0;
  --shadow: 6px 6px 0 rgba(0,0,0,.24);
  --font: "Ubuntu", "Inter", "Segoe UI", sans-serif;
  --mono: "Hack", "JetBrains Mono", Consolas, monospace;
}
@media (prefers-color-scheme: dark) {
  :root {
    --panel: #141518;   --window: #1B1C20; --faint: #1B1C20; --code: #222428;
    --canvas: #0A0B0C;  --tile: #1A1B1E;   --line: #303238;
    --text: #AAAAA4;    --text-strong: #D6D6D0;
    --btn: #1E1F23;     --btn-hover: #282A2F; --btn-active: #34363C;
    --sel-bg: #26282D;  --sel-fg: #FFFFFF;
    --warn: #FFAA28;    --error: #FF5656;
  }
}
```

### egui (Rust)

`src/gui/theme.rs` lässt sich fast unverändert kopieren: `install(ctx)` setzt beide
Designs, dazu die Bausteine `section`, `nav_item`, `chip`, `tag_chip`,
`primary_button`, `show_toasts`, `signal_line`, `corner_brackets`, `hatch`, `star`.
Abhängig ist es nur von `phototool::util::fmt_count` (Zahl mit Tausenderpunkt)
und `phototool::db::LABELS` (Farbmarken) – beide sind kurz und können mitkopiert werden.
