# Statistik, Histogramm und Stretch

Wie Siderea Show aus den Pixelwerten die Anzeige macht. Der Code steht in `crates/core/src/{stats,histogram,stretch}.rs`; hier stehen
die Regeln und **alle Konstanten**, damit sie nicht im Code verstreut gesucht werden müssen.

## Normierung

Alles rechnet auf **normierten** Werten: `n = (v − lo) / (hi − lo)`, begrenzt auf 0…1, mit `(lo, hi) = Image::display_range()`
(Nennbereich des gespeicherten Typs, bei Gleitkomma 0…1 bzw. 0…Maximum, siehe `docs/formats.md`). `NaN` und ±∞ werden in Statistik und
Histogramm übersprungen (der FITS-Leser behält sie). Ist `hi − lo` null, ist jeder Wert 0.

## Statistik je Kanal

`channel_stats(&Image) -> Vec<ChannelStats>`: je Ebene (1 oder 3) `min`, `max`, `median`, `mad`, alles normiert.

- **Min/Max** laufen über **alle** Pixel (parallel, billig) — ein einzelner heißer Pixel wird also nie übersehen.
- **Median/MAD** laufen bis 4 000 000 Pixel je Kanal über alle Werte, darüber auf einer **Stichprobe** jedes *k*-ten Pixels mit
  `k = max(1, ⌊Pixel / 1 000 000⌋)`, auf eine **ungerade** Zahl abgerundet. So enthält die Stichprobe immer mindestens 1 Mio. Werte
  (26 MP: *k* = 25, ≈ 1,04 Mio.). Ungerade, damit der Abstand nie auf die Spalten einer Bayer-Farbe einrastet.
- Median per `select_nth_unstable`; bei gerader Anzahl der Mittelwert der beiden mittleren Werte.
- **MAD** ist die rohe mediane absolute Abweichung `median(|x − median|)`, **nicht** mit 1,4826 skaliert (das macht der Stretch).
- Kanal ohne endlichen Wert: alles 0.

## Histogramm

`histogram(&Image) -> Histogram`: `bins[c][i]` als `u32`, **4096 Klassen** je Eintrag, Klasse `⌊n · 4096⌋` (n = 1 liegt in der letzten).
Über alle Pixel gezählt (parallel), keine Stichprobe.

- Farbe: 4 Einträge — R, G, B, **Luminanz zuletzt**. Luminanz = Mittelwert von R, G, B je Pixel (kein gewichtetes Rec.709: die Daten
  sind linear und nicht kalibriert, der Mittelwert ist neutral). Ein Pixel mit nicht endlichem Kanal zählt nicht zur Luminanz.
- Mono: 2 Einträge — der Kanal und eine **identische Kopie** als Luminanz, damit „letzter Eintrag = Luminanz“ immer gilt.
- `histogram_display(&Image, &StretchParams) -> Histogram`: dasselbe **nach** dem Stretch (Ansicht „Display“). Die Luminanz ist der
  Mittelwert der gestreckten Kanäle, also das, was die Anzeige tatsächlich zeigt.

## Stretch-Funktionen

`apply(n, ch, &StretchParams) -> f32` bildet einen normierten Wert auf 0…1 ab (NaN → 0). Bei `linked` liest sie Eintrag 0 von
`black`/`mid`/`white`, sonst den des Kanals. Zuerst wird auf Schwarz-/Weißpunkt umgerechnet:

`x = clamp((n − black) / (white − black), 0, 1)` — ist `white ≤ black`, gilt eine harte Schwelle bei `black` (x = 1 darüber, sonst 0).

| Modus | Ergebnis |
|---|---|
| **AutoStf**, **Linear**, **Manual** | `mtf(mid, x)` |
| **Asinh { strength }** | `asinh(k·x) / asinh(k)` mit `k = strength`; `k ≤ 1e-6` ist die Identität |
| **Log** | `ln(1 + a·x) / ln(1 + a)` mit festem `a = 1000` (`LOG_STRENGTH`) |

AutoStf, Linear und Manual unterscheiden sich nur in den Parametern, nicht in der Formel. Linear hat `mid = 0,5`, dann ist `mtf` die
Identität. Asinh und Log nutzen `black`/`white`, aber nicht `mid`.

**Midtones-Transfer-Funktion:** `mtf(m, x) = ((m − 1)·x) / ((2m − 1)·x − m)`. Es gilt `mtf(m, 0) = 0`, `mtf(m, m) = 0,5`, `mtf(m, 1) = 1`.
`x` wird auf 0…1 begrenzt; `m ≤ 0` liefert für jedes `x > 0` den Wert 1, `m ≥ 1` für jedes `x < 1` den Wert 0 (dort wäre die Formel 0/0).

## Auto-STF

`auto_stf(&[ChannelStats], linked) -> StretchParams` — die übliche Bildschirm-Streckung für lineare Astro-Daten.

Je Kanal (bzw. auf den Mittelwerten, siehe unten), mit normiertem `median` und `mad`:

```
black = clamp(median + (−2,8) · 1,4826 · mad, 0, 1)     // Shadows-Clipping
mid   = mtf(0,25, median − black)                        // Ziel-Hintergrund 0,25
white = 1                                                // keine Highlights-Beschneidung
```

| Konstante | Wert | Name im Code |
|---|---|---|
| Ziel-Hintergrund | 0,25 | `STF_TARGET_BACKGROUND` |
| Shadows-Faktor | −2,8 | `STF_SHADOWS_CLIP` |
| MAD → σ | 1,4826 | `MAD_TO_SIGMA` |
| Highlights | 1 | — |

- **Gekoppelt (`linked`)**: ein Satz aus dem **Mittelwert** der Mediane und dem Mittelwert der MADs aller Kanäle, in alle drei Einträge
  kopiert. Der Farbstich der Rohdaten bleibt erhalten.
- **Getrennt**: jeder Kanal aus seinen eigenen Werten; das neutralisiert den Hintergrund. Ein Mono-Bild füllt alle drei Einträge aus
  seinem einen Kanal.
- **Randfälle** (nie `NaN`):
  - `mad ≤ 1e-7` (kein Streuungsmaß): `black = 0`, `mid = mtf(0,25, median)`.
  - `median − black ≤ 0` (z. B. Median 0): `mid = 0,5`, also keine Anhebung.
  - Nicht endliche Statistik zählt als 0; Median wird auf 0…1 begrenzt.
  - Keine Statistik: Identität (`black 0`, `mid 0,5`, `white 1`).

## Standard-Modus

`default_params(&Image, &[ChannelStats]) -> StretchParams` wählt beim Öffnen:

- **`Image::nonlinear`** (8-bit JPEG/PNG und alles, was die Leser als bereits gestreckt melden): **Linear** mit `black 0`, `mid 0,5`,
  `white 1`, gekoppelt. Fertige Bilder werden so nicht überstreckt.
- **sonst** (lineare Daten): **Auto-STF, gekoppelt** — auch bei Farbbildern; der Nutzer kann entkoppeln.

Die Regel hängt nur an `Image::nonlinear`. Ein Gleitkomma-Bild in 0…1 mit hohem Median wird **nicht** eigens erkannt; setzt ein Leser das
Flag nicht, bekommt es Auto-STF.

## Rendern: `StretchLut`

`StretchLut::new(&StretchParams, ch)` tabelliert `apply` mit **65 536 Einträgen** (`LUT_SIZE`) über 0…1, Ausgabe skaliert auf 0…255.
`map(n) -> u8` interpoliert linear zwischen den Einträgen; NaN und Werte ≤ 0 geben 0, Werte ≥ 1 geben 255. Das Ergebnis weicht
höchstens um **1** von `round(apply · 255)` ab. Bei extrem steilen Kurven (`mid` unter etwa 1e-4) wird die Tabelle gröber als die Kurve;
reale Auto-STF-Werte liegen bei 0,01 bis 0,3.
