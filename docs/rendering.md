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
| < 1 | Ebene `L` = größtes `L` mit `2^L ≤ 1 / scale` (die **gröbste Ebene, die nicht gröber ist als nötig**, höchstens die letzte vorhandene); darauf **flächengewichtetes Boxmittel** über die Fußspur des Ausgabepixels |

Die Fußspur eines Ausgabepixels ist `[p − 0,5 / scale, p + 0,5 / scale]` je Achse (`p` der abgetastete Bildpunkt, auf das Bild
begrenzt). Auf Ebene `L` ist sie zwischen einem und zwei Ebenen-Pixeln breit, trifft also höchstens drei davon; jedes Ebenen-Pixel
zählt mit der **Länge seiner Überlappung** mit der Fußspur (ein Ebenen-Pixel deckt `2^L` Bildpixel ab, das letzte bei ungeraden Maßen
weniger). Die Gewichte summieren sich zu 1 und sind je Achse getrennt vorberechnet; die Kosten je Ausgabepixel sind höchstens 3 × 3
Lesezugriffe. Dadurch wird **kein Bildpixel übersprungen**, egal in welcher Phase (`x0`) die Ansicht liegt.

Beispiele: 50 % → Ebene 1, die Fußspur deckt genau ein Ebenen-Pixel, jedes Ausgabepixel ist das Mittel eines 2×2-Blocks; 30 % →
Ebene 1, Fußspur 1,67 Ebenen-Pixel; 25 % → Ebene 2 genau; 70 % → Ebene 0, Fußspur 1,43 Bildpixel (Gewichte z. B. 1 : 0,43).
Nicht endliche Pixel (NaN, ±∞) werden aus dem Mittel gelassen und die übrigen Gewichte neu normiert (das Ausgabepixel ist nur NaN,
wenn kein Pixel der Fußspur endlich ist).

Ein Boxmittel über 1,43 Pixel glättet ein Pixel-Streifenmuster nicht vollständig: Abwechselnd 0 und 200 ergibt bei 70 % je nach Phase
60 bis 140 (statt 100), nie die vollen 0/200 und nie ein übersprungener Streifen. Knapp über 50 % (Fußspur knapp unter 2 Pixel) liegt
das Ergebnis in jeder Phase bei 100 ± 2, ebenso bei 50 %, 30 %, 25 % und 10 % (Tests `scales_between_half_and_full_do_not_skip_pixels`,
`a_scale_just_above_half_is_flat_in_every_phase`, `reduced_scales_do_not_alias`).

**Grenzen:**

- Ist `scale` kleiner als `1 / 2^(letzte Ebene)` (unter etwa 3 % bei 26 MP), deckt ein Ausgabepixel mehr als zwei Pixel der letzten
  Ebene ab; es werden dann entsprechend mehr Ebenen-Pixel gemittelt, die Kosten bleiben durch die Ebenengröße begrenzt.
- Am rechten und unteren Rand eines Bildes mit ungeraden Maßen mittelt `halve` die Pixel der **vorigen** Ebene gleich gewichtet
  (Mittel von Mitteln); bei Ebene ≥ 2 weicht der äußerste Ebenen-Pixel deshalb leicht vom echten Boxmittel ab. Betroffen sind höchstens
  `2^L` Bildpixel am Rand; sichtbar ist das nicht.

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
| `out_w · out_h` > 64 000 000 (`MAX_OUTPUT_PIXELS`, 256 MB RGBA) oder `out_w`/`out_h` > 32 768 (`MAX_OUTPUT_EDGE`, begrenzt die Achsentabellen); geprüft **vor** jeder Allokation | `TooLarge` |
| Bild ohne brauchbare Pixeldaten (siehe Pyramide) | `InvalidImage` |
| weniger Tabellen als Ebenen (`render_rgba_with`) | `MissingLut` |

`out_w = 0` oder `out_h = 0` ist kein Fehler und liefert einen leeren Vektor. NaN im Bild wird schwarz und deckend gezeichnet.

## Pixelwert-Abfrage

`pixel_at(&Image, x, y)` liefert für die Bildkoordinate das **enthaltene** Pixel (`floor`, Ebene 0, nie die Pyramide) als `PixelValue`:
`x`, `y` (Pixelindex), `raw` (physikalische Werte je Kanal — bei 16-bit-FITS mit BZERO 32768 also die Kamera-ADU, nie eine negative
Zahl) und `norm` (0…1 vom Anzeigebereich, ohne Stretch). Außerhalb des Bildes, bei NaN/∞, ohne Ebenen oder bei zu kurzer Ebene: `None`. Nicht
endliche Messwerte bleiben in `raw` und `norm` NaN. **Achtung:** bei Gleitkomma-Bildern liest `pixel_at(&Image, …)` den Anzeigebereich aus allen
Pixeln (bei 60 MP über 100 ms); für die Maus-Abfrage deshalb `Pyramid::pixel_at` nehmen (oder `pixel_at_with` mit einem fertigen `Normaliser`).

## Messung (Release)

Apple M4 Pro (12 Kerne), Release-Build, jeweils drei Läufe nacheinander (der Mac war nicht leer: eine zweite Session baute parallel,
die Werte streuen deshalb um einige ms). Kriterium der Abnahme: **Datei öffnen, Statistik, Auto-STF und erstes Fit-Bild 2560 × 1440
zusammen unter 1 s**; beide Tests schlagen in Release sonst fehl.

**1. Ende zu Ende mit echtem FITS** — `crates/io/tests/first_picture.rs`:
`cargo test --release -p show-io --test first_picture -- --ignored --nocapture`

Der erste Test schreibt ein synthetisches 6248 × 4176 BITPIX-16-FITS mit BZERO 32768 (52 MB, Rauschen plus leichter Gradient) in den
Temp-Ordner und liest es mit `show_io::open` + `read_image`; der zweite nimmt dieselbe Strecke für die größte FITS in
`$SIDEREA_SHOW_SAMPLES` (übersprungen, wenn nicht gesetzt). Gemessen wurde mit dem Master-Flat-Ordner (6248 × 4176, 104 MB, Float).
Die Datei liegt im Seitencache (frisch geschrieben bzw. zuvor gelesen); ein kalter Plattenzugriff ist nicht enthalten.

| Schritt | synthetisch, 16 bit (ms) | echtes Master-Flat, 104 MB (ms) |
|---|---|---|
| `open` (Header) | 0,1 | 0,1 – 0,3 |
| `read_image` | 12,5 – 13,7 | 20 – 32 |
| `Pyramid::new` (6 Ebenen) | 6,1 – 7,1 | 11 – 16 |
| `channel_stats` + `auto_stf` | 7,5 – 7,6 | 13 – 14 |
| erstes Fit-Bild 2560 × 1440 (`render_rgba`, inkl. Tabellen) | 4,6 – 7,3 | 6,2 – 7,8 |
| **Summe** | **32 – 35** | **52 – 69** |

**2. Nur der Rechenkern** — `crates/core/src/render.rs`, ohne Lesen (`cargo test --release -p show-core -- --ignored --nocapture first_picture`),
synthetisches Bild im Speicher:

| Schritt | Messung (ms) |
|---|---|
| `Pyramid::new` | 5,2 – 6,5 |
| `channel_stats` | 7,0 – 7,7 |
| `auto_stf` | < 0,01 |
| erstes Fit-Bild 2560 × 1440 (inkl. Tabellen) | 4,7 – 5,3 |
| **Summe** | **17,6 – 18,8** |
| danach ein Rendern bei 100 % (2560 × 1440, `render_rgba_with`, Tabellen fertig) | 2,5 – 2,9 |

Das Budget von einer Sekunde ist damit mit großem Abstand eingehalten; nicht enthalten ist das Kopieren der RGBA-Bytes ins Frontend
(SIDSHOW-11). Farbbilder rendern dreimal so viele Werte je Pixel; Gleitkomma-Bilder brauchen im Konstruktor einen zusätzlichen
(einkernigen) Durchlauf für den Anzeigebereich, im echten Float-Master-Flat oben bereits enthalten.

## Vorschaubilder und Blättern (SIDSHOW-14)

**Vorschaubild** (`crates/session/src/thumbs.rs`): kein `Pyramid` des ganzen Bildes, keine LUTs in voller Größe. Das Bild wird gelesen, mit einem
Boxmittel auf die Vorschaugröße (lange Kante 160, nie vergrößert) gebracht, und nur dieses kleine Bild (eine Pyramide von einer Ebene) wird mit
dem Stretch des Bildes gezeichnet. Ein Bayer-Rohbild wird auf dem Raster der Farbpixel (je 2×2 Mosaikpixel eins) verkleinert und erscheint in
Farbe, ohne dass das Bild debayert wird. Eine 6248×4176-Vorschau (Master-Flat, Bayer, Release, Dekodieren eingeschlossen): rund 50–65 ms.

*Abweichung vom Auftrag („vor der Statistik verkleinern“), von der Steuerung akzeptiert zu bestätigen:* Normierung (Anzeigebereich) und Statistik
des Auto-STF kommen **nicht** aus dem verkleinerten Bild, sondern als Stichprobe aus dem Bild in voller Größe (dieselbe Stichprobe wie in der
Hauptansicht; Kosten wenige Millisekunden). Der Grund ist messbar: Mittelt man zuerst, schrumpft das Rauschen und damit die MAD, aus der der
STF seinen Schwarzpunkt und die Mitteltöne ableitet; die Vorschau wird dann heller und härter gestreckt als das Bild (Test
`the_cheap_preview_is_stretched_like_the_main_view`: mittlere Abweichung zur Hauptansicht 0 Stufen mit voller Statistik, 8,5 Stufen mit der
des verkleinerten Bildes). Bei Float-Daten in ADU würde das Mitteln außerdem den Anzeigebereich (0…Maximum) zusammenziehen und ein Bild als
„schon gestreckt“ erscheinen lassen (Test `a_float_frame_in_adu_is_judged_on_the_full_image_not_on_the_reduced_one`). Der teure Teil
(Pyramide und LUTs des ganzen Bildes, drei Ebenen Debayer) entfällt trotzdem.

**Blättern mit Vorabladen**, gemessen auf dem Mac (Apple Silicon, Release-Build) an 26-MP-Master-Flats (6248×4176, Float, Bayer). Zwei Messungen:

1. *Rust-Seite*: Test `with_real_samples_a_step_with_the_prefetch_takes_under_150_ms_in_colour` in `crates/session/src/library.rs`
   (`SIDEREA_SHOW_SAMPLES=re-local/samples cargo test --release -p show-session real_samples -- --nocapture`). Jeder Schritt wartet vorher, bis
   der Prefetch fertig ist; gemessen wird von „Datei anfordern“ bis „Kachel **2560×1440** gezeichnet“ (ein 1280×800-Fenster auf einem Retina-Bildschirm).

   | Schritt | übergeben (`open_index`) | eingesetzt (`Session::show`) | gezeichnet (2560×1440, 14,7 MB) |
   |---|---|---|---|
   | 5 Schritte vor und zurück (Debayer an, Farbe) | 0,02–0,07 ms | 0,14–0,5 ms | 12–23 ms |
   | Kalt öffnen (kein Prefetch, erste Datei) | – | – | 140–230 ms |

2. *Tastendruck bis gezeichnet in der laufenden Dev-App* (`app/src/devTiming.ts`, nur Dev-Builds: Zeitstempel des `keydown` bis nach dem
   `putImageData` der Kachel, danach bis nach dem nächsten gemalten Bild; die Werte stehen im Fenstertitel und in der Konsole). Dev-Backend (Rust mit
   `opt-level = 3`, Rest Debug), Fenster 1280×800 auf Retina, 50 Master-Flats, zehn Tasten mit 3 s Abstand:

   | Taste | Tastendruck → gezeichnet / gemalt |
   |---|---|
   | → / ← auf eine vorabgeladene Datei (9 Schritte) | 14–40 ms / 19–40 ms (Mittel rund 24 ms) |
   | Ende, Pos1 (Sprung auf eine Datei, die nicht im Cache liegt: dekodieren und debayern im Fenster) | 87 und 91 ms / 87 und 100 ms |

   Das Ziel (< 150 ms mit Vorabladen) ist damit eingehalten, auch der Sprung ohne Vorabladen bleibt darunter. Die Messung ist von Hand ausgelöst
   (AppleScript, ein Tastendruck je 3 s); eine gehaltene Taste wird nicht so schnell abgearbeitet (siehe `docs/ipc.md`, „Gehaltene Taste“).

Ohne das Debayer im Prefetch kostete jeder Schritt bei einem Bayer-Bild rund 100 ms mehr (`Shown::derive` debayerte beim Einsetzen).
