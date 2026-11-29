# Rendern des sichtbaren Ausschnitts

Wie Siderea Show aus einem Bild die 8-bit-RGBA-Pixel für genau den sichtbaren Ausschnitt macht. Der Code steht in
`crates/core/src/render.rs`; die Normierung und die Stretch-Tabellen kommen unverändert aus `stats.rs` und `stretch.rs`
(siehe `docs/stretch.md`) und werden hier nicht noch einmal gerechnet.

## Pyramide

`Pyramid::new(Arc<Image>)` hält **Ebene 0 = das Bild selbst** (per `Arc` geteilt, nie kopiert) und baut darüber gröbere Ebenen: jede
halbiert Breite und Höhe (aufgerundet) per **2×2-Boxmittel**, bis die lange Kante höchstens 256 Pixel (`PYRAMID_MIN_EDGE`) hat.

- **Ungerade Maße:** ein Block am rechten oder unteren Rand mittelt nur die Pixel, die es gibt (301 × 3 → 151 × 2, die letzte Zeile ist
  die dritte allein). Nicht endliche Werte (NaN, ±∞) zählen nicht mit; ein Block ohne endlichen Wert ergibt NaN.
- **Speicher:** die gröberen Ebenen summieren sich auf ein Drittel von Ebene 0 (1/4 + 1/16 + …); `Pyramid::bytes()` ist höchstens das
  1,5-Fache von `Pyramid::base_bytes()` (Test `pyramid_memory_is_bounded`). 26 MP Mono: 104 MB Ebene 0 + 35 MB Pyramide.
  Ein 60-MP-RGB-Float-Bild belegt als Ebene 0 720 MB und bekommt 240 MB dazu, nicht mehr.
- **Parallel:** Zeilen jeder Ebene über rayon; jede Ebene wird aus der vorigen gebaut.
- Ein inkonsistentes Bild (keine oder zwei Ebenen, Länge ≠ Breite · Höhe, Größe 0) bekommt keine gröberen Ebenen; jedes Rendern
  liefert dann `RenderError::InvalidImage`. Der `Normaliser` (Anzeigebereich) wird einmal im Konstruktor berechnet, weil er bei
  Gleitkomma-Bildern jedes Pixel anfasst und bei jedem Zoomen zu teuer wäre.

Abweichung vom Vertrag: Der Konstruktor nimmt `Arc<Image>` statt `&Image`, sonst wäre Ebene 0 eine Kopie des Bildes.

## Ausschnitt: `ViewRequest`

| Feld | Bedeutung |
|---|---|
| `x0`, `y0` | Bildkoordinate (Ebene-0-Pixel, `f64`), die am linken oberen Ausgabepixel liegt |
| `scale` | Ausgabepixel je Bildpixel (1,0 = 100 %, 0,25 = 25 %) |
| `out_w`, `out_h` | Größe der Ausgabe in Gerätepixeln |
| `channel` | `ChannelView` |

Das Ausgabepixel `(i, j)` tastet den Bildpunkt `(x0 + (i + 0,5) / scale, y0 + (j + 0,5) / scale)` ab. Liegt der Punkt außerhalb
`[0, Breite) × [0, Höhe)`, ist das Pixel **transparent** (`0, 0, 0, 0`) und das Frontend zeigt die Leinwandfarbe; alles im Bild ist
deckend (Alpha 255). `pixel_at` mit denselben Koordinaten trifft genau das Bildpixel, das dort gezeichnet wurde (Test
`pixel_at_agrees_with_the_rendered_pixel`).

## Abtastung

| `scale` | Verfahren |
|---|---|
| ≥ 1 | **Nearest Neighbour** auf Ebene 0: das Bildpixel, das den Punkt enthält |
| < 1 | Ebene `L` = größtes `L` mit `2^L ≤ 1 / scale` (die **gröbste Ebene, die nicht gröber ist als nötig**, höchstens die letzte vorhandene); darauf **bilinear** zwischen den Pixelmitten |

Ein Ausgabepixel deckt auf Ebene `L` dann zwischen einem und zwei Ebenen-Pixeln ab; die bilineare Abtastung mittelt diese, statt eines
herauszugreifen und die anderen zu überspringen. Beispiele: 50 % → Ebene 1 genau, jedes Ausgabepixel ist das Mittel eines
2×2-Blocks; **30 % → Ebene 1** (1/0,3 = 3,3 ≥ 2), Schrittweite 1,67 Ebenen-Pixel; 25 % → Ebene 2 genau; 70 % → Ebene 0,
Schrittweite 1,43 Pixel. Nicht endliche Nachbarn werden aus dem Mittel gelassen (das Pixel ist nur NaN, wenn alle vier es sind).

Das ist ein Dreiecksfilter über höchstens zwei Ebenen-Pixel, kein vollständiger Boxfilter über die Fußspur. Das reicht für die
Ansicht: ein Streifenmuster aus abwechselnd 0 und 200 ergibt bei 50 %, 30 %, 25 % und 10 % überall 100 ± 2 (Test
`reduced_scales_do_not_alias`). Nur zwischen 50 % und 100 % bleibt ein Rest Aliasing bei einzelnen Pixel-Streifen, weil dort Ebene 0
mit zwei Nachbarn gemittelt wird, die Fußspur aber nur 1 bis 2 Pixel breit ist.

Ist `scale` kleiner als `1 / 2^(letzte Ebene)` (unter etwa 3 % bei 26 MP), deckt ein Ausgabepixel mehr als zwei Pixel der letzten Ebene
ab; das ist die Grenze der Pyramide und für eine Ansicht ohne Belang.

## Kanalansichten

Der Stretch läuft **je Ebene** mit der `StretchLut` dieses Kanals (bei entkoppelten Parametern also mit den Werten dieses Kanals).

| Ansicht | Farbbild | Mono-Bild |
|---|---|---|
| `Rgb` | R, G, B je mit eigener Tabelle | der eine Kanal als Grau |
| `Red`, `Green`, `Blue` | dieser Kanal als Grau | wie `Rgb` |
| `Luminance` | Mittelwert der **drei gestreckten** Kanäle (8-bit, `(R + G + B + 1) / 3`), als Grau | wie `Rgb` |

Die Luminanz ist damit dasselbe wie die Luminanz von `histogram_display`: das, was die Anzeige tatsächlich zeigt.

## Funktionen

```rust
Pyramid::new(Arc<Image>) -> Pyramid
render_rgba(&Pyramid, &ViewRequest, &StretchParams) -> Result<Vec<u8>, RenderError>
render_rgba_with(&Pyramid, &ViewRequest, &[StretchLut]) -> Result<Vec<u8>, RenderError>
build_luts(&Pyramid, &StretchParams) -> Vec<StretchLut>      // eine je Ebene des Bildes (1 oder 3)
pixel_at(&Image, x: f64, y: f64) -> Option<PixelValue>
Pyramid::pixel_at(&self, x, y) -> Option<PixelValue>         // mit dem gespeicherten Normaliser
```

`render_rgba` baut die Tabellen bei jedem Aufruf (parallel, unter 2 ms); wer häufig mit unveränderten Stretch-Parametern rendert
(Zoomen, Verschieben), baut sie einmal mit `build_luts` und ruft `render_rgba_with`. Die Ausgabe hat `out_w · out_h · 4` Bytes,
zeilenweise, oberste Zeile zuerst; die Zeilen werden parallel über rayon gefüllt.

**Fehler** (`RenderError`, Meldungen englisch):

| Fall | Fehler |
|---|---|
| `scale` ≤ 0, NaN oder ∞ | `InvalidScale` |
| `x0` oder `y0` nicht endlich | `InvalidOrigin` |
| `out_w · out_h` > 64 000 000 (`MAX_OUTPUT_PIXELS`, 256 MB RGBA); geprüft **vor** jeder Allokation | `TooLarge` |
| Bild ohne brauchbare Pixeldaten (siehe Pyramide) | `InvalidImage` |
| weniger Tabellen als Ebenen (`render_rgba_with`) | `MissingLut` |

`out_w = 0` oder `out_h = 0` ist kein Fehler und liefert einen leeren Vektor. NaN im Bild wird schwarz und deckend gezeichnet.

## Pixelwert-Abfrage

`pixel_at(&Image, x, y)` liefert für die Bildkoordinate das **enthaltene** Pixel (`floor`, Ebene 0, nie die Pyramide) als `PixelValue`:
`x`, `y` (Pixelindex), `raw` (physikalische Werte je Kanal — bei 16-bit-FITS mit BZERO 32768 also die Kamera-ADU, nie eine negative
Zahl) und `norm` (0…1 vom Anzeigebereich, ohne Stretch). Außerhalb des Bildes, bei NaN/∞ oder bei zu kurzer Ebene: `None`. Nicht
endliche Messwerte bleiben in `raw` und `norm` NaN. Bei Gleitkomma-Bildern liest `pixel_at(&Image, …)` den Anzeigebereich aus allen
Pixeln; für die Maus-Abfrage deshalb `Pyramid::pixel_at` nehmen (oder `pixel_at_with` mit einem fertigen `Normaliser`).

## Messung (Release)

`cargo test --release -p show-core -- --ignored --nocapture first_picture`: synthetisches 6248 × 4176 U16-Mono-Bild (26,1 MP, Rauschen
plus leichter Gradient), Apple M4 Pro (12 Kerne), drei Läufe nacheinander. Kriterium der Abnahme: gesamt < 1 s; der
Test schlägt in Release sonst fehl.

| Schritt | Messung (ms) |
|---|---|
| `Pyramid::new` (6 Ebenen) | 4,9 – 6,1 |
| `channel_stats` | 6,2 – 6,8 |
| `auto_stf` | < 0,02 |
| erstes Fit-Bild 2560 × 1440 (`render_rgba`, inkl. Tabellen) | 2,2 – 2,6 |
| **Summe** | **13,5 – 15,1** |
| danach ein Rendern bei 100 % (2560 × 1440, `render_rgba_with`, Tabellen fertig) | 1,7 |

Nicht enthalten: das Lesen der Datei (Aufgabe von `show-io`, SIDSHOW-3) und das Kopieren der RGBA-Bytes ins Frontend (SIDSHOW-11).
Das Budget von einer Sekunde bleibt damit fast vollständig für Lesen und Übertragung. Der Test mit Mono-U16 deckt den teuersten
Kerndurchlauf für die gemessene Größe ab; Farbbilder rendern dreimal so viele Werte je Pixel, Gleitkomma-Bilder brauchen zusätzlich
einen Durchlauf für den Anzeigebereich im Konstruktor.
