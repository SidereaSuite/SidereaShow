# Siderea Show — Design

Stand 2026-11-29, im Gespräch mit dem Maintainer festgelegt. Grundlage für den Umsetzungsplan und die Tickets in Jira **SIDSHOW**.

## Absicht

Siderea Show ist ein **Viewer** für die eigenen Astro-Aufnahmen: FITS- und andere Astronomie-Dateien öffnen, sinnvoll gestreckt
ansehen, Histogramm und Header lesen. Der Anlass: der Maintainer will Astro-Kollegen schnell zeigen, was er aufgenommen hat, und selbst eine
Session schnell durchsehen — per Doppelklick bzw. „Öffnen mit“ direkt aus Finder, Explorer oder Dateimanager.

Die App gehört zur Suite um Siderea Stack und Siderea Planets und sieht auch so aus. Das Repo liegt unter
`github.com/SidereaSuite/SidereaShow`, erst privat, später öffentlich.

## Ziele (v1)

1. **Öffnen:** FITS (`.fit`, `.fits`, `.fts`, auch kachelkomprimiert `.fz`), XISF, TIFF (8/16/32 bit), PNG, JPEG.
2. **Ansehen:** Zoom (Fit, 100 %, stufenlos), Pan, Pixelwerte unter dem Mauszeiger (Rohwert/ADU und normiert).
3. **Stretch und Histogramm:** nur **Auto-Stretch** (Auto-STF) an/aus — aus heißt linear; Farbkanäle gekoppelt oder getrennt. Das
   Histogramm ist reine Anzeige. Kein manueller Stretch (Maintainer, 2026-11-29: Show ist ein Viewer, Strecken macht Siderea Stack).
4. **Debayer:** Rohbilder von Farbkameras (`BAYERPAT` im Header) erscheinen direkt in Farbe, die Rohansicht ist umschaltbar.
5. **Header-Infos:** der komplette Header mit Suche; Werte lassen sich anheften (Favoriten, gelten für alle Dateien) und erscheinen dann
   oben im Panel und als Info-Zeile im Bild. Dazu berechnete Werte (Pixelmaßstab, Bildfeld, Gesamtbelichtung, Koordinaten lesbar).
6. **Durchblättern:** ←/→ springt zur nächsten/vorigen Datei im Ordner, der Filmstreifen unten zeigt Vorschaubilder.
7. **Vollbild-Präsentation:** eine Taste blendet alles außer dem Bild (und optional der Info-Zeile) aus.
8. **„Öffnen mit Siderea Show“** auf macOS, Windows und Linux, dazu Drag & Drop aufs Fenster.
9. **Drei Plattformen** aus einer Codebasis, Builds und Releases über GitHub Actions wie bei Planets.
10. **Bildvergleich** (gebaut, SIDSHOW-20; Maintainer, 2026-11-29: zuerst v2, dann in den Umfang genommen): zwei Bilder nebeneinander mit gekoppeltem Zoom/Pan und gleichem
    Stretch, per Taste umschaltbar auf **Blinken** an derselben Stelle.
11. **Export der Ansicht** (gebaut, SIDSHOW-21): das ganze Bild in voller Auflösung mit dem Zustand der Ansicht als PNG oder JPEG speichern oder in die Zwischenablage
    kopieren, auf Wunsch mit der Info-Zeile. Die geöffnete Datei ist nie ein Ziel, geschrieben wird nur, wohin die Person im Speichern-Dialog zeigt.

## Nicht-Ziele

- **Kein Bearbeiten.** Kein Speichern veränderter Daten, kein Stacking, keine Kalibrierung, keine Werkzeuge, die Pixel verändern.
  Der Stretch ist eine Ansicht, keine Bearbeitung — die Datei bleibt unangetastet.
- **Kein manueller Stretch** (keine Black/Mid/White-Griffe, kein Asinh/Log, keine Kurven) — dafür gibt es Siderea Stack.
- **Kein Ersatz für Siril/PixInsight**, kein Plate Solving, keine Photometrie.
- **v1 ohne:** SER-Videos, Kamera-RAW (CR2/NEF/ARW), WCS-Gitter (siehe „Später“). Bildvergleich und Export der Ansicht waren zuerst für v2 vorgesehen und sind gebaut (SIDSHOW-20, SIDSHOW-21, siehe Ziele 10 und 11).

## Anti-Ziele (wäre ein Fehlschlag, auch wenn es technisch läuft)

- Das Öffnen dauert so lange, dass man beim Zeigen wartet. Ein 26-MP-Frame (IMX455, 6248 × 4176, 16 bit) muss in **unter einer Sekunde**
  sichtbar sein, der Sprung zum Nachbarbild mit Vorabladen in **unter 150 ms**.
- Ein Bild erscheint schwarz oder ausgebrannt, weil der Stretch nicht passt. Das erste Bild nach dem Öffnen muss ohne Zutun gut aussehen.
- Die App ändert, sperrt oder überschreibt eine Datei.
- Die Installation reißt Siril oder PixInsight den Doppelklick weg (siehe „Öffnen mit“).
- Die App stürzt bei einer kaputten oder exotischen Datei ab, statt eine verständliche Meldung im Bildbereich zu zeigen.

## Ansätze

| Ansatz | Was dafür spricht | Was es kostet |
|---|---|---|
| **Tauri 2 + Vue 3 wie Planets** (gewählt) | CI, Release, Signatur, Updater, Lizenzprüfung, Hilfe-Ansicht, Histogramm-Karte und Design-Skills 1:1 übernehmbar; Show sieht wie Planets aus | Oberfläche in TypeScript statt Rust; Bilder müssen in die Webview (Engpass laut Planets-Messung ~100 MB/s) |
| egui/eframe (alles Rust) | eine Sprache, GPU-Textur direkt, kleine Binaries, kein WebKitGTK | wirkt wie ein Entwicklerwerkzeug (in Planets deshalb verworfen), Pipeline/Updater/Dateizuordnung neu |
| Slint | nativ und hübscher als egui | eigene DSL, Design-Skills greifen nicht, kleinere Community |

**Gewählt: Tauri 2 + Vue 3.** Der ursprüngliche Wunsch des Maintainers war „UI in Rust“. Entschieden hat er sich für die Planets-Technik, weil sich so die
gesamte Infrastruktur übernehmen lässt. Der Rechenkern bleibt reines Rust. Den Engpass bei der Übertragung umgeht Show, indem es nie das
ganze Bild in die Webview schickt, sondern nur den sichtbaren Ausschnitt in Bildschirmauflösung (siehe „Anzeige“).

## Architektur

Cargo-Workspace wie Planets (Edition 2024, `unsafe_code = "forbid"`, Clippy ohne Warnungen, Toolchain in `rust-toolchain.toml`).

```
crates/core/     show-core     Bildtyp, Statistik, Histogramm, Stretch, Debayer, Ausschnitt rendern — GUI-frei
crates/io/       show-io       Leser: FITS (inkl. .fz), XISF, TIFF/PNG/JPEG; einheitliches Metadatenmodell
crates/session/  show-session  Offene Datei, Ordnerliste, Vorabladen, Cache, Vorschaubilder, Einstellungen — GUI-frei
app/             Tauri-App: app/src = Vue-Frontend, app/src-tauri = dünne Rust-Shell mit Commands
```

**Eigener FITS-Leser** in `show-io`, reines Rust, keine C-Bibliothek (cfitsio) und kein Code aus Planets — der Planets-Leser kann nur die
erste HDU und keine Kompression. Ein späteres Zusammenführen in einen gemeinsamen Crate ist möglich, weil beide GPL-3 sind, wird aber jetzt
nicht gemacht.

### Datenmodell

- `Image`: Breite, Höhe, 1 oder 3 Ebenen als `f32` (Mono, RGB), dazu der **Rohwert-Bezug** (BITPIX, BZERO/BSCALE bzw. Sample-Format), damit
  die Statusleiste den Wert in ADU zeigen kann. Normiert wird für die Anzeige, nicht beim Lesen — die Rohwerte bleiben erhalten.
- `Document`: eine Datei mit einer Liste von `Hdu`s (bei XISF: Bilder), je mit `ImageInfo` (Größe, Typ, Ebenen) und `Vec<HeaderCard>`.
- `HeaderCard { key, value: Value, comment, source }` — `Value` ist Text, Ganzzahl, Gleitkomma, Logisch oder leer. FITS: inkl.
  `CONTINUE` (lange Texte), `HIERARCH`, `COMMENT`, `HISTORY`. XISF: `FITSKeyword`-Elemente **und** XISF-`Property`s (als eigene `source`).
  TIFF/PNG/JPEG: die wenigen vorhandenen Felder (Größe, Bittiefe, Software, ggf. EXIF-Grunddaten).

### Leser (v1)

| Format | Umfang |
|---|---|
| FITS | Primäre HDU und alle `IMAGE`-Extensions; BITPIX 8, 16, 32, 64, −32, −64; BZERO/BSCALE (auch das übliche unsigned-16 mit BZERO 32768); NAXIS 2, NAXIS 3 mit 3 Ebenen = RGB, mehr Ebenen = Würfel mit Ebenenwahl; `BINTABLE`/`TABLE` nur als Header-Info („Tabelle, n Zeilen“) |
| FITS kachelkomprimiert | `ZIMAGE` in BINTABLE: `RICE_1`, `GZIP_1`, `GZIP_2`, `NOCOMPRESS`; `.fz`-Dateien. `HCOMPRESS_1` und `PLIO_1` → verständliche Meldung „nicht unterstützt“ |
| XISF 1.0 | monolithische Dateien, XML-Header, `attachment`-Blöcke, Sample-Formate UInt8/16/32, Float32/64, Kompression zlib, lz4, lz4hc, zstd jeweils mit und ohne Byte-Shuffling; `inline`/`embedded`-Daten; mehrere Bilder |
| TIFF | 8/16 bit Ganzzahl und 32 bit Float, Mono und RGB, unkomprimiert/LZW/Deflate |
| PNG, JPEG | 8/16 bit (PNG), über den `image`-Crate |

Robustheit: jeder Leser gibt bei kaputten Dateien einen beschreibenden Fehler zurück (`thiserror`), nie Panic; Größenangaben aus dem Header
werden gegen die Dateigröße geprüft, bevor Speicher reserviert wird.

### Bildverarbeitung (nur Ansicht)

- **Statistik je Kanal:** Min, Max, Median, MAD — für große Bilder auf einer Stichprobe (z. B. jedes n-te Pixel, ≥ 1 Mio. Werte), damit
  das Öffnen schnell bleibt.
- **Histogramm:** 4096 Klassen je Kanal plus Luminanz, Darstellung im Frontend logarithmisch.
- **Stretch** (in der Oberfläche nur Auto an/aus, Maintainer 2026-11-29):
  - **Auto-STF** (Standard): Midtones-Transfer-Funktion mit Shadows-Clipping bei Median − 2,8 · MAD und Ziel-Hintergrund 0,25 — die
    übliche Bildschirm-Streckung für lineare Astro-Daten. Parameter in `docs/`, nicht im Code verstreut.
  - **Aus = Linear:** der Anzeigebereich des Datentyps 1:1.
  - Asinh, Log und Manuell sind im Rechenkern vorhanden (SIDSHOW-7), werden in der Oberfläche aber nicht angeboten.
  - Bereits nichtlineare Bilder (8-bit JPEG/PNG, Float-Werte schon in 0..1 mit hohem Median) bekommen standardmäßig **Linear** statt Auto-STF,
    damit fertige Bilder nicht überstreckt werden. Die Regel steht in `docs/stretch.md`.
- **Kanäle:** gekoppelt (ein STF für alle) oder getrennt (je Kanal; neutralisiert den Hintergrund). Ansicht RGB, R, G, B oder Luminanz.
- **Debayer:** bilinear, Muster RGGB/BGGR/GRBG/GBRG aus `BAYERPAT` (bzw. XISF `ColorFilterArray`), Offset aus `XBAYROFF`/`YBAYROFF`
  bzw. `ROWORDER` beachten. Schalter „Farbe / Roh“; ohne Muster im Header bleibt das Bild mono und der Schalter erlaubt die Musterwahl von Hand.
- **Reihenfolge der Zeilen:** FITS ist unten-links-Ursprung; Show zeigt wie die gängigen Astro-Programme (Bild gespiegelt gegenüber der
  Rohreihenfolge, `ROWORDER` beachtet). Festlegung und Begründung in `docs/formats.md`.

### Anzeige (Rust → Webview)

- Rust hält die Daten; das Frontend bekommt nur **8-bit-RGBA des sichtbaren Ausschnitts in Gerätepixeln**. Für ein 4K-Fenster sind das
  ≈ 33 MB, bei Fit auf einem 2560er-Fenster deutlich weniger.
- Übertragung **binär** (`tauri::ipc::Response` bzw. ein eigenes URI-Schema), nicht als JSON. Welcher Weg schneller ist, misst das erste
  App-Ticket (Planets hat das nicht gemessen) — das Ergebnis kommt nach `docs/gui-toolkit.md`.
- **Pyramide:** beim Öffnen entstehen herunterskalierte Stufen (½, ¼, …), damit Fit und kleine Zooms nicht jedes Mal das volle Bild abtasten.
- Zoom/Pan wirken sofort per CSS-Transform auf das letzte Bild; das scharfe Bild für den neuen Ausschnitt wird nachgeladen (entprellt,
  ältere Anfragen verworfen). Ab 100 % Nearest-Neighbour, darunter Mittelung.
- Pixelwert unter dem Mauszeiger: eigener, gedrosselter Command, liefert Rohwert(e) und normierte Werte.

### Session

- Beim Öffnen einer Datei liest `show-session` den Ordner (nur unterstützte Endungen, natürliche Sortierung nach Name — `Light_2` vor
  `Light_10`) und lädt die Nachbarn ±1 im Hintergrund vor (`rayon`). Cache mit Obergrenze nach Speicher (Standard: 3 dekodierte Bilder).
- **Vorschaubilder** für den Filmstreifen: Auto-STF, lange Kante 160 px, im Hintergrund, sichtbare zuerst; im Speicher gecacht
  (ein Disk-Cache kommt nur, wenn große Ordner das brauchen).
- Einstellungen (Favoriten, Panel-Zustand, Auto-Stretch an/aus, Theme) als JSON im App-Config-Ordner.

### Öffnen mit / Dateizuordnung

- `fileAssociations` in `tauri.conf.json` für `fit fits fts fz xisf` (TIFF/PNG/JPEG **nicht** — dafür gibt es Systemviewer).
  - **macOS:** `role: Viewer`, `rank: Alternate` → steht unter „Öffnen mit“, wird nicht Standard. Dateien kommen über `RunEvent::Opened`
    (Muster aus Planets: Warteschlange + Event `files-opened` + Command `take_opened_files`).
  - **Windows (NSIS):** Eintrag nur unter `OpenWithProgids`, ohne die Standard-Zuordnung zu setzen. Ob Tauris NSIS-Vorlage das so
    erlaubt, prüft das Ticket — notfalls mit eigenem NSIS-Hook. Pfad kommt über `argv`.
  - **Linux:** `.desktop`-Datei mit `MimeType=image/fits;application/fits;…` und `%F`; Pfad über `argv`.
- `tauri-plugin-single-instance`: ein zweiter Start (Doppelklick auf eine weitere Datei) reicht den Pfad an das laufende Fenster weiter,
  statt ein zweites Fenster zu öffnen.
- Drag & Drop einer Datei oder eines Ordners aufs Fenster öffnet sie bzw. die erste Datei im Ordner.

### Oberfläche

Verbindlich beschrieben in `docs/design.md`; Werte und Bausteine sind seit SIDSHOW-22 das gemeinsame Design Carbon aus `SidereaDesign` (Kopie der Tokens in `docs/design/tokens.css`). Kurz:

- **Bild zuerst:** Toolbar oben (44 px), Bild in der Mitte, rechts ein einklappbares, in der Breite ziehbares Panel mit
  **Histogramm/Stretch** und **Header**, unten der **Filmstreifen**, ganz unten die **Statusleiste**.
- Info-Zeile im Bild (angeheftete Werte, z. B. „M 31 · 300 s · Gain 100 · −10 °C“), ein-/ausblendbar.
- **Vollbild-Präsentation** (`F`): nur Bild, optional Info-Zeile; ←/→ blättert weiter; Esc beendet.
- **Farben „Carbon“** aus Siderea Stack (warmes Anthrazit, ein oranger Akzent `#F0963C`), **Aufbau und Token-Struktur** aus Planets.
  Dark ist Standard, Light folgt dem System.
- Mehrere Bild-HDUs: Auswahl in der Toolbar; Würfel: Ebenen-Regler.
- **Sprache der Oberfläche: Englisch** wie Planets (Festlegung ohne Rückfrage); Hilfe in der App wie bei Planets aus Markdown-Seiten.

### Tastatur

| Taste | Aktion |
|---|---|
| ← / → | vorige / nächste Datei im Ordner |
| F | Vollbild-Präsentation an/aus, Esc beendet |
| 0 / 1 | Fit / 100 % (am Mac zusätzlich ⌘0 / ⌘1) |
| + / − | Zoom |
| A | Auto-Stretch an/aus (aus = linear) |
| L | Kanäle koppeln/trennen |
| D | Debayer Farbe/Roh |
| I | Info-Zeile im Bild an/aus |
| P | rechtes Panel ein/aus (Tab bleibt für den Tastaturfokus) |
| ⌘/Strg+O | Datei öffnen |

## Infrastruktur (aus Planets übernommen)

- **CI** (`ci.yml`): Push und PR; macOS/Windows/Linux: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `pnpm build`,
  `pnpm test`, Tauri-Smoke-Build; Linux zusätzlich `cargo deny`, `pnpm check:licenses`, Devtools-Guard. Actions per SHA gepinnt.
- **Release** (`release.yml`): Tag `v*` → Draft-Release; macOS universal (signiert + notarisiert), Windows NSIS (+ Portable-ZIP,
  unsigniert), Linux AppImage + `.deb` (gebaut auf Ubuntu 22.04); `SHA256SUMS.txt`. Versionsprüfung Tag ↔ `Cargo.toml` ↔ `package.json`
  ↔ `tauri.conf.json`. Asset-Namen `Siderea-Show_[version]_…`.
- **Lizenz:** GPL-3.0-or-later; `deny.toml`, `about.toml`, npm-Lizenzcheck, `third-party-licenses.html` im About-Dialog.
- **Kennungen:** Bundle-ID `de.kuhlmay.siderea.show`, Crates `show-*`, Tickets `SIDSHOW-N`, Commits `[TYPE] SIDSHOW-N - Message`.
- **Changelog** `app/CHANGELOG.md` zweisprachig wie Planets.
- **Deploy-Hook** nach Commit (`.githooks/post-commit` → `scripts/deploy-debug.sh`) wie Planets.

**Solange das Repo privat ist** (SIDSHOW-19; was mit dem Öffentlichmachen zu klicken ist: `docs/release.md`):

- **Updater** ist gebaut und eingeschaltet (Plugin, Capability, Endpunkt und öffentlicher Schlüssel in `tauri.conf.json`, „Check for Updates…“,
  Update-Dialog). Die Release-Adresse antwortet bei einem privaten Repo mit 404: die Prüfung beim Start schweigt, die von Hand sagt, dass keine
  Update-Information geholt werden konnte. Mit dem ersten veröffentlichten Release läuft er von selbst.
- **GitHub Pages** (Projektseite aus `site/`, `pages.yml`) braucht bei der Free-Organisation ein öffentliches Repo; beide Jobs laufen nur, wenn
  `github.event.repository.private` falsch ist. Der Bau der Seite wird in `ci.yml` trotzdem bei jedem Push geprüft.
- **CI:** Push und Pull Request laufen auf Linux; auf macOS und Windows (Minuten teuer) erst, wenn das Repo öffentlich ist (die Matrix liest
  `github.event.repository.private`). `workflow_dispatch` fährt immer alle drei.
- **Secrets** für Signatur/Notarisierung (`APPLE_*`, `TAURI_SIGNING_*`) müssen im neuen Repo bzw. in der Organisation `SidereaSuite` neu
  hinterlegt werden; der Updater-Schlüssel ist ein **neuer**, nicht der von Planets.

## Tests

- Leser: synthetische Dateien, im Test erzeugt (jede BITPIX, BZERO-unsigned, NAXIS 3, Extensions, `CONTINUE`/`HIERARCH`, Rice/GZIP,
  XISF mit jeder Kompression und Shuffling), dazu kaputte Dateien (abgeschnitten, falscher Header, riesige NAXIS) → Fehler statt Panic.
- Echte Beispieldateien (ZWO/QHY/ASIAIR/N.I.N.A.-FITS, Siril- und PixInsight-Ergebnisse, `.fz`) liegen in `re-local/` (nicht in Git), die
  Tests überspringen sich ohne sie.
- Stretch/Statistik: Unit-Tests gegen bekannte Werte; Debayer gegen ein synthetisches Muster.
- Performance: ignorierter Release-Test misst Öffnen + erstes Bild für 26 MP; Ziele siehe Anti-Ziele.
- Frontend: `vitest` für reine Logik (`app/src/logic/`).
- Jeder Test muss einmal rot gewesen sein (globale Regel).

## Später

Bildvergleich und Export stehen nicht mehr hier: sie sind gebaut (Ziele 10 und 11).

- SER-Videos (Frame-Regler), Kamera-RAW, WCS-Koordinaten unter dem Mauszeiger und Gitter, Disk-Cache für Vorschaubilder.

## Getroffene Entscheidungen

| Thema | Entscheidung |
|---|---|
| UI-Technik | Tauri 2 + Vue 3 wie Planets, Rechenkern reines Rust |
| FITS-Leser | eigener Leser in Show, nicht aus Planets geteilt |
| Formate v1 | FITS (+ `.fz`), XISF, TIFF/PNG/JPEG |
| Design | Carbon-Farben aus Stack, Aufbau und Token-Struktur aus Planets |
| Layout | Bild zuerst, rechtes Panel einklappbar (Histogramm/Stretch, Header), Filmstreifen unten |
| Zeigen v1 | Ordner durchblättern, Vollbild-Präsentation |
| Bildvergleich | gebaut (nebeneinander + Blinken), zuerst v2, dann in den Umfang genommen (SIDSHOW-20) |
| Export | gebaut (PNG/JPEG, Zwischenablage), zuerst v2, dann in den Umfang genommen (SIDSHOW-21) |
| Stretch | nur Auto-Stretch an/aus, Histogramm als Anzeige, kein manueller Stretch (Maintainer, 2026-11-29) |
| Header-Infos | komplette Liste mit Suche + angeheftete Favoriten (global) + Info-Zeile im Bild + berechnete Werte |
| Debayer | ja, bilinear nach `BAYERPAT`, Roh umschaltbar |
| Öffnen mit | nur „Öffnen mit“, nicht Standard-App |
| Lizenz | GPL-3.0-or-later |
| Repo | `SidereaSuite/SidereaShow`, privat, später öffentlich (Updater, Projektseite und volle CI-Matrix liegen bereit, SIDSHOW-19) |
| Plan | Design-Doku + Mockup im Repo, Umsetzung als Tickets in Jira SIDSHOW |

**Festlegungen ohne Rückfrage** (ohne Rückfrage, bitte beim Lesen prüfen): Auto-STF als Standard mit den üblichen Parametern; Linear als Standard für
bereits nichtlineare Bilder; Oberfläche Englisch; Bundle-ID `de.kuhlmay.siderea.show`; TIFF/PNG/JPEG nicht in der Dateizuordnung;
Cache 3 Bilder; Vorschaubilder 160 px; Leistungsziele < 1 s Öffnen, < 150 ms Blättern.

## Offene Fragen / Risiken

- **Übertragung in die Webview** bei 4K/5K-Bildschirmen und Retina: ein voller Ausschnitt kann > 30 MB sein. Messung im ersten App-Ticket;
  reicht es nicht, wird der Ausschnitt bei Bewegung in halber Auflösung geschickt und scharf nachgeladen.
- **Windows-NSIS und „nur Öffnen mit“:** Tauris Standard-Vorlage setzt die Zuordnung womöglich als Standard. Klärung im Ticket.
- **Linux/WebKitGTK:** Übertragung und Canvas-Leistung nicht gemessen (wie in Planets).
- **XISF-Varianten:** verteilte XISF (`.xish` + Blöcke) wird nicht unterstützt — Meldung statt Absturz.
- **Planets zieht später nach `SidereaSuite` um** (Maintainer, 2026-11-29): betrifft die Update-URL und `SOURCE_URL` von Planets, nicht Show.
