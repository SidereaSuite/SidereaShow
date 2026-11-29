# Dateiformate

Was Siderea Show liest und wie die Werte ins gemeinsame Datenmodell (`show-core::Image`, `show-io::Document`) übersetzt werden.
Die Leser stehen in `crates/io`; das Bildmodell in `crates/core/src/image.rs`.

## Datenmodell in Kürze

- `Image.planes` enthält **physikalische Werte** als `f32` (`BZERO + BSCALE · gespeicherter Wert`). Normiert wird erst für die
  Anzeige (`Image::display_range`), nicht beim Lesen.
- `Image.raw` (`RawScale { kind, bzero, bscale }`) behält den Rohwert-Bezug: gespeicherter Typ und Skalierung, damit die Statusleiste
  den Wert in ADU zeigen kann.
- `display_range()` ist der Bereich, der auf 0…1 abgebildet wird: bei Ganzzahlen der Nennbereich des gespeicherten Typs
  (durch BZERO/BSCALE abgebildet, z. B. 0…65535 bei 16 Bit ohne Vorzeichen), bei Gleitkomma 0…1 wenn das Maximum ≤ 1 ist, sonst 0…Maximum
  (gestackte Ergebnisse in ADU werden so nicht weiß abgeschnitten). `NaN` und ±∞ zählen dabei nicht.
- Fehler sind `Error::Io`, `Error::Malformed` (kaputte Datei) oder `Error::Unsupported` (gültig, aber nicht lesbar); die Meldungen sind
  verständliche englische Sätze für die Oberfläche. Ein Leser gibt nie Panic zurück, und Größenangaben aus dem Header werden gegen die
  Dateigröße geprüft, **bevor** Speicher reserviert wird.

## FITS

Eigener Leser in reinem Rust (`crates/io/src/fits/`). Dieser Stand liest **unkomprimierte** Dateien; kachelkomprimierte Bilder (`.fz`,
`ZIMAGE`) folgen in SIDSHOW-4 — bis dahin erscheint eine solche HDU als Tabelle.

### Aufbau

- `open` geht alle HDUs durch (Header lesen, Daten überspringen) und liefert je HDU `kind`, `name`, `info` und alle Header-Karten in
  Dateireihenfolge. Pixel werden erst von `read_image` gelesen, und zwar Ebene für Ebene mit einem einzigen Lesezugriff.
- **HDU-Arten:** primäre HDU und `XTENSION = 'IMAGE'` mit Daten → `Image`; `BINTABLE`/`TABLE` → `Table { rows }` (nur Info, nicht
  anzeigbar); alles ohne Pixel (NAXIS 0, unbekannte Extension) → `Empty`.
- **Namen:** primäre HDU `PRIMARY`, Extensions `EXTNAME` oder `HDU n` (n = Index).
- Nach der letzten HDU folgende Bytes, die nicht mit `XTENSION` beginnen, werden ignoriert; ein fehlendes Block-Padding am
  Dateiende ist erlaubt.

### Header

80-Zeichen-Karten in 2880-Byte-Blöcken bis `END`. Ganzzahl, Gleitkomma (auch `D`-Exponent), Logisch (`T`/`F`), Text (`''` wird zu `'`,
Leerzeichen am Ende entfallen) und leer; komplexe Werte und Unverständliches bleiben als Text erhalten. `CONTINUE`-Ketten (Text endet
auf `&`) werden zu **einer** Karte verbunden, `HIERARCH a b c = wert` heißt `a b c`. `COMMENT`, `HISTORY` und Leerschlüssel behalten ihren
Text als `Value::Text` ohne Kommentar; Einrückung bleibt erhalten, nur Leerzeichen am Ende entfallen. Haben mehrere `CONTINUE`-Karten
einen Kommentar, werden diese mit Leerzeichen verbunden.

### Datentypen

| BITPIX | gespeichert | `SampleKind` |
|---|---|---|
| 8 | UInt8 | `U8` |
| 16 | Int16 | `I16`, bei `BZERO = 32768` und `BSCALE = 1` → `U16` |
| 32 | Int32 | `I32`, bei `BZERO = 2147483648` und `BSCALE = 1` → `U32` |
| 64 | Int64 | `I64` |
| −32 / −64 | Float32 / Float64 | `F32` / `F64` |

Die beiden üblichen „unsigned“-Konventionen werden als `U16`/`U32` mit `bzero = 0` gemeldet: der gespeicherte Wert ist dann schon die
Kamera-ADU (0…65535), nicht eine negative Zahl. BITPIX 64 mit `BZERO = 2^63` (unsigned 64) bleibt `I64` mit großem `bzero`; die Werte stimmen im Rahmen der `f32`-Genauigkeit. `BSCALE = 0` ist ungültig und wird wie 1 behandelt. `BLANK` wird nicht ausgewertet.

### Ebenen

| NAXIS3 | Bedeutung | `read_image(…, plane)` |
|---|---|---|
| fehlt oder 1 | Mono | `None` |
| 3 | RGB (3 Ebenen R, G, B) | `None` = alle drei; `Some(i)` = nur Ebene i als Mono |
| 2 oder ≥ 4 | Würfel | `None` = Ebene 0; `Some(i)` = Ebene i als Mono |

`NAXIS 1` ist eine einzelne Zeile. Weitere Achsen ab NAXIS4 sind nur mit Länge 1 zulässig, sonst `Unsupported`.

### Zeilenreihenfolge

FITS speichert die **unterste Zeile zuerst**. Show zeigt wie die gängigen Astro-Programme (PixInsight, Siril, DS9): Zeile 0 von
`Image.planes` ist die **obere** Bildzeile, die Dateireihenfolge wird also umgekehrt. Ausnahme: `ROWORDER = 'TOP-DOWN'` (z. B. von
einigen Aufnahmeprogrammen) — dann bleibt die Dateireihenfolge. `ROWORDER = 'BOTTOM-UP'` oder ein fehlendes Schlüsselwort ist der
Normalfall. Gespiegelt wird beim Umwandeln in `f32`, es gibt keine zweite Kopie.

### Bayer-Muster

`BAYERPAT` (`RGGB`, `BGGR`, `GRBG`, `GBRG`, Groß-/Kleinschreibung egal) beschreibt das Muster ab der **ersten Dateizeile**. Daraus
wird `Image.cfa` relativ zu **angezeigter Zeile 0 / Spalte 0**:

1. `XBAYROFF` / `YBAYROFF` verschieben den Ursprung des Musters (nur die Parität zählt).
2. Wird die Zeilenreihenfolge umgekehrt, ist die letzte Dateizeile die angezeigte Zeile 0; bei gerader Höhe ist das eine ungerade
   Musterzeile, das Muster wechselt dann die Zeilen (`RGGB` → `GBRG`).

Bei RGB-Bildern und unbekannten Mustern bleibt `cfa` leer. `BayerPattern::shift(dx, dy)` rechnet ein Muster auf einen um dx Spalten und
dy Zeilen verschobenen Ursprung um.

### Robustheit

Die Größe eines Bildes ist `NAXISn · |BITPIX|/8` und wird gegen den Rest der Datei geprüft; `PCOUNT`/`GCOUNT` beeinflussen sie nicht (eine
Image-Extension verlangt `PCOUNT 0` und `GCOUNT 1`). Mehr als 10 000 HDUs lehnt `open` ab. Ein kaputter Header oder abgeschnittene Daten
einer **späteren** HDU lassen das ganze `open` fehlschlagen (bewusst: eine klare Meldung statt eines halben Dokuments).

Fehlerfälle mit eigener Meldung: kein `SIMPLE` am Anfang, Header ohne `END`, ungültiges `BITPIX`, `NAXIS` außerhalb 0…999, fehlendes
oder negatives `NAXISn`, Größen, die 64 Bit überlaufen, und Daten, die länger sind als der Rest der Datei (abgeschnitten). Wird eine
Datei zwischen `open` und `read_image` verändert (andere Größe oder Art der HDU), gibt `read_image` einen Fehler zurück. Ein fehlender
HDU- oder Ebenenindex wird ebenfalls als `Malformed` gemeldet.

## XISF

Eigener Leser in reinem Rust (`crates/io/src/xisf.rs`) für **monolithische XISF-1.0-Dateien** (PixInsight, Siril): Signatur `XISF0100`, Länge des
XML-Headers (`u32`, little endian), 4 reservierte Bytes, XML-Header (UTF-8, mit Nullbytes aufgefüllt), danach die Datenblöcke. Das XML liest
`quick-xml` (MIT); Entitäten aus einer DTD werden nie aufgelöst. Der Header ist auf 64 MiB begrenzt.

### Aufbau

- Jedes `<Image>` ist eine HDU (`HduKind::Image`). Name: das Attribut `id`, sonst `Image n` (n zählt ab 1). `open` liest nur den Header; `read_image`
  liest ihn erneut und dekodiert das gewünschte Bild.
- **Datenblöcke:** `location="attachment:pos:size"`, `inline:base64` / `inline:hex` (Text im Image-Element) und `embedded` (Kind `<Data
  encoding=…>`). Ein `compression`-Attribut am `<Data>`-Element hat Vorrang vor dem am `<Image>` (so schreibt PixInsight eingebettete Bilder).
- **Sample-Formate:** `UInt8`, `UInt16`, `UInt32`, `Float32`, `Float64` → `SampleKind` `U8`, `U16`, `U32`, `F32`, `F64`. Ganzzahlen haben `bzero 0`
  und `bscale 1` (der gespeicherte Wert ist die ADU); Gleitkommawerte bleiben physikalisch. `UInt64`, `Complex32/64` und `colorSpace="CIELab"`
  sind `Unsupported` mit eigener Meldung. Das Attribut `bounds` wird ignoriert: das Bildmodell hat keinen eigenen Anzeigebereich, `display_range()`
  entscheidet wie bei FITS (Gleitkomma ≤ 1 → 0…1, sonst 0…Maximum). Auch `orientation` (Spiegelung/Drehung) wird ignoriert: das Bild
  erscheint, wie es gespeichert ist.
- **Anordnung:** `pixelStorage` `Planar` (Standard) und `Normal` (interleaved); `byteOrder` `little` (Standard) und `big`. Bei planaren, unkomprimierten
  Anhängen werden nur die gewünschten Ebenen gelesen.
- **Zeilen:** XISF speichert von oben nach unten, Zeile 0 ist die obere Bildzeile — es wird **nicht** gespiegelt.

### Ebenen

`geometry="Breite:Höhe:Kanäle"`; mehr als drei Zahlen (mehr als zwei Dimensionen) sind `Unsupported`.

| `colorSpace` | Kanäle | `ImageInfo.depth` | `read_image(…, plane)` |
|---|---|---|---|
| `Gray` | 1 | 1 | `None` |
| `Gray` | 3 | 3 (wie FITS: RGB) | `None` = alle drei; `Some(i)` = Ebene i |
| `Gray` | 2 oder ≥ 4 | Kanalzahl (Würfel) | `None` = Ebene 0; `Some(i)` = Ebene i |
| `RGB` | ≥ 3 | 3 | `None` = R, G, B; weitere Kanäle (Alpha) werden ignoriert |

### Kompression

`compression="codec:unkomprimierte-Größe[:Elementgröße]"` mit `zlib` (`flate2`, MIT/Apache-2.0), `lz4` und `lz4hc` (`lz4_flex`, MIT; dasselbe
Blockformat) und `zstd` (`ruzstd`, MIT, reiner Rust-Decoder). Ein Suffix `+sh` (`zlib+sh`, …) bedeutet Byte-Shuffling: nach dem Entpacken wird
mit der Elementgröße zurückgemischt (fehlt sie, gilt die Sample-Größe). `ImageInfo.compression` zeigt `zlib`, `lz4+sh` usw.

`subblocks="c1,u1:c2,u2…"` (einzeln komprimierte Teilblöcke) wird unterstützt; das Zurückmischen läuft dann über den ganzen zusammengesetzten
Block (erst den ganzen Block zusammensetzen, dann zurückmischen — so wie PixInsight erst mischt und dann in Teilblöcke teilt). Das ist nur mit selbst
erzeugten Dateien getestet, nicht mit einer großen Datei aus PixInsight. Besteht ein `zstd`-Block aus mehreren aneinandergehängten Frames, werden alle gelesen.

### Header

- Jedes `<FITSKeyword name value comment>` im Bild → `HeaderCard` mit Quelle `Fits`. Der Wert wird wie im FITS-Leser typisiert (`'Text'`,
  Ganzzahl, Gleitkomma, `T`/`F`); `COMMENT` und `HISTORY` tragen ihren Text als `Value::Text` ohne Kommentar.
- Jedes `<Property id type value>` → `HeaderCard` mit Quelle `XisfProperty`, Schlüssel = `id` (z. B. `Instrument:Camera:Name`), Wert nach `type`:
  `Boolean` → `Bool`, `Int8`…`UInt32` → `Int`, `UInt64` → `Int` (oder Text, wenn zu groß), `Float32/64` → `Float`, `String` und `TimePoint` →
  `Text` (der Text steht im Attribut `value` oder als Elementinhalt). Komplexe Werte, Vektoren und Matrizen erscheinen als `(n values)`.
- Eigenschaften direkt unter `<Metadata>` (Datei-Ebene, z. B. `XISF:CreationTime`) stehen **bei jedem Bild** hinter dessen eigenen Karten.
  Thumbnails und ICC-Profile bleiben unberücksichtigt.

### Bayer-Muster

`<ColorFilterArray pattern="RGGB" width="2" height="2"/>` eines einkanaligen Bildes → `Image.cfa`. Nur 2×2-Muster `RGGB`, `BGGR`, `GRBG`, `GBRG`;
alles andere (größere Muster, `0`/`X`-Einträge, Farbbilder) ergibt `None`. Da XISF von oben nach unten speichert und keinen Offset kennt, gilt das
Muster ohne Umrechnung für angezeigte Zeile 0 / Spalte 0. Fehlt das Element ganz (Siril schreibt nur FITS-Schlüsselwörter), gilt `BAYERPAT` (`RGGB`, `BGGR`, `GRBG`, `GBRG`) samt `XBAYROFF`/`YBAYROFF` wie
bei FITS, aber **ohne** Zeilenumkehr (kein `ROWORDER`-Handling, XISF ist von oben nach unten). Ist ein `ColorFilterArray`-Element vorhanden, gewinnt es,
auch wenn es kein 2×2-Bayer-Muster ist (dann `None`).

### Nicht unterstützt und Robustheit

- **Verteilte XISF** (`location="path(…)"` oder `url(…)`, Header-Datei `.xish`) → `Unsupported`: „Distributed XISF files (separate header and data) are
  not supported.“
- Alle Positionen und Größen werden gegen die Dateilänge geprüft, **bevor** Speicher reserviert wird (Anhang zu klein oder hinter dem Dateiende,
  Datenblock kleiner als die Geometrie). Die angegebene unkomprimierte Größe muss zur Geometrie passen. Ein Bild darf höchstens 2²⁹ Samples
  (Breite × Höhe × Kanäle) haben, sonst `Malformed` („too large“); das fängt auch Geometrien, deren Produkt überläuft.
- **Zip-Bombs:** Vor dem Entpacken wird geprüft, ob die angegebene Größe überhaupt aus den komprimierten Bytes entstehen kann — Höchstverhältnis
  `zlib` 1032 : 1, `lz4`/`lz4hc` 255 : 1, `zstd` 32768 : 1 (4-Byte-RLE-Block für 128 KiB) — und erst dann der Ausgabepuffer einmal in der angegebenen
  Größe reserviert (`try_reserve_exact`). Die Decoder lesen nie mehr als diese Größe (`zlib`/`zstd` brechen bei „Größe + 1“ ab,
  LZ4 schreibt in einen Puffer genau dieser Größe); `ruzstd` begrenzt das Fenster auf 128 MiB. Die angegebene Größe ist damit durch die
  komprimierten Bytes und durch die 2²⁹-Sample-Grenze (≈ 537 Mio. Samples, also z. B. 151 MP Mono oder ca. 170 MP RGB; höchstens 4 GiB bei Float64) begrenzt. Alle großen
  Puffer (Entpackziel, Zurückmischen, `f32`-Ebenen) werden mit `try_reserve_exact` angelegt; schlägt das fehl, meldet `read_image`
  `Unsupported("This image is too large to open (… samples).")` statt abzustürzen. Bytes hinter dem letzten zstd-Frame (Padding) werden ignoriert,
  sobald die angegebene Größe erreicht ist. Gibt es `subblocks`, müssen deren komprimierte Größen in den vorhandenen Daten Platz haben. Kaputte Daten, falsche Größen, ungültiges base64/hex, ungültiges XML,
  mehrere Wurzelelemente, fehlende Wurzel `<xisf>` oder keine Bilder → `Malformed`.
- Wird die Datei zwischen `open` und `read_image` verändert (andere Geometrie), meldet `read_image` einen Fehler.
- Speicher beim Lesen: ein entpackter Block (z. B. 156 MB für 6248 × 4176 × 3 mit 16 Bit), bei Shuffling kurz eine zweite Kopie, dazu die `f32`-Ebenen.
