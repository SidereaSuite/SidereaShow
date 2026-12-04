# Siderea Show — Oberflächen-Design

Verbindlich für jede Arbeit an der Oberfläche. Dieses Dokument beschreibt nur, was Siderea Show eigen ist: Aufbau des Fensters, seine
Bereiche und ihr Verhalten. Farben, Schrift, Abstände, Formen und die Bausteine (Schaltflächen, Umschalter, Felder, Menüs, Dialoge,
Symbole) sind das gemeinsame Design der Suite und stehen dort.

## Quelle des Designs: Carbon aus SidereaDesign

- **Regeln und Werte** stehen im Repository **SidereaDesign** (`DESIGN.md`, `tokens/carbon.json`, Referenz `reference/index.html`).
  Stand dieser App: Commit **2ef9352**. Kein Wert wird hier wiederholt; dieses Dokument nennt nur Token-Namen.
- **`docs/design/tokens.css`** ist die eingecheckte Kopie von `dist/carbon.css` aus SidereaDesign (das Repository ist privat, dieses
  wird öffentlich, der Build kommt dort nicht hin). Sie wird nie von Hand geändert: `cd app && pnpm sync:design` schreibt sie neu und
  trägt den Commit in ihren Kopf ein. `app/src/styles/tokens.css` importiert sie, die Projektseite (`site/build.ts`) kopiert sie.
- **Kein Wert im Code.** Farben, Abstände, Radien, Schriftgrößen, Gewichte, Linien, Deckkräfte und Dauern kommen als `var(--…)` aus
  den Tokens. Geprüft mit `node .claude/skills/carbon-angleichen/scripts/literals.ts --check app/src site` (soll 0 melden). Bleibt ein
  Wert bewusst stehen, trägt die Zeile den Marker `carbon-ok` mit Begründung; das sind heute die Dauer des Ladestreifens (ein Umlauf,
  Carbon hat nur Dauern für Übergänge) und die Deckkraft der Luminanzfläche im Histogramm.
- **Bausteine** stehen einmal in `app/src/styles/base.css` (`.btn` mit `primary`/`ghost`/`icon`/`on`, `.seg`, `.field`/`.sel`,
  `.menu`, `.scrim`/`.dialog`, `.ic`) und folgen `reference/components.css` aus SidereaDesign. Komponenten legen nur Anordnung dazu.
- **Symbole** sind Strichsymbole auf dem 16er-Raster (`app/src/components/Icon.vue`, `<Icon name="…">`), nie gefüllt, in der Farbe des
  Textes um sie herum; Größe und Strichstärke aus `--icon-size` und `--icon-stroke`. Keine Textzeichen als Symbol.
- **Was nur diese App hat:** der Token `--filmstrip` (Höhe des Filmstreifens, `app/src/styles/tokens.css`) und Maße ihres Layouts, die
  keine Gestaltungswerte sind (Kachel 72 × 72, Histogramm 84 hoch, Schlüsselspalte 96, App-Icon im Leerzustand 96). Die Projektseite
  hat eigene Lesemaße (`site/assets/style.css`: Fließtext, Tippfläche, Spaltenbreite). Eigene Farben hat die App keine.
- **Fehlt dem Design etwas,** wird es in SidereaDesign ergänzt und dann übernommen, nicht hier still gefüllt.

## Erscheinungen

- **Dunkel und Hell** folgen dem System, auch im laufenden Betrieb (`app/src/theme.ts`); eine Wahl von Hand gibt es nicht.
- **Rotlicht** (Schalter **Red Light**: Mond-Symbol in der Toolbar, am Mac View > Red Light, Taste `R`) färbt die ganze Oberfläche rot
  auf Fast-Schwarz, für die Nacht am Teleskop. Die Wahl steht in `settings.json` (`theme`: `system` oder `redlight`); aus heißt: dem
  System folgen. **Das Bild bleibt farbig**, nur die Bedienflächen werden rot, auch die Plaketten über dem Bild. Im Histogramm fallen
  die Kanalfarben auf einen Rotton zusammen, deshalb unterscheidet dort die Strichart: R durchgezogen, G gestrichelt, B gepunktet.
  Exportierte Bilder sehen immer gleich aus: die eingebrannte Info-Zeile nimmt die dunklen Werte, nie die roten. Die Titelleiste des
  Systems lässt sich nicht färben.
- **Der Bildbereich ist in jeder Erscheinung dunkel:** sein Element trägt `data-theme="dark"` (in Rotlicht `redlight`), damit alles,
  was auf dem Bild liegt (Plaketten und ihre Schaltflächen), die dunklen Werte der Tokens bekommt, auch im hellen Fenster.

## Grundsätze

- **Das Bild ist die hellste Fläche im Fenster.** Alles andere ist warmes Anthrazit (Carbon), damit die Wahrnehmung der
  Bildfarben nicht kippt. Der Bildbereich (`--canvas`) bleibt in jeder Erscheinung dunkel.
- **Ein Akzent:** Orange `--accent` nur für Auswahl, den aktiven Zustand und höchstens eine Primäraktion je Bereich. Nie als Dekoration.
- **Zeigen geht vor Bedienen.** Show ist ein Viewer: Panels sind einklappbar, die Vollbild-Präsentation blendet alles aus. Was nicht beim
  Ansehen hilft, kommt nicht in die Oberfläche.
- **Dichte wie ein Foto-Werkzeug**, nicht wie eine Website: die Desktop-Dichte von Carbon (`--fs`, `--h-row`), Zahlen in `tabular-nums` bzw. `--font-mono`.
  Nur der Lesetext der Hilfe steht in `--fs-text`.
- **Nichts verändert die Datei.** Kein Element heißt „Apply“ oder „Save“; der Stretch ist eine Ansicht.

## Fensteraufbau

```
┌ Toolbar ────────────────────────────────────────────────────────────────────────────┐
│ [Open] M31_L_300s_0012.fits ▾ HDU 1/1   │  [Fit][100%] − 38 % +  │ [Auto][L][D] [⛶] [▥]      │
├──────────────────────────────────────────────────────────────┬──────────────────────┤
│                                                              │ ▾ Stretch            │
│                                                              │  Histogramm 84 px    │
│                      B I L D   (--canvas)                    │  ◣      ◆         ◢  │
│                                                              │  Auto Linked Channels│
│ ┌ Info-Zeile ──────────────────────┐            ┌ Zoom ──┐   ├──────────────────────┤
│ │ M 31 · 300 s · Gain 100 · −10 °C │            │ − 38 % +│   │ ▾ Header   [Suche]   │
│ └──────────────────────────────────┘            └─────────┘   │  ★ angeheftet …      │
│                                                              │  ── alle Karten ──    │
├ Filmstreifen 96 ────────────────────────────────────────────┤                      │
│ ▢ ▢ ▢ ▣ ▢ ▢ ▢ ▢ ▢ ▢  12 / 48                                │                      │
├ Statusleiste ─────────────────────────────────────────────────┴──────────────────────┤
│ 6248 × 4176 · 16 bit · mono+Bayer RGGB · x 3120 y 2088 · 1832 ADU (0.0280) · 38 %    │
└─────────────────────────────────────────────────────────────────────────────────────┘
```

- **Fenster:** Standard 1280 × 800, Minimum 900 × 600. OS-Titelleiste wie Planets; am Mac Menüleiste (`menu.rs`), sonst keine.
- **Rechtes Panel** `--side` breit, an der linken Kante ziehbar (260–560, Doppelklick setzt zurück), Breite und offen/zu werden gemerkt.
  `P` und der Toolbar-Schalter blenden es aus (Tab bleibt für den Tastaturfokus). Zwei Abschnitte, jeder mit Kopfzeile (`--chrome`, `--h-row`, Chevron) einzeln einklappbar; der Titel der Kopfzeile steht in `--fs-s`, `--muted`, halbfett.
- **Filmstreifen** `--filmstrip` hoch, `--chrome`, nur sichtbar, wenn der Ordner mehr als eine unterstützte Datei hat; einklappbar.
- **Statusleiste** `--status`, `--chrome`, `--fs-s`, `--muted`; Werte in `--font-mono`.

## Toolbar

Von links: **Open** (Icon + Text), Dateiname (gekürzt in der Mitte, Tooltip mit vollem Pfad), bei mehreren Bild-HDUs ein Menü
„HDU n / m · Name“, bei Würfeln ein Ebenen-Regler. Mitte: Segment **Fit | 100 %**, Zoom − / Prozentwert / +. Rechts: Umschalter
**Auto** (Auto-Stretch, A), **Linked** (L, nur bei Farbbildern) und **Debayer** (D, nur bei Bayer-Daten), **Compare** (C), **Export**,
**Present** (Vollbild, F), **Red Light** (R, nur Symbol) und **Panel** (P, nur Symbol). Umschalter sind Schaltflächen, die an `.on` tragen.

### Export (SIDSHOW-21)

**Export** (Icon Pfeil nach oben + Text, `.btn`, links von **Present**; aktiv/offen `.on`, ohne Bild gesperrt) öffnet ein Menü im Stil des Kopier-Menüs der
Header-Liste (`.menu`). Einträge: **Save as PNG…**, **Save as JPEG…**,
**Copy to clipboard** (rechts das Kürzel in `--muted`, `--font-mono`), Trennlinie, das Häkchen **Include info line** (Menüpunkt-Checkbox; gesperrt mit Tooltip, wenn nichts
angeheftet ist; hält das Menü offen). Beim Vergleich steht unter den Einträgen in `--muted` der Hinweis „While comparing, the first image is exported.“ Pfeiltasten wählen,
Esc und Tab schließen und geben den Fokus an den Knopf zurück. Der Knopf behält seine Beschriftung und Breite, solange exportiert wird (er ist dann gesperrt, `aria-busy`);
Fortschritt und Ergebnis stehen als Hinweis in der Statusleiste, neutral in `--text`, Fehler in `--warning`. Am Mac stehen dieselben Befehle im File-Menü (ohne Bild
gesperrt), Kopieren mit Cmd+Shift+C, sonst Strg+Shift+C. Die Info-Zeile im Bild des Exports ist dieselbe Plakette wie im Fenster, in der Größe des Bildes.

## Bildbereich

- Hintergrund `--canvas`. Beim Öffnen Fit mit `--s-16` Rand, zentriert.
- Zoom mit Mausrad/Pinch um den Mauszeiger, Pan mit Ziehen; ab 100 % harte Pixel.
- **Plaketten** über dem Bild: `--canvas-chrome`, Umriss `--canvas-line`, `--r-l`, Unschärfe `--blur`, Schrift `--font-mono` in `--fs-s`, `--on-canvas`.
- **Info-Zeile** unten links: Plakette mit `--s-4` × `--s-8` Innenabstand, Werte durch „·“ getrennt. Zeigt die
  angehefteten Header-Werte in der Reihenfolge des Panels, höchstens eine Zeile (sonst mit „…“ gekürzt). `I` blendet sie aus.
- **Zoom-Plakette** unten rechts: − · Prozent (Klick: 100 %) · + · Fit.
- **Pixelwert** folgt nicht dem Mauszeiger, sondern steht in der Statusleiste (ruhiger beim Zeigen).
- **Leerzustand:** mittig das App-Icon, „Open a FITS or XISF file“, darunter „or drop it here“ (`--muted`) und der Button **Open…**.
- **Fehler:** dieselbe Stelle, Icon in `--danger`, ein Satz, was nicht ging („This FITS file uses HCOMPRESS, which Siderea Show cannot read
  yet.“), darunter der Dateiname in `--font-mono`. Blättern bleibt möglich.
- **Laden:** das vorige Bild bleibt stehen, oben ein Fortschrittsstreifen (`--s-2` hoch) in `--accent`; kein Spinner über dem Bild.
- **Drop-Ziel:** beim Ziehen einer Datei übers Fenster ein Rahmen `--accent` (`--focus-w`) innen am Bildbereich.

## Abschnitt „Stretch“

- **Histogramm**: Plot 84 px hoch, volle Panelbreite minus 2 × `--s-12`, `--field`, `--r`. Y-Achse logarithmisch. Luminanz als Fläche
  (`--ch-l` bei 25 % Deckkraft), R/G/B als feine Linien (`--ch-r/g/b`, in Rotlicht nach Strichart unterschieden); Mono nur Fläche in `--ch-l`.
- **Nur Anzeige, kein manueller Stretch** (Maintainer, 2026-11-29: Show ist ein Viewer; Strecken und Bearbeiten macht Siderea Stack). Es gibt
  keine Griffe, keine Zahlenfelder und keine weiteren Modi. Im Plot zeigen zwei dünne `--muted`-Linien, wo der Auto-Stretch Schwarz- und
  Weißpunkt gesetzt hat (nur bei eingeschaltetem Auto, im Input-Histogramm; im Display-Histogramm lägen sie am Rand).
- **Zeile darunter:** Segment **Input | Display** (Histogramm der Rohdaten oder nach dem Stretch).
- **Auto** (Schalter, wie in der Toolbar): an = Auto-STF, aus = linear (Rohdaten 1:1 auf den Anzeigebereich). Daneben **Linked** (nur bei
  Farbbildern): ein gemeinsamer Auto-Stretch für alle Kanäle oder je Kanal (neutralisiert einen Farbstich im Hintergrund).
- **Channels:** Segment RGB · R · G · B · L (nur bei Farbbildern) — welche Kanäle das Bild zeigt.
- **Debayer** (nur bei Bayer-Daten, also wenn der Header ein Muster hat oder die Datei als Bayer kennzeichnet, z. B. `BAYERPAT`): Schalter Farbe/Roh; ohne lesbares Muster im Header zusätzlich die Musterwahl RGGB/BGGR/GRBG/GBRG. Eine Mono-Datei ohne solche Angabe zeigt die Zeile nicht; ihr Muster wählt man am Mac im Menü View > Debayer Pattern (danach erscheint die Zeile).
- Bereits nichtlineare Bilder (JPEG, PNG, fertig gestreckte Float-Bilder) öffnen mit Auto aus. Jede Datei rechnet ihren eigenen Auto-Stretch;
  der Schalterzustand bleibt beim Blättern erhalten, außer die nächste Datei ist bereits nichtlinear.

## Abschnitt „Header“

- Kopf mit **Suchfeld** (`--field`, `--h-field`, Platzhalter „Filter keywords“), filtert Schlüssel, Wert und Kommentar.
- **Angeheftet** (oben, nur wenn vorhanden): eigene Gruppe „Pinned“, Zeilen mit `--accent-soft`-Fläche, Stern in `--accent-ink`. Reihenfolge per Ziehen
  änderbar, sie bestimmt die Info-Zeile im Bild. Fehlt ein angehefteter Schlüssel in der Datei, steht er gedimmt mit „—“.
- **Berechnet** (eigene Gruppe, nur wenn ableitbar): Pixel scale (″/px), Field of view (′ × ′), Total exposure, RA/Dec (h m s / ° ′ ″),
  Local time of `DATE-OBS`. Lässt sich wie jede Zeile anheften; der Tooltip nennt die Formel und die verwendeten Schlüssel.
- **Alle Karten** in Dateireihenfolge: Schlüssel (`--font-mono`, `--text`, 96 px Spalte), Wert (`--font-mono`), Kommentar (`--muted`,
  `--fs-s`, gekürzt, Tooltip voll). `COMMENT`/`HISTORY` zusammengefasst und einklappbar. Bei XISF zusätzlich die Gruppe „XISF properties“.
- Stern-Icon erscheint beim Überfahren und am Fokus; Klick heftet an/ab. Rechtsklick: „Copy value“, „Copy card“.
- Zeilenhöhe `--h-row`, Zebra nicht, Trennlinien nur zwischen den Gruppen.

## Filmstreifen

- Kacheln 72 × 72 (Bild eingepasst, `--canvas`-Hintergrund, `--r`), `--s-8` Abstand, darunter der Dateiname (`--fs-xs`, `--muted`, eine Zeile,
  Mitte gekürzt). Die aktuelle Datei: Rahmen `--accent` (`--focus-w`), Name in `--text`. Rechts „12 / 48“.
- Scrollt mit, sodass die aktuelle Kachel sichtbar bleibt. Noch nicht berechnete Vorschau: `--raised`-Fläche mit Dateiendung.
- Klick öffnet; ←/→ (und Home/End) funktionieren auch, wenn der Fokus im Filmstreifen liegt; kein Umbrechen an den Enden.
- Die Kacheln sind virtualisiert: nur die im Fenster (mit Rand) gibt es als Elemente, nur für sie werden Vorschaubilder erbeten. Kein Scrollbalken
  (Mausrad und Tasten scrollen), damit die Höhe `--filmstrip` reicht. Datei ohne lesbares Bild: Warnzeichen in `--danger` auf der `--raised`-Fläche.
- Rechts bleibt „12 / 48“ stehen (scrollt nicht mit) mit einem Chevron-Knopf: er klappt den Streifen auf eine `--h-row` hohe Leiste (nur Position
  und Knopf) zusammen; die Wahl steht in `settings.json` (`filmstripOpen`). Fehlerzustand im Bild nennt ←/→, wenn der Ordner weitere Dateien hat.
- Beim Blättern bleibt die Ansicht (Zoom, Ausschnitt) stehen, wenn das nächste Bild dieselbe Größe hat; sonst Fit.
- Eine Meldung, die kein Bildfehler ist (Einstellungen ließen sich nicht speichern), steht für 8 s rechts in der Statusleiste in `--warning`.

## Vollbild-Präsentation

- `F` (Windows und Linux auch `F11`) oder **Present** (Toolbar, am Mac auch View > Present): Fenster geht in den Vollbildmodus des Systems (am Mac der eigene Space),
  Toolbar, Panel, Filmstreifen und Statusleiste verschwinden, der Bildbereich wird schwarz (`--present-bg`, in jeder Erscheinung)
  statt `--canvas`, das Bild passt sich der neuen Größe an (Fit folgt, ein gezoomter Ausschnitt bleibt). Ohne Bild tut `F` nichts.
- Info-Zeile bleibt, wenn sie an war (unten mittig, `--fs-text`, Plakette wie sonst); die Zoom-Plakette entfällt. ←/→ blättert,
  Zoom per Taste, Rad und `0` funktioniert weiter. `P` tut nichts (das Panel ist ohnehin weg), `I` schaltet die Info-Zeile.
- Mausbewegung blendet für 2 s oben mittig eine schmale Plakette mit Zurück, „12 / 48“, Weiter und **Exit** ein (alles klickbar; sie bleibt, solange der
  Zeiger auf ihr ruht); danach verschwindet sie samt Mauszeiger. Beim Start zeigt sie sich einmal 2 s lang.
- Panel und Filmstreifen bleiben eingehängt und werden nur ausgeblendet, damit Filter, aufgeklappte Zeilen und Scrollposition nach dem
  Beenden noch da sind.
- Esc oder `F` beendet: das vorige Layout kommt zurück, das Fenster verlässt den Vollbildmodus – war es schon vorher im Vollbild, bleibt es
  dort und nur die Bedienflächen kommen zurück.
- Verlässt das System den Vollbildmodus selbst (grüner Knopf, Ctrl+Cmd+F), endet die Präsentation mit (Fenster-Resize wird geprüft). Jeder
  Wechsel wartet, bis das Fenster wirklich angekommen ist (die macOS-Animation läuft nach `setFullscreen` weiter), und Resizes während
  des eigenen Wechsels zählen nicht als Ausstieg des Systems.
- Tastaturfokus: am Mac nimmt das Fenster dem Web View beim Verlassen des Vollbilds den Fokus (alle Tasten tot bis zum Klick). Die Rust-Seite
  (`app/src-tauri/src/focus.rs`) gibt ihn zurück, sobald die Resizes des Hauptfensters 200 ms ruhen – ohne Fenster-Capability, auch für das
  Vollbild über den grünen Knopf.
- Hilfe und About öffnen sich über der Präsentation (`F1`, `?`); Esc schließt zuerst sie, erst das nächste Esc die Präsentation.

## Vergleich

Zwei Bilder gegeneinander ansehen (vorher/nachher, zwei Nächte, Fokus, Nachführung), nebeneinander oder abwechselnd an derselben Stelle.
Ohne Vergleichsmodus ändert sich am Bildbereich nichts: kein zweiter Bereich, keine zusätzliche Anfrage ans Backend.

- **Ein- und Ausstieg:** `C`, der Schalter **Compare** in der Toolbar (links von **Present**) oder am Mac View > Compare. Esc beendet den
  Vergleich. Der Esc-Weg ist innen nach außen: Hilfe/About zuerst, dann der Vergleich, dann die Präsentation. `B` schaltet das Blinken
  (siehe unten) und startet den Vergleich dabei, wenn er noch aus ist. Ein Ordner mit nur einer Datei hat kein zweites Bild: dann bleibt
  der Vergleich aus und die Statusleiste nennt es als Hinweis.
- **Das Bild A** ist das Bild, das ohnehin gezeigt wird (Panel, Header und Info-Zeile gehören ihm). **Das Bild B** kommt aus dem
  Filmstreifen. Wege, B zu wählen: mit dem Fokus auf einer Kachel **Shift+Enter** (reiner Enter öffnet die Datei wie ein Klick); das
  **Kontextmenü** der Kachel (Rechtsklick, Menütaste, Shift+F10) mit dem Eintrag **Compare with this** (für die Kachel von A
  öffnet es nicht, A mit sich selbst zu vergleichen zeigt nichts; beim Öffnen bekommt der Eintrag den Fokus, Esc schließt das Menü und gibt der Kachel
  den Fokus zurück, ohne den Vergleich zu beenden, Tab schließt es und geht von der Kachel aus weiter); am Mac zusätzlich **Option+Klick**. Alt+Klick gibt es unter Windows und Linux nicht: dort belegen es Fenstermanager
  (KDE, Xfce) für das Verschieben, und die Tastatur hätte sonst keinen Weg. Jeder Weg startet den Vergleich, wenn er aus ist. Ohne Wahl
  ist B die nächste Datei des Ordners, am Ende des Ordners die vorige. ←/→ blättert weiter nur A; B bleibt, bis eine andere Kachel
  gewählt wird, auch wenn A aus einem anderen Ordner geöffnet wird (B hat dann keine Kachel im neuen Streifen, die Marke „B“ fehlt;
  Esc beendet den Vergleich). Die Kachel von B trägt eine Marke „B“ und einen Rahmen (`--focus-w`) in `--text` (der Rahmen von A bleibt `--accent`).
- **Nebeneinander (Standard):** der Bildbereich teilt sich in zwei gleich große Flächen (je die Hälfte minus die halbe Linie), dazwischen eine
  Linie `--hairline` in `--line`. Jede Fläche hat oben links eine kleine Plakette (`--s-4` × `--s-8` Innenabstand) mit
  Buchstabe (halbfett) und Dateiname („A · M31_L_0012.fits“, Mitte gekürzt); sie fängt keine Mauszeiger-Ereignisse ab.
- **Gekoppelt:** beide Flächen zeigen denselben Maßstab und denselben Bildpunkt an derselben Stelle der Fläche. Zoom und Pan wirken in
  beiden Flächen, gleich in welcher man sie macht. Bilder unterschiedlicher Größe sitzen mit dem **linken oberen Pixel** aufeinander; das
  kleinere endet früher, der Rest ist `--canvas`. **Fit** passt das größere der beiden ein, das Ziehen hält von beiden mindestens
  48 px im Fenster. Beim Wechsel zwischen Nebeneinander und Blinken bleibt der Bildpunkt in der Mitte der Fläche stehen (bei Fit passt
  Fit neu ein).
- **Gleiche Ansicht, eigene Statistik:** Auto, Linked, Kanalwahl und Debayer gelten für beide Bilder; jedes Bild rechnet seinen eigenen
  Auto-Stretch aus seinen eigenen Statistiken (zwei Nächte mit verschiedenem Himmelshintergrund bleiben so vergleichbar „gut gestreckt“).
  Panel (Histogramm, Header) und Info-Zeile zeigen immer A.
- **Blinken:** `B` oder der Schalter **Blink** in der Vergleichsleiste. Beide Bilder liegen in **einer** Fläche übereinander an
  derselben Stelle und derselben Ansicht; es ist abwechselnd A und B sichtbar. Beide Kacheln sind schon gezeichnet, das Umschalten
  ist ein Sichtbarkeitswechsel ohne Wartezeit. Eine Plakette oben links nennt, welches Bild gerade steht („A · Name“, „B · Name“). Das
  Intervall (Zeit je Bild) steht auf 1,0 s und lässt sich zwischen 0,5 und 2 s in einem kleinen Popover einstellen (Regler mit Zahl,
  Schritt 0,1 s). **Leertaste** hält das Blinken an und lässt es weiterlaufen (Plakette: „· held“); beim Anhalten bleibt das gerade
  sichtbare Bild stehen. Höchstens zwei Wechsel je Sekunde, also unter der Grenze für Blitzreize.
- **Vergleichsleiste** (Plakette oben rechts unter den Namensplaketten: `--s-16` + `--h-btn` + `--s-8` vom oberen Rand): Segment **Side by side | Blink**, im Blinken zusätzlich der
  Haltknopf („Hold“ / „Resume“) und das Intervall („1.0 s“, Klick öffnet das Popover), rechts **Exit**. In der Präsentation erscheint sie
  mit der Leiste des Mauszeigers (2 s); die Positionsleiste sitzt oben mittig und stört sie nicht.
- **Statusleiste:** im Vergleich steht vor dem Pixelwert das Bild unter dem Mauszeiger („A“ oder „B“); Größe, Bittiefe und Farbe der
  linken Hälfte sind dann die dieses Bildes. Im Blinken zählt das gerade sichtbare Bild.
- **Präsentation:** der Vergleich funktioniert dort genauso (nebeneinander oder Blinken); die Statusleiste ist weg, also auch der
  Pixelwert. `B`, `C` und Leertaste gelten weiter.
- **Fehler:** lässt sich B nicht lesen, steht in der Fläche von B derselbe Fehlerzustand wie sonst (Icon, ein Satz, Dateiname); A bleibt
  bedienbar, und eine andere Kachel setzt ein neues B. Das vorige B ist dann weg (auch im Backend und im Cache), die Fläche zeigt keinen
  Rest davon. Ein Zeichenfehler von B steht in der Statusleiste neben dem von A.
- **Barrierefreiheit:** die Flächen sind je ein `img` mit Buchstabe, Dateiname und Größe; Blinken beginnt nie von selbst (nur auf
  `B` oder den Schalter); ein Wechsel meldet sich nicht per `aria-live` (das wäre bei 1 s ein Dauerrauschen).

## Zustände und Zugänglichkeit

- **Fokus:** Ring `--accent` (`--focus-w`, Abstand `--focus-offset`) an jedem bedienbaren Element; keine Fokusfalle im Bildbereich (Tab verlässt ihn).
- **Kontraste** wie Carbon: Text ≥ 4,5:1 auf allen Flächen, Control-Ränder (`--line-strong`) ≥ 3:1. Neue Farben werden vor dem Einbau
  gemessen.
- Zustände nie nur über Farbe: aktiv = Fläche + Schriftfarbe (+ `aria-pressed`), angeheftet = eigene Gruppe + Fläche, Fehler = Symbol + Text.
- `prefers-reduced-motion`: keine Übergänge beim Ein-/Ausklappen und beim Blättern. Übergänge sonst `--dur-fast` mit `--ease`.
- Der Mauszeiger bleibt über Bedienelementen der Pfeil (Desktop-Werkzeug); die Hand gibt es nur über Links.
- Screenreader: Bildbereich als `img` mit Dateiname und Größe; Histogramm als Bild mit Textalternative (Schwarz-/Weißpunkt); Filmstreifen als Liste.

## Hilfe in der App

Markdown-Seiten unter `app/src/docs/pages/` (Kopf `title`, `group`, `order`; der Dateiname ist der Slug), Ansicht im selben
Design, erreichbar über **Help**: am Mac im Menü Help, sonst über `?` in der Toolbar; `F1` und `?` öffnen sie überall. Jede Funktion bringt
ihre Seite mit.

- **Überlagerung, kein zweites Fenster** (anders als bei Planets): die Hilfe deckt das Fenster ab, das darunterliegende ist `inert`. So
  braucht sie keine Fensterrechte, funktioniert im Vollbild und teilt Theme und Zustand. Links Seitenliste nach `group`, sortiert nach
  `order`, mit Suche; rechts der Text. Esc schließt (zuerst ein gefülltes Suchfeld leeren), die Kopfzeile hat **About** und **Close**.
- **Markdown** rendert `marked`; rohes HTML wird als Text gezeigt, Bilder werden nicht geladen, Links sind Seitenlinks (`[Text](slug)`)
  oder `https://`-Adressen, die der Browser öffnet.
- **About-Dialog:** Name, Version (aus `package.json`, vom Release gegen `Cargo.toml` und `tauri.conf.json` geprüft), Lizenz
  GPL-3.0-or-later mit Link, Quellcode (`SOURCE_URL` in `app/src/logic/about.ts`, die einzige Stelle) und **Third-party licenses**
  (`third-party-licenses.html`, von `pnpm gen:licenses` vor `tauri dev` und `tauri build` geschrieben). Am Mac öffnet ihn App > About
  Siderea Show, sonst der Button **About** in der Hilfe. Das Fehlerformular nennt ihn als Fundort der Version. Darunter eine Zeile
  **Updates**: der Button **Check for Updates…** und das Häkchen **Check for updates automatically** (Standard an, im `localStorage`
  gemerkt); die Antwort einer von Hand ausgelösten Prüfung steht darunter (*Siderea Show is up to date.* in `--text`, *No update
  information could be fetched…* in `--warning`). Findet **Check for Updates…** eine neuere Version, schließt About und der Update-Dialog öffnet sich sofort, auch über der Hilfe (unter Windows und Linux öffnet sich About aus der Hilfe, die darunter offen bleibt); eine Version, die die Prüfung beim Start findet, während About offen ist, wartet, bis About geschlossen wird.

### Update-Dialog (SIDSHOW-19)

`app/src/components/UpdateDialog.vue`, modal wie der About-Dialog: der Dialog-Baustein (`.scrim`, `.dialog`, Breite `--w-dialog`). Er erscheint,
wenn die Prüfung beim Start (fünf Sekunden nach dem Fenster, höchstens einmal am Tag) oder **Check for Updates…** eine neuere Version findet. Eine
Prüfung beim Start, die nichts findet oder scheitert (solange das Repository privat ist, antwortet die Release-Adresse mit 404), bleibt stumm.

- Kopf: „Siderea Show ‹Version› is available“ (`--fs-l`), darunter „You have version ‹aktuelle›.“ in `--muted`.
- „What’s new“ (`--fs-s`, `--muted`) und darunter die Release-Notes als reiner Text in einem Feld (`--field`, Umriss `--line-strong`,
  höchstens 220 px hoch, scrollt, per Tab erreichbar); nie als HTML gedeutet. Ohne Notes steht „This release has no notes.“ in `--muted`.
- Fuß, rechtsbündig: **Skip This Version** (ghost, ganz links), **Later** und **Install and Restart** (Hauptschaltfläche in `--accent`,
  beim Öffnen fokussiert). Esc heißt Later; Tab bleibt im Dialog.
- Zustände: *Installation kann sich nicht selbst ersetzen* (`.deb`, portables ZIP): Install and Restart gesperrt, dazu eine Hinweiszeile
  (`--accent-soft`, Streifen links in `--accent`, `--focus-w` breit) mit der Adresse der Release-Seite. *Installiert gerade*: alle Schaltflächen gesperrt,
  darüber „Downloading… ‹n› %“ mit Balken (`--s-6` hoch) in `--accent` auf `--raised`, bei unbekannter Größe „Downloading…“. *Fehler*: dieselbe
  Hinweiszeile mit dem Text, die Schaltflächen sind wieder frei.
- Reihenfolge: Findet die Prüfung beim Start eine Version, während die Hilfe oder About offen ist, erscheint der Update-Dialog erst nach dem Schließen; von **Check for Updates…** gefunden, erscheint er sofort, über der Hilfe (About schließt für ihn; `offeredManually` im Controller, `updateDialogVisible()` in `state.ts`; die Hilfe ist dann `inert`). **Check for Updates…** (Menü, About-Button) läuft auch bei offener Hilfe oder offenem About; solange der Update-Dialog offen ist, nicht. Solange er offen ist (auch verdeckt),
  erreichen weder Tastenkürzel noch Menüleiste das Fenster dahinter (`overlayOpen()` in `state.ts`).
- Eingänge: **Check for Updates…** im Menü Siderea Show (Mac) und im About-Dialog (alle Systeme).
