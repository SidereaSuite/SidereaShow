# Statistik, Histogramm und Stretch

Wie Siderea Show aus den Pixelwerten die Anzeige macht. Der Code steht in `crates/core/src/{stats,histogram,stretch}.rs`; hier stehen
die Regeln und **alle Konstanten**, damit sie nicht im Code verstreut gesucht werden müssen.

## Normierung

Alles rechnet auf **normierten** Werten: `n = (v − lo) / (hi − lo)`, begrenzt auf 0…1, mit `(lo, hi) = Image::display_range()`
(Nennbereich des gespeicherten Typs, bei Gleitkomma 0…1 bzw. 0…Maximum, siehe `docs/formats.md`). `NaN` und ±∞ werden in Statistik und
Histogramm übersprungen (der FITS-Leser behält sie). Ist `hi − lo` null, ist jeder Wert 0.

Die Begrenzung auf 0…1 gilt auch für kalibrierte Gleitkommadaten ohne Pedestal: Bei einem Maximum ≤ 1 liegt der Bereich bei 0…1, negative
Werte (dunkelkorrigierte Einzelbilder) werden also auf 0 gesetzt. Liegt der wahre Median nahe 0, fallen Median und MAD dadurch etwas zu niedrig aus.

`Normaliser::new(&Image)` baut diese Abbildung; bei Gleitkomma scannt das einmal das ganze Bild (parallel) nach dem Maximum. Wer schon einen
`Normaliser` hat, übergibt ihn an `channel_stats_with`, `histogram_with` und `histogram_display_with`, statt ihn je Aufruf neu zu bauen.

## Statistik je Kanal

`channel_stats(&Image) -> Vec<ChannelStats>`: je Ebene (1 oder 3) `min`, `max`, `median`, `mad`, alles normiert.

- **Min/Max** laufen über **alle** Pixel (parallel, billig) — ein einzelner heißer Pixel wird also nie übersehen.
- **Median/MAD** laufen bis 4 000 000 Pixel je Kanal über alle Werte, darüber auf einer **Stichprobe** jedes *k*-ten Pixels mit
  `k = max(1, ⌊Pixel / 1 000 000⌋)`, auf eine **ungerade** Zahl abgerundet. So enthält die Stichprobe immer mindestens 1 Mio. Werte
  (26 MP: *k* = 25, ≈ 1,04 Mio.). Ungerade, damit der Abstand nie auf die Spalten einer Bayer-Farbe einrastet. Hat *k* einen gemeinsamen
  Teiler mit der Bildbreite (Breite 6000, *k* = 25), wird *k* um je 2 verkleinert, bis beide teilerfremd sind (`sample_stride_for_width`);
  sonst träfe die Stichprobe nur jede (Breite/ggT)-te Spalte und bildete senkrechte Streifen.
- Median per `select_nth_unstable`; bei gerader Anzahl der Mittelwert der beiden mittleren Werte.
- **MAD** ist die rohe mediane absolute Abweichung `median(|x − median|)`, **nicht** mit 1,4826 skaliert (das macht der Stretch).
- Kanal ohne endlichen Wert: alles 0. Beim gekoppelten Auto-STF zieht so ein Kanal den Mittelwert von Median und MAD nach unten.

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

Der Ziel-Hintergrund gilt für `median − black`, nicht für den Median nach der Normierung auf `black…white`: `mid` wird aus `median − black`
berechnet, ohne durch `1 − black` zu teilen (wie PixInsights AutoSTF). Der gestreckte Median landet deshalb nur für `black ≪ 1` bei 0,25 —
ein typischer Himmel (Median 0,01, MAD 5·10⁻⁴) ergibt 0,2515, Median 0,3 / MAD 0,02 ergibt 0,304.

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

- **Linear** mit `black 0`, `mid 0,5`, `white 1`, gekoppelt, wenn das Bild bereits gestreckt ist:
  - `Image::nonlinear` ist gesetzt (8-bit JPEG/PNG und alles, was die Leser als gestreckt melden), **oder**
  - es ist ein **Gleitkomma-Bild (F32/F64) in 0…1** (`display_range().1 ≤ 1`) und der **Mittelwert der Kanalmediane** liegt über
    `NONLINEAR_MEDIAN = 0,2`. Lineare Astro-Daten haben nie einen so hellen Hintergrund; ein Wert darüber ist ein fertiges Bild. Bei
    Gleitkomma-Daten über 1 (gestackte ADU, Bereich 0…Maximum) und bei Ganzzahlen greift die Heuristik nicht: dort ist ein hoher Median
    zum Beispiel ein Master-Flat, und der soll gestreckt werden.
- **sonst** (lineare Daten): **Auto-STF, gekoppelt** — auch bei Farbbildern; der Nutzer kann entkoppeln.

Für den Modus „Linear“ mit dem Datenbereich statt 0…1 gibt es `StretchParams::linear_from_stats(&stats, linked)`: `black` = Minimum,
`white` = Maximum (gekoppelt: kleinstes Minimum und größtes Maximum aller Kanäle).

## Rendern: `StretchLut`

`StretchLut::new(&StretchParams, ch)` tabelliert `apply` mit **65 536 Einträgen** (`LUT_SIZE`), Ausgabe skaliert auf 0…255. Die Tabelle
liegt nicht über dem Eingabewert, sondern über der Position `x` zwischen Schwarz- und Weißpunkt, in **Wurzelskala** (Eintrag *j* bei
`x = (j / 65 535)²`): `map(n) -> u8` rechnet `x` exakt aus (der Schwarzpunkt kostet keine Genauigkeit), nimmt die Wurzel und interpoliert
linear. So sind die Einträge bei 0 am dichtesten, wo die Kurve bei kleinem `mid` am steilsten ist. `map` liefert dasselbe wie `apply`
(NaN → 0; bei leerem oder umgekehrtem Bereich die harte Schwelle) und weicht höchstens um **1** von `round(apply · 255)` ab — getestet bis
`mid = 1e-7`.

## Debayer

`show_core::debayer_bilinear(&Image, BayerPattern) -> Image` macht aus einem Mosaik mit einer Ebene ein RGB-Bild (drei Ebenen R, G, B,
gleiche Größe, `cfa: None`, `raw` und `nonlinear` bleiben). Das Muster übergibt der Aufrufer: `debayer(&Image) -> Option<Image>` nimmt
`Image.cfa` (aus `BAYERPAT`, `XBAYROFF`/`YBAYROFF` und `ROWORDER`, siehe `docs/formats.md`) und liefert `None`, wenn kein Muster da ist
oder das Bild schon drei Ebenen hat. Hat der Header kein Muster, bleibt das Bild mono, und die Oberfläche kann `debayer_bilinear` mit
einem von Hand gewählten Muster aufrufen. Das Muster gilt relativ zur **angezeigten** Zeile 0 / Spalte 0 — die Verschiebung durch
Offsets und Zeilenumkehr hat der Leser schon eingerechnet; wer ein Muster von Hand wählt, wählt es so, wie es im angezeigten Bild
beginnt. Ein Bild, das kein Ein-Ebenen-Mosaik ist, kommt unverändert zurück (kein Panic).

Verfahren, je Pixel nach der Farbe seines Filters:

| Pixel ist | Grün | Rot | Blau |
|---|---|---|---|
| Rot | Mittel der 4 orthogonalen Nachbarn | eigener Wert | Mittel der 4 Diagonalen |
| Blau | Mittel der 4 orthogonalen Nachbarn | Mittel der 4 Diagonalen | eigener Wert |
| Grün | eigener Wert | Mittel der 2 Nachbarn in der Zeile bzw. Spalte, wo Rot sitzt | Mittel der 2 Nachbarn in der anderen Richtung |

Am Rand werden fehlende Nachbarn **gespiegelt** (Index −1 wird 1, Index n wird n−2). Das erhält die Parität und damit die Filterfarbe
des Nachbarn; bei Bildern mit einer Seite von nur einem Pixel gibt es keinen Nachbarn außer dem Pixel selbst. Eine flache Farbe wird
exakt rekonstruiert (auch am Rand), eine lineare Rampe im Inneren ebenfalls. Gerechnet wird parallel je Zeile (rayon), ohne Kopie des
Mosaiks.

Tests (`crates/core/src/debayer.rs`): je Muster ein synthetisches Mosaik aus R=0,8, G=0,5, B=0,2 (Ergebnis gleich der Farbe, exakt),
eine Rampe, ein um eine Zeile oder Spalte falsch gewähltes Muster (muss deutlich abweichen — ein Offset-Fehler macht den Test rot) und
Randfälle bis 1×1.

**Geschwindigkeit** (`cargo test --release -p show-core -- --ignored debayer`, Apple-Silicon-Mac): 26 MP (6248 × 4176) in rund
**11 ms**, Vorgabe < 150 ms. Der Test ist `#[ignore]`, weil Zeitmessungen in Debug-Builds und auf CI-Maschinen nichts aussagen.
