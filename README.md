<p align="center"><img src="assets/icon.png" width="128" alt="Phototool-Icon"></p>

# Phototool

Schnelles, in Rust geschriebenes Desktop-Tool zum **Kategorisieren sehr großer Fotoordner** – ausgelegt für Bestände von mehreren Terabyte und hunderttausenden bis Millionen Fotos.

* **Sofort startklar:** Die Oberfläche öffnet in Sekundenbruchteilen, auch bei riesigen Bibliotheken.
* **Inkrementeller Scan:** Nur neue oder geänderte Dateien werden gelesen. Ein erneuter Scan dauert dadurch nur so lange wie das Auflisten der Verzeichnisse.
* **Schnelle Thumbnails:** Eingebettete EXIF-Vorschauen, JPEG-DCT-Skalierung und ein persistenter Thumbnail-Cache. Bei großen Kacheln (Schieberegler oben rechts) wird automatisch eine schärfere 768-px-Stufe nachgeladen.
* **Mit der Tastatur arbeiten:** Kategorien liegen auf den Tasten `1`–`9`; nach dem Zuordnen bleibt das Foto ausgewählt. Wer schnell durchsortieren möchte, schaltet unter ⚙ → „Automatisch zum nächsten Foto springen“ ein: Dann wählt jede Zuordnung an einem einzelnen Foto (Kategorie oder Unterkategorie hinzufügen/entfernen, Sterne, Farbe – per Klick oder Taste) automatisch das nächste Foto aus.
* **Kategorien mit Unterkategorien:** z. B. **Tiere** › Katze, Hund. Wer einem Foto eine Unterkategorie gibt, bekommt die Hauptkategorie automatisch dazu.
* **Leistungsfähige Suche:** nach Kameramodell, Objektiv, Kategorie und Unterkategorie, Dateiname, Pfad und Aufnahmedatum (`01.01.2026`, Monat, Jahr, Zeitraum), kombinierbar und mit Ausschluss (`kamera:sony kategorie:tiere -sub:hund`). Kategorien lassen sich auch per `Alt`+Klick in der Seitenleiste aus den Ergebnissen ausschließen.
* **Duplikate finden:** bit-identische Dateien und ähnliche Bilder (verkleinert, neu gespeichert, leicht bearbeitet); pro Gruppe das beste behalten, den Rest in den Papierkorb, verschieben oder als „Duplikat“ markieren.
* **Sterne, Farbmarken, Vergleich:** 0–5 Sterne (`Strg+Zahl`), fünf Farbmarken (`Alt+Zahl`), 2–4 Fotos nebeneinander vergleichen (`C`).
* **Automatische Beobachtung:** neue, geänderte und gelöschte Fotos werden sofort übernommen – ohne Neuscan.
* **Statistiken:** Kennzahlen und Diagramme zur Bibliothek (⚙ → Statistiken).
* **Kalender:** Monatsansicht in der Seitenleiste, Tage mit Fotos sind gelb hinterlegt; ein Klick zeigt die Fotos dieses Tages.
* **RAW bearbeiten:** RAW-Ordner verknüpfen und über das JPG/PNG mit `E` die zugehörige RAW-Datei im Bearbeitungsprogramm öffnen.
* **Karte:** zeigt anhand der GPS-Daten, wo wie viele Fotos aufgenommen wurden; ein Klick auf einen Punkt zeigt genau diese Fotos.
* **Orte von Hand:** Fotos ohne GPS-Daten per Rechtsklick auf die Karte verorten, Koordinaten eingeben oder gespeicherte Orte wie „Nürburgring“ anlegen und zuweisen.
* **Quer- und Hochformat:** wird automatisch erkannt (inkl. EXIF-Drehung); Filter in der Seitenleiste und Suche `format:hoch`.
* **Wie im Explorer:** Mehrfachauswahl mit Umschalt/Strg, Rechtsklick-Menü mit Bild-Infos und ein Eigenschaften-Fenster mit allen EXIF-Details.
* **Auswahl kopieren:** beliebig viele markierte Fotos in einem Rutsch in einen anderen Ordner kopieren oder verschieben.
* **Industrie-Design:** kantige Flächen in Papiergrau und Tintenschwarz, Mono-Beschriftungen, Eckmarkierungen; frei wählbare Akzentfarbe (Standard: Signalgelb, unter ⚙ zehn Vorgaben oder jede beliebige Farbe – die Schrift auf der Akzentfläche passt sich automatisch an); helles und dunkles Design, einklappbare Seitenleiste (☰), Info-Bereich mit Bild, EXIF-Daten und Kategorien, Filter als entfernbare Chips.
* **Ordnen statt nur markieren:** Kategorien und Unterkategorien lassen sich als Ordnerstruktur `Ziel/Tiere/Katze/Jahr/` exportieren, entweder als Kopie oder durch Verschieben.
* **Sicher:** Originaldateien werden nur beim ausdrücklichen „Verschieben“-Export angefasst. Abgesteckte Laufwerke bleiben samt Kategorien im Index.

## Installation

Voraussetzung ist eine aktuelle [Rust-Toolchain](https://rustup.rs) (≥ 1.82).

```powershell
git clone https://github.com/DerJu0/phototool.git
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
4. **Unterkategorien**: Rechtsklick auf eine Kategorie → „Unterkategorie anlegen“ (oder „+ Unterkategorie“ unter der gewählten Kategorie bzw. `Tiere/Katze` ins Feld „Neue Kategorie“ tippen). Zuordnen per Klick auf den Chip im Info-Bereich, per Rechtsklick auf ein Foto oder mit `T` und Eingabe von `Katze` bzw. `Tiere/Katze`.
5. **Filtern**: Kategorie, Unterkategorie, Ordner oder Jahr in der linken Leiste anklicken. Aktive Filter erscheinen als Chips unter der Suchleiste und lassen sich einzeln entfernen.
6. **Exportieren**: Rechtsklick auf eine Kategorie oder Unterkategorie → „Exportieren (kopieren/verschieben)“.

### Kategorien und Unterkategorien

Kategorien bilden in der Seitenleiste einen Baum, z. B. **TIERE** › Katze, Hund. Das Dreieck klappt eine Kategorie auf oder zu.

* **Anlegen:** Rechtsklick auf die Kategorie → „➕ Unterkategorie anlegen“. Alternativ `Tiere/Katze` ins Feld „Neue Kategorie“ tippen; fehlt die Hauptkategorie, wird sie mit angelegt.
* **Zuordnen:** Wer einem Foto „Katze“ gibt, bekommt „Tiere“ automatisch dazu. Wird „Tiere“ entfernt, verschwinden auch die Unterkategorien vom Foto. Wird die Hauptkategorie gelöscht, werden ihre Unterkategorien mit gelöscht.
* **Ältere Tags** aus früheren Versionen stehen unter „OHNE HAUPTKATEGORIE“. Per Rechtsklick → „↪ Hauptkategorie“ lassen sie sich einsortieren; die betroffenen Fotos erhalten die Hauptkategorie dann nachträglich.
* **Suche:** `kategorie:tiere` findet Haupt- und Unterkategorien (also auch alle Katzen), `sub:katze` bzw. `#katze` nur die Unterkategorie.
* **Export:** Eine Unterkategorie wird nach `Ziel/Tiere/Katze/…` exportiert.
* Namen von Unterkategorien sind in der ganzen Bibliothek eindeutig. Es kann also nur eine „Katze“ geben, nicht zusätzlich eine unter „Zeichnungen“.

Der **Info-Bereich** rechts (`I`) zeigt Vorschau, Datum, Kamera, Objektiv, Auflösung und Ordner des ausgewählten Fotos. Bei Mehrfachauswahl zeigt er, wie viele der Fotos eine Kategorie bzw. Unterkategorie schon haben (z. B. „Katze 3/5“). Unter ⚙ lassen sich Design (System/Dunkel/Hell), zugeschnittene Kacheln, Hinweis-Einblendungen (Alle / Nur Fehler / Aus – Meldungen stehen immer auch in der Statusleiste) und „Automatisch zum nächsten Foto springen“ (an/aus) einstellen. Die linke Seitenleiste klappt über ☰ (oder `Strg + B`) auf einen schmalen Streifen zusammen. Über das ⚙ oben in der Seitenleiste (oder ⚙ → „Seitenleiste anpassen …“) lassen sich die Bereiche – Bibliothek, Kategorien, Bewertung, Format, Orte, Kalender, Ordner, Jahre – mit ▲/▼ **anordnen** und ein- und ausblenden (Bibliothek bleibt immer sichtbar); „Standard-Reihenfolge“ stellt den Ausgangszustand wieder her. Schneller geht es direkt in der Seitenleiste: eine **Überschrift ziehen** und an der gelben Linie loslassen, oder **Rechtsklick** auf die Überschrift → Nach oben / Nach unten / Ausblenden. Ein **Klick auf die Überschrift klappt den Bereich ein** (Pfeil ▸) bzw. wieder aus (▾); per Rechtsklick gibt es außerdem „Alle einklappen“ / „Alle ausklappen“. Reihenfolge, Auswahl und eingeklappte Bereiche bleiben gespeichert.

### Mehrfachauswahl und Rechtsklick

Die Auswahl funktioniert wie im Windows-Explorer: **Klick** wählt ein Foto, **Strg + Klick** nimmt einzelne Fotos hinzu oder heraus, **Umschalt + Klick** wählt alles vom zuletzt angeklickten Foto bis zum angeklickten (z. B. 5. bis 10. Foto), **Strg + Umschalt + Klick** ergänzt einen weiteren Bereich, **Strg + A** wählt alles. Sobald mehrere Fotos ausgewählt sind, erscheint über dem Raster eine Leiste, mit der sich Kategorien und Unterkategorien für alle auf einmal setzen lassen. Tasten `1`–`9`, `0` und `T` wirken ebenfalls auf die gesamte Auswahl.

Ein **Rechtsklick** auf ein Foto zeigt Dateityp, Größe, Auflösung, Aufnahmedatum, Kamera, Objektiv, Standort und Ordner und bietet: Einzelansicht, mit Standard-App öffnen, im Explorer zeigen, Pfad kopieren, auf Karte zeigen, Kategorien samt Unterkategorien (☑ alle, ◩ einige, ☐ keine) sowie **Eigenschaften** (`Alt + Enter`). Das Eigenschaften-Fenster hat wie unter Windows die Registerkarten „Allgemein“ (Ort, Größe in Bytes, Erstellt/Geändert/Letzter Zugriff) und „Details“ (Blende, Belichtungszeit, ISO, Brennweite, Blitz, Weißabgleich, GPS u. v. m.).

### Auswahl in einen Ordner kopieren

Markierte Fotos lassen sich gemeinsam in einen beliebigen Ordner kopieren: in der gelben Auswahlleiste auf **📤 Kopieren …**, per Rechtsklick → **In Ordner kopieren …** oder mit `Strg + Umschalt + C`. Nach der Ordnerwahl zeigt ein Dialog Ziel und Anzahl; optional entstehen Unterordner pro Jahr. Die Originale bleiben unverändert, gleichnamige Dateien im Ziel werden nie überschrieben (stattdessen `name_1.jpg`). **📦 Verschieben …** verschiebt die Dateien stattdessen und nimmt den Zielordner in die Bibliothek auf, damit die Kategorien erhalten bleiben.

### Sterne, Farbmarken und Vergleich

* **Sterne:** `Strg + 1` … `Strg + 5` vergeben 1–5 Sterne, `Strg + 0` entfernt sie – für die Auswahl bzw. das aktuelle Foto. Alternativ im Info-Bereich auf die Sterne klicken oder per Rechtsklick → Bewertung. Auf den Kacheln erscheinen die Sterne unten rechts.
* **Farbmarken:** `Alt + 1` … `Alt + 5` = Rot, Gelb, Grün, Blau, Violett, `Alt + 0` entfernt die Marke. Auf den Kacheln als farbiger Streifen am oberen Rand.
* **Filtern:** In der Seitenleiste unter BEWERTUNG „≥ 3★“ usw. bzw. eine Farbe anklicken – oder suchen: `sterne:4` (mindestens 4), `sterne:=5` (genau 5), `sterne:0` (unbewertet), `farbe:rot`.
* **Vergleichen:** 2–4 Fotos auswählen und `C` drücken (oder „⇆ Vergleichen“ in der Auswahlleiste). Die Fotos erscheinen nebeneinander in großer Vorschau mit Auflösung, Größe, Datum, Sternen und Farbe. `←`/`→` oder Klick wählt das Fokusfoto; Sterne, Farben und Kategorien wirken auf dieses. `✖` nimmt ein Foto aus dem Vergleich, `Esc` beendet ihn.

### Duplikate

Über **⧉ Duplikate** in der Werkzeugleiste:

* **Identisch:** Nur Dateien, deren Größe mehrfach vorkommt, werden gelesen und gehasht (xxh3) – bei mehreren TB ein Bruchteil des Bestands. Hashes werden gespeichert; ein zweiter Lauf ist fast sofort fertig.
* **Ähnlich:** Ein 64-Bit-Bild-Fingerabdruck (dHash) aus dem Thumbnail findet verkleinerte, neu komprimierte oder leicht bearbeitete Kopien. Die Toleranz (0–8) bestimmt, wie stark sich Bilder unterscheiden dürfen. Verglichen wird über einen Mehrfach-Index, nicht „jedes mit jedem“ – auch Millionen Fotos sind in Sekunden durch. Bilder mit sehr feinen, regelmäßigen Mustern (z. B. Gitter, Stoffe) werden nach starkem Verkleinern nicht immer erkannt.
* **Ergebnis:** Pro Gruppe ist das beste Foto (höchste Auflösung, dann größte Datei, dann ältestes Datum) als **BEHALTEN** markiert, die übrigen als **ENTFERNEN**. Ein Klick auf ein anderes Foto ändert die Wahl. Danach: **In Papierkorb** (nur lokale Festplatten; Netz- und Wechsellaufwerke werden übersprungen, damit nichts endgültig gelöscht wird), **verschieben**, als **#Duplikat taggen** oder **im Raster auswählen**.
* Kommandozeile: `phototool duplicates` (`--exact-only`, `--distance 0–8`).

### Automatische Beobachtung

Phototool beobachtet die Fotoordner im Hintergrund (Standard: an, abschaltbar unter ⚙). Neue, geänderte, gelöschte und verschobene Fotos werden nach einer kurzen Ruhepause von 2 Sekunden übernommen – ohne kompletten Neuscan. In der Statusleiste zeigt `◉ LIVE`, dass die Beobachtung aktiv ist. Getrennte Laufwerke werden übersprungen; bei manchen Netzlaufwerken liefert Windows keine Änderungsmeldungen – dort hilft weiterhin „Alle scannen“.

### Statistiken

⚙ → **📊 Statistiken …** zeigt Kennzahlen (Anzahl, Speicher, Zeitraum, Anteil mit EXIF-Datum, Standort, Kamera, Kategorie, Unterkategorie, Bewertung) und Diagramme: Fotos pro Jahr, Monat, Wochentag und Tageszeit, Kameras, Objektive, Dateitypen, Sterne, Farbmarken und die größten Ordner.

### Kalender

In der Seitenleiste zeigt der **Kalender** einen Monat. Tage, an denen Fotos aufgenommen wurden, sind gelb hinterlegt – je mehr Fotos, desto kräftiger; ein schmaler Balken am unteren Rand zeigt die Menge, der Tooltip die genaue Anzahl. Der heutige Tag ist umrahmt.

* **Klick** auf einen Tag zeigt die Fotos dieses Tages (erneuter Klick hebt den Filter auf).
* **Umschalt + Klick** auf einen zweiten Tag wählt den ganzen Zeitraum dazwischen.
* **Klick auf den Monatsnamen** zeigt den ganzen Monat.
* `‹` / `›` blättern monatsweise, `«` / `»` springen zum vorherigen bzw. nächsten Monat **mit** Fotos.
* Wird in der Suche ein Datum eingegeben, springt der Kalender automatisch zu diesem Monat. Der Datumsfilter erscheint wie jeder Suchbegriff als Chip (`DATUM: 01.01.2026 ✖`) und lässt sich mit Kategorien, Kamera usw. kombinieren.

Als Datum gilt das EXIF-Aufnahmedatum; fehlt es, das Änderungsdatum der Datei.

### Karte

Über **🌍 Karte** in der Werkzeugleiste (oder `M`) erscheint eine Weltkarte. Fotos mit GPS-Daten werden je Zoomstufe zu Punkten zusammengefasst; die Zahl zeigt, wie viele Fotos dort entstanden sind. Mausrad oder `+`/`−` zoomen, Ziehen verschiebt, ein Klick auf einen Punkt zeigt genau diese Fotos im Raster (Filter „📍 Kartenausschnitt“). Die Karte berücksichtigt alle übrigen Filter, z. B. nur `#natur` oder nur eine Kategorie.

* Kartenmaterial: © OpenStreetMap-Mitwirkende. Kacheln werden im Bibliotheksordner unter `tiles\` 30 Tage zwischengespeichert, sodass einmal angesehene Gebiete auch offline erscheinen. Ohne Internet bleiben die Foto-Punkte nutzbar.
* Mit der Umgebungsvariable `PHOTOTOOL_TILE_URL` (z. B. `https://example.org/{z}/{x}/{y}.png`) lässt sich ein anderer Kachelserver verwenden.
* GPS-Daten werden beim Scan gelesen. Bibliotheken aus einer früheren Version werden beim nächsten Scan automatisch ergänzt; die Statusleiste weist darauf hin.

### Orte von Hand festlegen

Fotos ohne GPS-Daten (oder mit falschen) lassen sich selbst verorten:

* **Auf der Karte:** Fotos auswählen, Karte öffnen, **Rechtsklick** auf die Stelle → „Ausgewählte Fotos hierher“. Dort lässt sich auch „Neuen Ort hier anlegen …“ wählen.
* **Gespeicherte Orte:** In der Seitenleiste unter **ORTE** → „➕ Neuer Ort …“ mit Namen und Koordinaten anlegen (z. B. `50.3356, 6.9475` – in Google Maps per Rechtsklick kopierbar). Ein Klick auf einen Ort filtert seine Fotos, ein Rechtsklick weist ihm die Auswahl zu, zeigt ihn auf der Karte oder bearbeitet ihn. Wird ein Ort verschoben, wandern seine Fotos mit.
* **Rechtsklick auf Fotos** (oder Auswahlleiste / Info-Bereich) → **📍 Ort**: gespeicherten Ort zuweisen, Koordinaten eingeben oder „Manuellen Ort entfernen“ (dann gilt wieder die Position aus den EXIF-Daten).
* Manuell gesetzte Positionen werden von einem erneuten Scan **nicht** überschrieben. Auf der Karte erscheinen gespeicherte Orte als Stecknadeln mit Namen.
* Suche: `ort:nürburgring`; Orte werden auch bei der Suche ohne Präfix gefunden.
* **Fotos ohne Ort finden:** In der Seitenleiste unter BIBLIOTHEK → **📍 Ohne Ort** (mit Anzahl) zeigt alle Fotos ohne Standort – weder GPS-Daten noch zugewiesener Ort. Der Filter lässt sich mit „Unkategorisiert“, Kategorien, Ordnern und der Suche kombinieren. In der Suche: `ort:keiner` (ohne) bzw. `-ort:keiner` (mit Standort).

### RAW-Dateien bearbeiten

Wer RAW + JPG fotografiert oder die RAWs getrennt aufbewahrt, kann über das JPG/PNG direkt die zugehörige RAW-Datei zum Bearbeiten öffnen.

* **RAW-Ordner verknüpfen:** In der Seitenleiste unter **ORDNER** Rechtsklick auf den Bibliotheksordner → **„📷 RAW-Ordner verknüpfen …“** (mehrere möglich, Unterordner werden mit durchsucht). Verknüpfte RAW-Ordner erscheinen im selben Menü als „📷 RAW: Name“ (Im Explorer öffnen, Verknüpfung lösen) und im Tooltip des Ordners. RAW-Dateien aus dem zugeordneten Ordner haben für dessen Fotos Vorrang. Einen RAW-Ordner für **alle** Bibliotheksordner gibt es unter ⚙ → **„📷 RAW-Dateien …“**; dort stehen auch alle Verknüpfungen auf einen Blick. RAW-Dateien **direkt neben dem Foto** werden auch ohne Verknüpfung gefunden.
* **Zuordnung:** gleicher Dateiname, beliebige RAW-Endung (CR2, CR3, NEF, ARW, RAF, ORF, RW2, DNG …), Groß-/Kleinschreibung egal. Exportnamen wie `IMG_1234-bearbeitet.jpg`, `IMG_1234-Edit.jpg`, `IMG_1234 (2).jpg` oder `IMG_1234-2.jpg` werden dem Original `IMG_1234` zugeordnet. Gibt es den Namen mehrfach, gewinnt die RAW-Datei, deren Ordnerstruktur am besten passt (`Fotos\2025\Urlaub\IMG_1.jpg` ↔ `RAW\2025\Urlaub\IMG_1.CR3`).
* **Öffnen:** Taste **`E`**, Rechtsklick → „📷 RAW bearbeiten“ oder der gelbe Knopf **RAW BEARBEITEN** im Info-Bereich (dort stehen auch Dateiname und ein Knopf „Im Explorer zeigen“). Mit Mehrfachauswahl öffnet `E` bis zu 20 RAWs auf einmal.
* **Bearbeitungsprogramm:** Standard ist das in Windows für die RAW-Endung eingestellte Programm. Im selben Fenster lässt sich gezielt ein Programm wählen (z. B. Lightroom Classic, Darktable, RawTherapee, Capture One, Affinity Photo).
* Neue RAW-Dateien in den verknüpften Ordnern: im Fenster „⟳ Neu einlesen“ (wird außerdem bei jedem Start erledigt); neue RAWs direkt neben den Fotos findet `F5`.

### Synchronisierung mit anderen PCs (optional)

Mehrere PCs können ihre Zuordnungen über einen **MariaDB- oder MySQL-Server** abgleichen (z. B. das MariaDB-Paket auf einem Synology-/QNAP-NAS). Übertragen werden nur **Kategorien, Unterkategorien (mit Taste und Hauptkategorie), Sterne, Farbmarken, gespeicherte Orte und von Hand gesetzte Standorte** – keine Fotos, keine Vorschaubilder.

* **Einrichten:** ⚙ → **„🔄 Synchronisierung …“** → Server, Port (Standard 3306), Datenbank, Benutzer, Passwort → „Verbindung testen“ → **„Einschalten & synchronisieren“**. Die Tabellen (`pt_items`, `pt_counter`) legt Phototool selbst an; auf dem Server genügt einmalig:
  ```sql
  CREATE DATABASE phototool CHARACTER SET utf8mb4;
  CREATE USER 'foto'@'%' IDENTIFIED BY 'PASSWORT';
  GRANT SELECT, INSERT, UPDATE, CREATE ON phototool.* TO 'foto'@'%';
  ```
  **Rechte:** `SELECT`, `INSERT`, `UPDATE` und `CREATE` auf die Datenbank genügen (kein `DELETE`/`DROP` – Phototool löscht auf dem Server nichts). Bei **cPanel**-Hostern: Datenbank- und Benutzername tragen das Kontopräfix (`konto_phototool`), und unter „Remote MySQL“ muss die eigene öffentliche IP freigegeben sein.
* **Verschlüsselung (TLS):** Standard ist „Verschlüsselt (Zertifikat prüfen)“ – ohne verschlüsselte Verbindung wird gar nicht erst verbunden. Für einen eigenen Server mit selbst signiertem Zertifikat lässt sich die Zertifikatsdatei der eigenen Zertifizierungsstelle (.pem/.crt) angeben. Notlösungen: „Verschlüsselt, Zertifikat nicht prüfen“ (schützt vor Mitlesen, nicht vor einem vorgetäuschten Server) und „Unverschlüsselt“ (nur im eigenen Heimnetz).
* Das **Passwort** liegt in der Windows-Anmeldeinformationsverwaltung, nicht in der Bibliothek.
* **Wann:** beim Start, alle *n* Minuten (einstellbar, 0 = nur beim Start) und per „🔄 Jetzt synchronisieren“. Der Abgleich läuft im Hintergrund; die Statusleiste zeigt **⟳ SYNC 14:32** (Klick öffnet das Fenster) bzw. **⚠ SYNC** bei einem Fehler.
* **Gleiches Foto erkennen:** Dateiname + Dateigröße + Aufnahmedatum. Laufwerksbuchstaben und Ordner dürfen sich zwischen den PCs unterscheiden; umbenannte oder neu gespeicherte Dateien gelten als anderes Foto.
* **Konflikte:** Beim allerersten Abgleich wird zusammengeführt (Kategorien beider PCs, die höhere Sternzahl …). Ändern später zwei PCs dasselbe Foto zwischen zwei Abgleichen, setzt sich der zuletzt hochgeladene Stand durch. Eine Taste 1–9, die auf einem PC schon anders vergeben ist, bleibt dort frei.
* Gelöschte Kategorien, Unterkategorien und Orte werden **nicht** übertragen – nur, dass sie keinem Foto mehr zugeordnet sind. Umbenennen wirkt auf den anderen PCs wie eine neue Kategorie.
* Kommandozeile: `phototool sync`.

### Quer- und Hochformat

Das Format wird automatisch aus den Bildmaßen bestimmt – die EXIF-Drehung wird berücksichtigt, ein hochkant gehaltenes Kamerafoto zählt also als Hochformat. Bis 3 % Unterschied gilt ein Bild als quadratisch. In der Seitenleiste unter **FORMAT** (mit Anzahl) oder per Suche `format:quer`, `format:hoch`, `format:quadrat`. Fotos ohne gespeicherte Maße aus älteren Versionen werden beim nächsten Scan einmalig nachgelesen (nur der Dateikopf).

### Suche

Die Suchleiste (`Strg + F` oder `/`) durchsucht ohne Präfix alles auf einmal. Links daneben lässt sich der Standardbereich festlegen (Alles, Name, Kamera, Objektiv, Kategorie, Unterkategorie, Pfad, Datum, Sterne, Farbe, Format, Ort). Beim Tippen erscheinen Vorschläge aus vorhandenen Kameras, Objektiven und Kategorien (`↑`/`↓` und `Tab`/`Enter`).

| Eingabe | Findet |
|---|---|
| `kamera:sony` | Kameramodell enthält „sony“ |
| `objektiv:"24-70"` | Objektiv (Anführungszeichen bei Leerzeichen) |
| `kategorie:urlaub` | Fotos in passenden Kategorien |
| `kategorie:tiere` | Haupt- **oder** Unterkategorie (findet auch alle Katzen) |
| `sub:katze` oder `#katze` | nur Unterkategorie |
| `name:IMG_12` | Dateiname |
| `pfad:2023` | Ordnerpfad |
| `01.01.2026` oder `2026-01-01` | Aufnahmen von genau diesem Tag |
| `03.2026` / `datum:2026` | ganzer Monat / ganzes Jahr |
| `01.06.2025..15.06.2025` | Zeitraum (beide Tage eingeschlossen) |
| `format:hoch` / `quer` / `quadrat` | Hoch-, Querformat oder quadratisch |
| `ort:nürburgring` | gespeicherter Ort |
| `ort:keiner` / `-ort:keiner` | ohne / mit Standort |
| `-sub:privat` | Ausschluss |
| `bmw -kategorie:motorsport` | „BMW“, aber ohne Fotos der Kategorie Motorsport (samt ihrer Unterkategorien) |

**Kategorien ausschließen per Klick:** In der Seitenleiste blendet `Alt`+Klick auf eine Kategorie oder Unterkategorie deren Fotos aus (alternativ: Rechtsklick → „Aus Ergebnissen ausschließen“). Ausgeschlossene Einträge erscheinen durchgestrichen und oben als roter Chip „OHNE …“; ein Klick auf den Chip oder erneut `Alt`+Klick bezieht sie wieder ein. Das lässt sich frei mit der Suche kombinieren. Ein Rechtsklick auf einen Suchbegriff-Chip kehrt ihn um (`kategorie:x` ↔ `-kategorie:x`).

Mehrere Begriffe müssen alle zutreffen. Englische Präfixe (`camera:`, `lens:`, `category:`, `path:`) funktionieren ebenfalls. Groß- und Kleinschreibung spielt keine Rolle.

> Objektiv-Angaben werden beim Scan aus den EXIF-Daten gelesen. Bibliotheken aus der Vorversion werden beim nächsten Scan automatisch ergänzt; die Statusleiste weist darauf hin.

Tipp für große Bestände: Mit dem Filter **„Unkategorisiert“** und der Einzelansicht (`Enter`) lässt sich der Bestand Foto für Foto mit den Zifferntasten durcharbeiten.

**Kategorie-Schnellsuche:** `Strg + K` öffnet ein Suchfeld für Haupt- und Unterkategorien – in der Übersicht für die ausgewählten Fotos, in der Einzel- und Vergleichsansicht für das angezeigte. Ein paar Buchstaben tippen, mit `↑`/`↓` wählen, `Enter` wendet die Kategorie an (bzw. entfernt sie, wenn alle Fotos sie schon haben) und schließt das Feld; `Umschalt + Enter` (oder Klick) lässt es für weitere offen, `Esc` schließt es. Gefunden wird auch über die Hauptkategorie („tiere“ zeigt alle Tiere) oder gezielt mit `Tiere/Kat`. Gibt es den Namen noch nicht, legt `Enter` ihn als Unterkategorie an. Ist in den Einstellungen „Automatisch zum nächsten Foto springen“ an, geht es bei einem einzelnen Foto danach direkt zum nächsten – so lässt sich ein Bestand mit `Strg + K`, ein paar Buchstaben und `Enter` durcharbeiten, ohne die Einzelansicht zu öffnen.

### Tastenkürzel

| Taste | Aktion |
|---|---|
| `1`–`9` | Kategorie umschalten (Auswahl bzw. aktuelles Foto) |
| `0` | Alle Kategorien entfernen |
| `T` | Unterkategorie zuordnen (`Katze` oder `Tiere/Katze`) |
| `Strg + F` / `/` | Bibliothek durchsuchen |
| `Strg + K` | Kategorie suchen und zuweisen |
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
| `Strg + 0–5` | Sterne |
| `Alt + 0–5` | Farbmarke |
| `C` | Auswahl vergleichen (2–4 Fotos) |
| `E` | Zugehörige RAW-Datei bearbeiten |
| Mausrad, `+` / `−` | Einzelansicht: zoomen (zur Mausposition hin) |
| `Z` / Doppelklick | Einzelansicht: Einpassen ↔ 100 % |
| Ziehen | Einzelansicht: gezoomten Ausschnitt verschieben |
| `Strg + Umschalt + C` | Auswahl in Ordner kopieren |
| Rechtsklick | Infos und Aktionen zum Foto bzw. zur Auswahl |
| F1 | Tastenkürzel und Such-Syntax |

In der Einzelansicht blättern auch Klicks an den linken oder rechten Rand (je ein Fünftel der Bildbreite).

**Zoomen in der Einzelansicht:** Mausrad (oder Touchpad-Geste) zoomt zur Mausposition hin, `+`/`−` schrittweise, `Z` oder Doppelklick wechselt zwischen „Einpassen“ und 100 % (Originalpixel). Gezoomt wird der Ausschnitt durch Ziehen verschoben; unten rechts zeigt eine Mini-Übersicht, welcher Teil gerade sichtbar ist. Oben rechts stehen Zoomstufe und die Knöpfe `−`, `+`, `EINPASSEN`, `1:1`. Sobald das Bild größer als die Vorschau dargestellt wird, lädt Phototool es automatisch in voller Auflösung nach (bis zur maximalen Texturgröße der Grafikkarte, höchstens 8192 px). `Esc` setzt erst den Zoom zurück und schließt beim zweiten Druck die Einzelansicht.

### Kommandozeile

Ohne Argumente startet die Oberfläche. Für Automatisierung, Server und das Vorbereiten über Nacht gibt es zusätzlich:

```powershell
phototool add D:\Fotos            # Ordner hinzufügen
phototool scan --threads 4        # alle Ordner inkrementell scannen
phototool thumbs                  # alle fehlenden Thumbnails vorab erzeugen
phototool stats                   # Statistik
phototool categories              # Kategorien auflisten
phototool categories --add Urlaub # Kategorie anlegen
phototool categories --add "Tiere/Katze"         # Unterkategorie anlegen (Hauptkategorie bei Bedarf mit)
phototool tags                    # Unterkategorien auflisten
phototool places --add "Nürburgring" --coords "50.3356, 6.9475"   # Ort anlegen
phototool locate "Nürburgring" "pfad:Rennen"     # Treffern einen Ort geben
phototool locate "48.137, 11.575" "name:IMG_12"  # … oder direkt Koordinaten
phototool locate x "pfad:Rennen" --clear         # manuellen Ort entfernen
phototool export-db D:\Sicherung\fotos.sqlite    # Datenbank sichern
phototool import-db D:\Sicherung\fotos.sqlite    # Sicherung einspielen (Phototool vorher schließen)
phototool location                               # aktuellen Speicherort anzeigen
phototool location E:\Phototool                  # Bibliothek dorthin kopieren und künftig dort nutzen
phototool location --reset                       # zurück zum Standardordner
phototool search "kamera:sony #natur"            # Fotos suchen
phototool sync                                   # mit dem MariaDB-/MySQL-Server abgleichen (einrichten in der App)
phototool raw --add D:\RAW --for D:\Fotos       # RAW-Ordner für einen Bibliotheksordner verknüpfen
phototool raw --add D:\RAW                       # … oder für alle Ordner (--remove zum Lösen)
phototool raw --editor "C:\Program Files\darktable\bin\darktable.exe"   # Bearbeitungsprogramm ("" = Standard)
phototool raw "pfad:Urlaub"                      # zu den Treffern die RAW-Dateien anzeigen (--open öffnet sie)
phototool tag Katze "pfad:Haustiere"            # allen Treffern eine Unterkategorie geben
phototool tag Katze "pfad:Stadt" --remove        # wieder entfernen
phototool export -c Urlaub -t E:\Sortiert          # Kategorie kopieren
phototool export -c Urlaub -t E:\Sortiert --move   # Kategorie verschieben
phototool export --tag Katze -t E:\Sortiert        # Unterkategorie exportieren (→ Tiere\Katze\)
phototool copy "#natur kamera:sony" --to E:\Auswahl   # Suchtreffer kopieren (--move, --by-year)
phototool duplicates                              # Duplikate auflisten (--exact-only, --distance N)
```

Mit `--library <ORDNER>` oder der Umgebungsvariable `PHOTOTOOL_LIBRARY` liegen Datenbank und Cache an einem anderen Ort.

## Daten sichern und Speicherort

Unter **⚙ → „💾 Daten & Speicherort …“**:

* **Speicherort:** zeigt, wo Datenbank und Vorschaubilder liegen (Standard: `%LOCALAPPDATA%\Phototool\data`) und wie groß sie sind. Mit **„Ändern …“** einen neuen Ordner wählen, z. B. eine schnelle SSD oder ein Datenlaufwerk:
  * **Bibliothek dorthin kopieren** (empfohlen) – Datenbank, Vorschaubilder und Kartenkacheln werden kopiert, mit Fortschrittsanzeige und abbrechbar.
  * **Vorhandene Bibliothek verwenden** – wenn im Ordner schon eine liegt (z. B. auf einem zweiten Rechner oder externen Laufwerk).
  * **Leer neu beginnen**.

  Danach startet Phototool neu. Der alte Ordner bleibt unverändert und kann von Hand gelöscht werden. „Standard wiederherstellen“ kehrt zum Standardordner zurück. Der gewählte Ort wird in `%LOCALAPPDATA%\Phototool\data\location.txt` gespeichert; `--library` bzw. `PHOTOTOOL_LIBRARY` haben Vorrang.
* **Datenbank exportieren:** speichert eine vollständige Sicherung als `.sqlite`-Datei – mit Ordnern, Kategorien, Unterkategorien, Orten, Sternen und Farben (ohne Vorschaubilder, die entstehen bei Bedarf neu). Funktioniert auch, während Phototool arbeitet.
* **Datenbank importieren:** spielt eine exportierte Datei ein. Vorher wird angezeigt, was sie enthält; die aktuelle Datenbank wird automatisch unter `backups\` im Bibliotheksordner gesichert. Phototool startet dafür neu. Fremde oder beschädigte Dateien werden abgelehnt.

## Hinweise für 3 TB+

| Thema | Empfehlung |
|---|---|
| **Speicherort der Bibliothek** | Datenbank und Thumbnail-Cache auf eine **SSD** legen (⚙ → „Daten & Speicherort“ oder `--library`). Der Cache braucht etwa 10–20 kB pro Foto, bei 500.000 Fotos also rund 5–10 GB. Die schärfere 768-px-Stufe für große Kacheln (~70 kB) entsteht nur für Fotos, die tatsächlich groß angesehen werden. |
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
│   ├── compare.rs Vergleichsansicht (2–4 Fotos)
│   ├── dups.rs    Duplikat-Ansicht
│   ├── stats.rs   Statistik-Fenster
│   ├── watch.rs   Ordner-Beobachtung (notify)
│   ├── theme.rs   Dunkles/helles Design, Chips, Navigationszeilen, Toasts
│   └── loader.rs  Thread-Pool für Thumbnails/Vorschauen mit „nur Sichtbares“-Warteschlange
├── db.rs          SQLite-Index (WAL), Filter, Kategorien + Unterkategorien, Sterne, Farben, Statistik
├── duplicates.rs  Identische (xxh3) und ähnliche (dHash, Mehrfach-Index) Fotos
├── search.rs      Such-Syntax (kamera:, objektiv:, kategorie:, sub:/#, name:, pfad:, -Ausschluss)
├── raw.rs         RAW-Dateien zu Fotos finden (verknüpfte Ordner, Exportnamen) und öffnen
├── sync.rs        Abgleich der Zuordnungen über MariaDB/MySQL (Versionen, Konflikte, Passwort im Schlüsselbund)
├── shell.rs       Dateien/Ordner im Explorer zeigen bzw. öffnen
├── scanner.rs     Paralleler, inkrementeller Scan (jwalk + rayon)
├── exifinfo.rs    EXIF: Datum, Kamera, Objektiv, GPS, Ausrichtung, Detail-Eigenschaften, Vorschauen
├── thumbs.rs      Thumbnail-Erzeugung und -Cache
├── export.rs      Kategorien und Unterkategorien als Ordnerstruktur exportieren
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
* **GPU-Speicher begrenzt:** Höchstens 2.000 Thumbnail-Texturen bleiben geladen (LRU), davon höchstens 150 in der großen 768-px-Stufe.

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

Release-Builds entstehen automatisch per GitHub Actions, wenn ein Tag `v*` oder `V*` gepusht wird (oder auf GitHub unter „Releases → Draft a new release“ ein Tag wie `V1.2` angelegt wird) – für Windows, Linux und macOS. Eine von Hand hochgeladene .exe sollte mit `PHOTOTOOL_VERSION=V1.2` (bzw. auf dem getaggten Commit) gebaut sein, sonst kennt sie ihre eigene Version nicht und meldet ständig ein Update.

**Versionsnummer:** Sie kommt aus dem Git-Tag, nicht aus `Cargo.toml` – so stimmt die Anzeige im Programm (Werkzeugleiste, `phototool --version`, Dateieigenschaften der .exe) immer mit dem GitHub-Release überein. Release-Builds zeigen genau den Tag (`v0.2.0` → `0.2.0`), lokale Builds den letzten Tag plus Commit (`0.2.0+3.abc1234`), ohne Tag `0.1.0-dev+abc1234`; nicht committete Änderungen werden mit `.geaendert` markiert.

**Update-Hinweis:** Beim Start fragt Phototool im Hintergrund das neueste Release auf GitHub ab (`repository` in `Cargo.toml`). Ist es neuer als die eigene Version, erscheint unten rechts in der Statusleiste **„⬆ UPDATE x.y.z VERFÜGBAR“** – ein Klick öffnet die Release-Seite. Abgefragt wird nur die öffentliche Release-Seite, ohne Anmeldung und ohne Daten über Fotos oder Bibliothek; offline passiert einfach nichts. Abschaltbar unter ⚙ → „Beim Start nach Updates suchen“, dort gibt es auch „Jetzt nach Updates suchen“.

## Lizenz

[MIT](LICENSE)
