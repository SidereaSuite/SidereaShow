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

Eigener Leser in reinem Rust (`crates/io/src/fits/`). Er liest unkomprimierte und **kachelkomprimierte** Bilder (`.fz`, siehe
[FITS kachelkomprimiert](#fits-kachelkomprimiert)).

### Aufbau

- `open` geht alle HDUs durch (Header lesen, Daten überspringen) und liefert je HDU `kind`, `name`, `info` und alle Header-Karten in
  Dateireihenfolge. Pixel werden erst von `read_image` gelesen, und zwar Ebene für Ebene mit einem einzigen Lesezugriff.
- **HDU-Arten:** primäre HDU und `XTENSION = 'IMAGE'` mit Daten → `Image`; `BINTABLE` mit `ZIMAGE = T` → `Image` (komprimiert);
  sonst `BINTABLE`/`TABLE` → `Table { rows }` (nur Info, nicht anzeigbar); alles ohne Pixel (NAXIS 0, unbekannte Extension) → `Empty`.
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

Die Dateilänge allein schützt nicht vor dem Speicher: eine Sparse-Datei oder ein Netzlaufwerk kann jede Länge melden. Deshalb gilt auch hier die Grenze aller Leser (`MAX_SAMPLES`, 2^29 Samples, gezählt über alle Ebenen, die gelesen werden: ein RGB-Bild zählt dreimal), geprüft in `read_image` vor dem Reservieren, und die Puffer werden fallibel angelegt (`show_core::alloc`): ein Bild, das nicht passt, ist ein `Malformed` mit „The image is too large to open (W x H pixels).“, kein Abbruch der App. Das Farbbild des Debayer (drei Ebenen) zählt gegen dieselbe Grenze; ein Mosaik, dessen Farbbild darüber läge oder nicht in den Speicher passt, bleibt ein Mosaik (`DebayerError`, `DebayerInfo.failed`).

## FITS kachelkomprimiert

Ein kachelkomprimiertes Bild (von `fpack`, auch `.fits.fz`) steckt in einer `BINTABLE`-HDU mit `ZIMAGE = T`. Show zeigt diese HDU wie ein
normales Bild: `kind = Image`, Größe und Typ aus `ZNAXISn`/`ZBITPIX`, `ImageInfo.compression` nennt das Verfahren (`RICE_1`, `GZIP_1`, …).
Üblich ist eine leere primäre HDU und das Bild in HDU 1. Der Leser steht in `crates/io/src/fits/compressed.rs`; ein `BINTABLE` ohne
`ZIMAGE` bleibt eine Tabelle.

### Verfahren

| `ZCMPTYPE` | Stand | Anmerkung |
|---|---|---|
| `RICE_1` (auch `RICE_ONE`) | gelesen | Eigener Decoder nach der Kachel-Konvention; `BLOCKSIZE` (Standard 32, höchstens 256) und `BYTEPIX` (1, 2, 4; Standard 4) aus `ZNAMEn`/`ZVALn`; für 64-Bit-Ganzzahlen nicht definiert → `Unsupported` |
| `GZIP_1` | gelesen | gzip je Kachel, Werte big-endian (`flate2`, reines Rust) |
| `GZIP_2` | gelesen | wie `GZIP_1`, die Bytes sind vor dem Packen nach Bytestelle sortiert (erst alle höchsten Bytes, dann die nächsten …) |
| `NOCOMPRESS` | gelesen | Rohwerte in `COMPRESSED_DATA` |
| `HCOMPRESS_1`, `PLIO_1`, alles andere | `Unsupported` | `open` klappt und zeigt den Header; `read_image` meldet „This FITS file uses HCOMPRESS_1 compression, which Siderea Show cannot read yet.“ (Name eingesetzt) |

Ganzzahl- und Gleitkommabilder (`ZBITPIX` 8, 16, 32, 64, −32, −64) werden gelesen, ebenso Würfel (RGB als 3 Ebenen) — die Ebenenwahl und die
Zeilenreihenfolge entsprechen dem unkomprimierten Leser (Zeile 0 = oberste Zeile, `ROWORDER`, `BAYERPAT` aus dem Header). `BZERO`/`BSCALE`
der HDU gelten für das Bild, `U16`/`U32` werden wie bei unkomprimierten Dateien erkannt.

### Kacheln und Tabelle

- Kachelgröße aus `ZTILEn`; fehlt sie, ist eine Kachel eine Bildzeile (`ZTILE1 = ZNAXIS1`, sonst 1). Zu große Werte werden auf das Bild
  begrenzt. Kacheln laufen in Tabellenzeilen x-schnell, dann y, dann Ebene; die Tabelle braucht mindestens so viele Zeilen wie Kacheln.
- Die Pixel einer Kachel stehen im Heap hinter der Tabelle (`THEAP`, sonst direkt hinter den Zeilen). `COMPRESSED_DATA` ist ein Array
  variabler Länge (`P`-Deskriptor: zwei vorzeichenlose 32-Bit-Werte, `Q`: zwei 64-Bit-Werte, negativ ist `Malformed`; Anzahl und Offset). Ist es leer, gelten `GZIP_COMPRESSED_DATA` (gzip der Originalwerte) und
  danach `UNCOMPRESSED_DATA` (Originalwerte) derselben Zeile.
- Je Kachel liest Show nur die benötigten Bytes aus der Datei; Kacheln werden parallel entpackt und in die Ebenen kopiert. Ein 26-MP-Bild
  mit Rice entpackt auf einem Apple-Silicon-Mac in etwa 40 ms (Release-Build; der Zeittest `crates/io/tests/compressed.rs` verlangt höchstens 500 ms).

### Gleitkomma: Quantisierung

Gleitkommabilder werden meist als skalierte Ganzzahlen gespeichert (`fpack -q`). Die Werte je Kachel `i` ergeben sich nach FITS-Standard 4.0,
Abschnitt 10.2 zu `f = (i − r + 0,5) · ZSCALE + ZZERO`; `ZSCALE`/`ZZERO` stehen je Kachel in gleichnamigen Spalten (sonst als Schlüsselwort).

| `ZQUANTIZ` | Rückrechnung |
|---|---|
| `NO_DITHER` | `f = i · ZSCALE + ZZERO` |
| `SUBTRACTIVE_DITHER_1` | mit Zufallswert `r`, siehe unten |
| `SUBTRACTIVE_DITHER_2` | wie 1; `i = −2147483646` steht für genau `0,0` |
| `NONE`, oder kein `ZSCALE` (weder Spalte noch Schlüsselwort) | keine Quantisierung: Rohwerte (gzip, `NOCOMPRESS`); Rice ohne `ZSCALE` bei Gleitkomma ist `Malformed` |

**Zufallsfolge:** 10 000 Werte eines Park-Miller-Generators (`a = 16807`, `m = 2^31 − 1`, Startwert 1, jeweils `Zustand / m`, als `f32`
gespeichert wie in cfitsio). Der Zustand nach 10 000 Schritten ist 1043618065 (Prüfwert). Start einer Kachel mit der 0-basierten
Kachelnummer `k`: `s = (k + ZDITHER0 − 1) mod 10000`, erster Index `⌊r[s] · 500⌋`; je Pixel (auch bei Nullen und Leerwerten) einen Index weiter,
nach dem letzten Wert `s + 1` (mit Umbruch) und neuer Startindex `⌊r[s] · 500⌋`. `ZDITHER0` fehlt: 1; erlaubt ist 1…10000, alles andere ist `Malformed` — geprüft wird das aber nur bei Bildern mit Dither (Gleitkomma mit `SUBTRACTIVE_DITHER_1/2`), ein Platzhalter in anderen Dateien wird ignoriert.

`ZBLANK` (Spalte, sonst Schlüsselwort, sonst `BLANK`) markiert Leerwerte der Ganzzahlen; sie werden zu `NaN`. Danach wirken `BZERO` und `BSCALE`.

### Header

Angezeigt wird der **Bild-Header**: `XTENSION` (aus `ZTENSION`, sonst `IMAGE`; bei `ZSIMPLE` stattdessen `SIMPLE`), `BITPIX` (= `ZBITPIX`), `NAXIS`,
`NAXISn` (= `ZNAXISn`), `PCOUNT`/`GCOUNT` (aus `ZPCOUNT`/`ZGCOUNT`, sonst 0/1) und `EXTEND` (aus `ZEXTEND`), danach alle übrigen Karten der
Tabelle in Dateireihenfolge (`EXTNAME`, `BZERO`, `EXPTIME`, `HISTORY`, …). Als **eigene Gruppe am Ende** (`CardSource::FitsCompression`)
bleiben die Z-Schlüssel (`ZIMAGE`, `ZCMPTYPE`, `ZBITPIX`, `ZNAXISn`, `ZTILEn`, `ZNAMEn`, `ZVALn`, `ZQUANTIZ`, `ZDITHER0`, …) und die Tabellenkarten
(`TFIELDS`, `TTYPEn`, `TFORMn`, `THEAP`, …) erhalten. `CHECKSUM`/`DATASUM` der Tabelle gehören ebenfalls in diese Gruppe; die Prüfsummen des
Bildes (`ZHECKSUM`/`ZDATASUM`) erscheinen im Bild-Header als `CHECKSUM`/`DATASUM`. Die Tabellen-Struktur (`BITPIX = 8`, `NAXIS1/2 = Zeilenlänge/Zeilen`, `PCOUNT` des Heaps)
wird nicht gezeigt.

### Robustheit

Zusätzlich zu den Regeln des unkomprimierten Lesers (Abschnitt „Robustheit“ oben):

- Ein Bild, das mehr Pixel verspricht, als die Datei fassen kann (mehr als 1100 Pixel je Byte von Tabelle und Heap — gzip schafft höchstens
  etwa 1032:1, Rice mit Blockgröße ≤ 256 weniger), oder mehr als 2^29 Pixel (eine Grenze für alle Leser: `MAX_SAMPLES` in `crates/io/src/lib.rs`), wird schon in `open` als `Malformed`
  abgelehnt, ehe Speicher reserviert wird. Gleiches gilt für Tabellen, deren Spalten breiter
  als die Zeile sind, für zu wenige Zeilen, ein `THEAP` hinter dem Datenende und unsinnige Rice-Parameter.
- Jeder Heap-Zugriff wird gegen den Heap geprüft (Anzahl und Offset, 32- und 64-Bit, auch negativ oder überlaufend). Ein gzip-Strom darf
  nicht mehr Bytes liefern als die Kachel groß ist; die Reservierung ist an die Länge des gepackten Stroms gebunden, nicht an die Kachelgröße.
  Ein zu kurzer Rice-Strom, falsche Längen und kaputte gzip-Daten sind `Malformed` mit Kachelnummer. Außerdem darf ein Deskriptor nicht länger sein
  als jede gültige Kachel dieser Pixelzahl (Rice: höchstens doppelt so viele Bytes wie roh; gzip: roh plus Deckelung; roh: genau), sonst könnten viele
  Kacheln auf denselben großen Heap-Bereich zeigen und das Laden blockieren.
- Alle großen Puffer (Ebenen, entpackte Kacheln, gzip- und Rice-Ausgabe) werden fallibel reserviert; scheitert das, meldet der Leser
  `Unsupported` („This image is too large to open (… samples).“) statt abzubrechen. Eine Rice- oder gzip-Kachel reserviert nie mehr, als ihr
  gepackter Strom füllen kann.
- Ein unbekanntes `ZQUANTIZ` ist `Unsupported`; `ZDITHER0` außerhalb 1…10000 ist `Malformed` (kein Überlauf bei der Startberechnung).
- Getestet wird mit selbst geschriebenen Encodern (Rice, gzip, Quantisierung mit Dither) gegen das unkomprimierte Bild — Ganzzahlen bitgenau,
  quantisierte Gleitkommazahlen innerhalb eines halben Quantisierungsschritts — und, wenn `fpack`/`funpack` installiert sind, gegen deren Ausgabe
  (Gleitkomma bitgenau gleich der von `funpack`). Weil die CI diese Werkzeuge nicht installiert, liegen sechs kleine, von `fpack` erzeugte Dateien
  (Nutzdaten, Skalen, Dither-Startwerte) samt `funpack`-Ausgabe als Konstanten in `crates/io/tests/fz_encode/cfitsio_fixtures.rs`; sie decken Rice u16
  mit `BZERO`, GZIP_2 i32, Dither 1 und 2, Leerwerte und `NO_DITHER` ab und laufen überall. Ein kleiner Fuzz-Test dreht Bytes in Header, Tabelle und Heap und verlangt Fehler statt Panic.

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
  komprimierten Bytes und durch die 2²⁹-Sample-Grenze (≈ 537 Mio. Samples, also z. B. 537 MP Mono oder ca. 179 MP RGB; höchstens 4 GiB bei Float64) begrenzt. Alle großen
  Puffer (Entpackziel, Zurückmischen, `f32`-Ebenen) werden mit `try_reserve_exact` angelegt; schlägt das fehl, meldet `read_image`
  `Unsupported("This image is too large to open (… samples).")` statt abzustürzen. Bytes hinter dem letzten zstd-Frame (Padding) werden ignoriert,
  sobald die angegebene Größe erreicht ist. Gibt es `subblocks`, müssen deren komprimierte Größen in den vorhandenen Daten Platz haben. Kaputte Daten, falsche Größen, ungültiges base64/hex, ungültiges XML,
  mehrere Wurzelelemente, fehlende Wurzel `<xisf>` oder keine Bilder → `Malformed`.
- Wird die Datei zwischen `open` und `read_image` verändert (andere Geometrie), meldet `read_image` einen Fehler.
- Speicher beim Lesen: ein entpackter Block (z. B. 156 MB für 6248 × 4176 × 3 mit 16 Bit), bei Shuffling kurz eine zweite Kopie, dazu die `f32`-Ebenen.

## TIFF, PNG, JPEG

Eigener Leser `crates/io/src/raster.rs`. PNG und JPEG decodiert der `image`-Crate (nur die Features `png` und `jpeg`), TIFF der `tiff`-Crate
direkt: der `image`-Wrapper kann keine 32-Bit-Graustufen (Ganzzahl oder Float) zurückgeben. Beide sind reines Rust und GPL-kompatibel
(`cargo deny check` bleibt grün).

### Aufbau

- Jede Datei hat **eine** HDU namens `Image`, `kind = Image`. `ImageInfo.depth` ist 1 (Graustufen) oder 3 (RGB); ein Alphakanal wird verworfen,
  eine PNG-Palette zu RGB aufgelöst. `read_image(…, Some(i))` liefert wie bei FITS einen Kanal eines RGB-Bilds als Mono-Bild.
- Die Pixelwerte sind die **gespeicherten Werte**: 8 Bit = 0…255, 16 Bit = 0…65535, Float unverändert; `RawScale` hat `bzero = 0`, `bscale = 1`.
  Damit zeigt die Statusleiste die Datei-Werte.
- Zeile 0 ist die obere Bildzeile (so speichern alle drei Formate). Ein `Orientation`-Tag (TIFF/Exif) wird **nicht** angewendet (Handy-JPEGs mit Orientation 6/8 erscheinen daher gedreht; offen als Folgeaufgabe).
- Mehrseitige TIFFs: nur das erste Bild.
- `open` liest nur Köpfe (bei JPEG wird die Datei dafür einmal eingelesen), `read_image` decodiert; die Köpfe werden dabei nicht noch einmal ausgewertet, nur die Größenprüfungen laufen erneut.

### Datentypen

| Datei | `SampleKind` | `nonlinear` |
|---|---|---|
| PNG/JPEG 8 Bit (auch 1/2/4-Bit-PNG und Palette, auf 8 Bit entpackt) | `U8` | **ja** |
| TIFF 8 Bit | `U8` | **ja** |
| PNG/TIFF 16 Bit ohne Vorzeichen | `U16` | nein |
| TIFF 16 Bit mit Vorzeichen, 32 Bit ohne / mit Vorzeichen, 64 Bit mit Vorzeichen | `I16`, `U32`, `I32`, `I64` | nein |
| TIFF Float 16 Bit (wird zu `F32` umgerechnet), Float 32 Bit, Float 64 Bit | `F32`, `F32`, `F64` | nein |

8-Bit-Dateien sind meist fertige, bereits gestreckte Exporte, daher `nonlinear = true` (Standard-Streckung: Linear, siehe `docs/stretch.md`).
16-Bit- und Float-TIFFs können lineare Stacks sein; sie bleiben `nonlinear = false`, die Standard-Heuristik in `show-core` entscheidet
anhand der Werte (u. a. bei hellen Floats). Die Ebenen sind `f32`: 32-Bit-Ganzzahlen (`U32`, `I32`, `I64`) werden ab 2²⁴ gerundet, die Statusleiste zeigt dann den gerundeten Wert.

### Header-Karten

Quelle `File`: `Format`, `Width`, `Height`, `Bit depth` (Bits je Kanal), `Color type` (`Grayscale`, `RGB`, `Palette`, jeweils ggf. `+ alpha`),
`Compression` (TIFF: `None`, `LZW`, `Deflate`, `PackBits`, …; PNG: `Deflate`; JPEG: `JPEG (DCT)`), bei TIFF zusätzlich `Sample format`
(`Unsigned integer`, `Signed integer`, `Floating point`), sowie `Software` (TIFF-Tag, PNG-`tEXt`-Chunk; `iTXt`/`zTXt` und Chunks nach den Pixeldaten werden nicht gelesen).
Quelle `Exif`: `Make`, `Model`, `DateTimeOriginal`, `ExposureTime` (Sekunden, `Float`), `ISO`, bei JPEG und bei PNG ohne `tEXt` auch `Software`.
Exif liest bei TIFF der `tiff`-Crate (IFD 0 und Exif-Unter-IFD), bei JPEG und PNG (`eXIf`-Chunk) ein kleiner eigener Leser für den
TIFF-Aufbau des Exif-Blocks (ohne Exif-Crate; alle Zugriffe auf Grenzen geprüft). Fehlende oder kaputte Felder werden still ausgelassen, nie
ein Fehler. `ImageInfo.compression` ist bei TIFF der Name des Verfahrens (`None` für unkomprimiert), bei PNG und JPEG immer `None`.

### Nicht unterstützt und Robustheit

- **TIFF:** Palette (der `tiff`-Crate kann sie nicht), CMYK, YCbCr, Lab, Bilevel/1–7 Bit, 8 Bit mit Vorzeichen, 64 Bit ohne Vorzeichen und
  Mehrkanal-Dateien (mehr als RGB + Alpha) → `Unsupported` mit lesbarer Meldung. Getestet sind Little- und Big-Endian, BigTIFF, getrennte
  Ebenen (`PlanarConfiguration 2`), `WhiteIsZero` sowie Unkomprimiert, LZW, Deflate und PackBits.
- **PNG:** 8 und 16 Bit, Graustufen, Alpha, Palette. **JPEG:** Graustufen und RGB (YCbCr). Andere Bilddateien mit falscher Endung (z. B. ein GIF
  namens `.png`) → `Unsupported` mit Hinweis auf das erkannte Format; Dateien ohne den passenden Magic-Wert und leere Dateien → `Malformed`.
- Größenprüfung **vor** dem Decodieren: höchstens 2²⁹ Samples (Breite × Höhe × Kanäle; dieselbe Grenze wie bei XISF), sonst `Malformed`
  („too large“). Bei unkomprimiertem TIFF muss die Datei mindestens so groß sein, wie die Geometrie verlangt. Die Decoder bekommen ein
  Allokationslimit von 4 GiB. Der Rohpuffer des Decoders und jede `f32`-Ebene werden mit `try_reserve_exact` angelegt; scheitert das (zu wenig
  Speicher), kommt `Unsupported`: „This image is too large to open (… samples).“ statt eines Abbruchs durch den Allokator.
- Abgeschnittene Dateien sind ein Fehler: PNG und TIFF melden das Dateiende beim Decodieren; bei JPEG läuft der Leser die Marker-Segmente
  nach ihren Längen ab (auch durch die Scans) und verlangt eine Endemarke (`FF D9`), weil der Decoder sonst ein halbes Bild grau ergänzt.
  Ein `FF D9` in einem eingebetteten Exif-Vorschaubild zählt nicht; Daten hinter der Endemarke (Motion-Photo-Video, Anhänge) sind erlaubt.
  Eine JPEG-Datei darf höchstens 1 GiB groß sein (sie wird komplett eingelesen).
- Wird die Datei zwischen `open` und `read_image` verändert (andere Geometrie), meldet `read_image` einen Fehler.
- Speicher beim Lesen: das decodierte Rohbild (z. B. 157 MB für 6248 × 4176 × 3 mit 16 Bit) plus die `f32`-Ebenen; bei JPEG kurz zusätzlich
  der Dateipuffer. Das Release-Profil bricht bei
  einem Panic ab, es gibt also kein `catch_unwind`; die Decoder sind auf kaputte Eingaben ausgelegt, ein Fuzz-Lauf steht aus.
- Messung (Apple Silicon, Dev-Profil mit `opt-level 3`): 6248 × 4176, 16 Bit Graustufen, TIFF unkomprimiert 14 ms, LZW 206 ms bis zum `Image`.
