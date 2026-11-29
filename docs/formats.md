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
