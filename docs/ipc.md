# IPC: Commands zwischen Fenster und Rust

Die Tauri-Shell (`app/src-tauri/src/lib.rs`) ist dünn: Ein Command übersetzt Argumente, ruft `show_session::Session` auf und verpackt
das Ergebnis. Die Formen (`app/src-tauri/src/dto.rs`, Gegenstück `app/src/types.ts`) sind der Vertrag mit dem Frontend. Alle
JSON-Felder sind **camelCase**. Spätere Tickets erweitern die Liste (Header, Histogramm, siehe die Schnittstellen im Plan).

**Fehler:** Ein fehlgeschlagenes Command lehnt mit einem **Text** ab, einem verständlichen englischen Satz (`show_io::Error`,
`SessionError`), den das Fenster anzeigt. Eine kaputte Datei führt nie zu einem Panic.

## Commands

| Command | Argumente | Ergebnis |
|---|---|---|
| `open_path` | `path: string, epoch: number, requestId: number` | `DocumentDto` |
| `open_index` | `index: number, epoch: number, requestId: number` | `DocumentDto` |
| `folder` | – | `FolderDto` |
| `thumbnail` | `index: number` | **Binär:** leer, 8 Nullbytes oder Breite, Höhe + RGBA (siehe unten) |
| `request_thumbnails` | `start: number, end: number` | – |
| `get_settings` | – | `SettingsDto` |
| `set_settings` | `settings: SettingsDto` | – (schreibt `settings.json`) |
| `select_hdu` | `hdu: number, plane: number, epoch: number, requestId: number` | `DocumentDto` |
| `render_view` | `request: ViewRequestDto` | **Binär:** `outW · outH · 4` Bytes RGBA, oberste Zeile zuerst |
| `pixel_at` | `x: number, y: number` (Bildkoordinaten, Dezimalwerte) | `PixelDto` oder `null` |
| `get_stretch` | – | `StretchDto` oder `null` ohne Bild |
| `set_stretch_mode` | `mode: "autoStf" \| "linear" \| "asinh" \| "log"` | `StretchDto` |
| `take_opened_files` | – | `string[]` (bis SIDSHOW-16 immer leer) |

**Neueste Anfrage zählt:** `open_path`, `select_hdu` und `render_view` tragen `epoch` (je Seitenladen eindeutig, das Fenster nimmt `Date.now()`)
und `requestId` (zählt je Art von Anfrage innerhalb der Epoche hoch). Ist beim Start oder vor dem Einsetzen schon eine neuere Anfrage
derselben Art eingetroffen, endet die ältere mit dem Fehler `"superseded"` (das Fenster ignoriert ihn); eine ältere Öffnung wird nicht
eingesetzt. Eine neue Epoche (Neuladen der Seite, Cmd+R, Vite-Reload) setzt den Zähler zurück: `requestId` 1 der neuen Epoche gilt
wieder, Anfragen der alten Epoche, die noch laufen, werden verworfen (`app/src-tauri/src/latest.rs`).

`open_index` zählt wie `open_path` zur selben Art von Anfragen: die neueste gewinnt, eine ältere wird weder eingesetzt noch (wenn sie noch nicht
begonnen hat) dekodiert.

Dazu das Event `thumbnail-ready` (Nutzlast `{ index, failed }`) und das Event `menu-action` (Nutzlast: Id des Menüeintrags, nur macOS), Ids siehe `app/src/logic/commands.ts`.

### `open_path`

Öffnet eine Datei und zeigt das **erste Bild**. Dekodiert außerhalb der Sperre (`spawn_blocking`); die Session wird nur zum Austauschen
gesperrt. Schlägt es fehl, bleibt das vorige Bild in der Session offen, das Fenster zeigt den Fehlerzustand.

### `select_hdu`

Wechselt auf ein anderes Bild der geöffneten Datei oder auf eine andere Ebene eines Würfels (`plane` zählt ab 0, für Nicht-Würfel 0).
Ein Stretch außer Auto-STF bleibt erhalten; Auto-STF rechnet für das neue Bild neu.

### `open_index`, `folder`

`folder` liefert die Dateien des Ordners der offenen Datei (nur unterstützte Endungen, nicht rekursiv, ohne versteckte Dateien und die
macOS-Begleitdateien `._…`, **natürlich sortiert**: `Light_2` vor `Light_10`, Groß-/Kleinschreibung egal) und die Position der aktuellen:
`FolderDto { index, files: [{ path, fileName }] }`. Ohne offene Datei ist die Liste leer.

`open_index(i)` öffnet die Datei an Position `i` (das Fenster rechnet `i` aus `folder.index ± 1` selbst, es gibt kein Umbrechen am Ende). Die
Position wandert auch dann, wenn die Datei kaputt ist: das Fenster zeigt den Fehlerzustand, der nächste Schritt geht von dort weiter. Eine
Nachbardatei, die beim Vorabladen als kaputt aufgefallen ist, liefert ihren Fehler sofort (ohne neu zu lesen), bis sich die Datei ändert.

### `thumbnail`, `request_thumbnails`, `thumbnail-ready`

`request_thumbnails(start, end)` bittet um die Vorschaubilder der Dateien `start..end` (am Ende des Ordners abgeschnitten). Sie entstehen im
Hintergrund (Auto-STF, lange Kante 160 px, nie vergrößert), die zuletzt erbetenen zuerst; hinter einem Öffnen oder Vorabladen warten sie.
Jedes fertige (oder gescheiterte) Vorschaubild meldet das Event `thumbnail-ready { index, failed }`.

`thumbnail(i)` liefert den Stand als Binärantwort, ohne JSON:

| Antwort | Bedeutung |
|---|---|
| leer (0 Bytes) | noch nicht fertig (oder nicht erbeten) |
| genau 8 Nullbytes | die Datei ließ sich nicht lesen: Fehler-Marke zeigen |
| `u32 LE width`, `u32 LE height`, dann `width · height · 4` Bytes RGBA | das Vorschaubild, oberste Zeile zuerst |

Bis zu 512 Vorschaubilder bleiben im Speicher (LRU); ein verdrängtes ist wieder „leer“ und wird mit `request_thumbnails` neu erbeten.
Ein Vorschaubild dekodiert die Datei, zeichnet und lässt das Bild wieder los. Liegt es schon im Cache, wird das Bild wiederverwendet.

### `get_settings`, `set_settings`

`SettingsDto` (camelCase, auch so in `settings.json`): `pinned: string[]`, `panelOpen`, `panelWidth` (CSS-Pixel, **0 = Standardbreite**),
`filmstripOpen`, `infoLine`, `stretchMode`, `theme`. `set_settings` ersetzt alles und schreibt sofort; das Fenster schickt immer das ganze Objekt.
Die Datei liegt im App-Config-Ordner (`app_config_dir`, auf dem Mac `~/Library/Application Support/de.kuhlmay.siderea.show/settings.json`),
wird atomar geschrieben (temporäre Datei + Umbenennen). Fehlt sie oder ist sie kaputt (kein JSON, falscher Typ), gelten die Standardwerte und die
Datei bleibt unangetastet, bis zum nächsten Speichern. Unbekannte Felder werden ignoriert, fehlende bekommen den Standardwert. Das Panel
(offen/Breite) liest das Fenster vor dem ersten Zeichnen aus den Einstellungen statt aus `localStorage`.

### `render_view`

Der sichtbare Ausschnitt in **Gerätepixeln** (Rendern: `docs/rendering.md`). `ViewRequestDto`:

| Feld | Bedeutung |
|---|---|
| `requestId` | zählt je Anfrage hoch; ist beim Start schon eine neuere eingetroffen, endet die Anfrage sofort mit dem Fehler `"superseded"` (das Fenster ignoriert ihn) |
| `x0`, `y0` | Bildkoordinate am linken oberen Ausgabepixel |
| `scale` | Ausgabepixel je Bildpixel (1 = 100 %) |
| `outW`, `outH` | Größe der Ausgabe in Gerätepixeln |
| `channel` | optional: `rgb` (Standard), `red`, `green`, `blue`, `luminance` |

Die Antwort hat **keinen Kopf**: Breite und Höhe kennt das Fenster aus der Anfrage. Gewählt wurde die IPC-Antwort statt eines eigenen
URI-Schemas, Messung und Begründung in `docs/gui-toolkit.md`. Pixel außerhalb des Bildes sind transparent (Alpha 0).

### `pixel_at`

Die Werte des Bildpixels, das den Punkt enthält. `PixelDto`: `x`, `y` (Bildpixel, ganzzahlig), `raw` (physikalische Werte je Kanal,
bei Ganzzahldaten die **Kamera-ADU**, auch bei 16 Bit mit BZERO 32768) und `norm` (derselbe Wert auf 0…1 des Anzeigebereichs).
Nicht endliche Werte kommen als `null`.

### `set_stretch_mode`

| Modus | Parameter |
|---|---|
| `autoStf` | `auto_stf` aus den Statistiken des Bildes (gekoppelt) |
| `linear` | Datenbereich: Schwarz = Minimum, Weiß = Maximum (`StretchParams::linear_from_stats`) |
| `asinh` | Datenbereich wie Linear, Stärke `DEFAULT_ASINH_STRENGTH` = 50 (der Regler kommt mit SIDSHOW-12) |
| `log` | Datenbereich wie Linear, fester Faktor 1000 |

Die Stretch-Tabellen werden nur bei einer Änderung neu gebaut, nicht bei jedem Rendern.

## DTOs

- **`FolderDto`:** `index`, `files` (`path`, `fileName`).
- **`SettingsDto`:** siehe `get_settings`.

- **`DocumentDto`:** `path`, `fileName`, `format` (`FITS`, `XISF`, …), `hdus` (nur Bild-HDUs: `index`, `name`, `width`, `height`, `depth`),
  `hdu` (Index des angezeigten Bildes), `plane`, `planeCount` (Ebenen eines Würfels, sonst 1), `image`, `stretch`.
- **`ImageDto`:** `width`, `height`, `channels` (1 oder 3), `bitsPerSample`, `floatingPoint`, `cfa` (`"RGGB"` … oder `null`), `nonlinear`.
- **`StretchDto`:** `mode` (`autoStf`, `linear`, `asinh`, `log`, `manual`), `strength` (nur Asinh), `linked`, `black`, `mid`, `white` (je drei Werte).

## Nebenläufigkeit

Die Session liegt hinter einem `Mutex` im Tauri-State, der nur für einen Zeigertausch oder -klon gehalten wird: Dekodieren (`Loaded::load`,
`Loaded::select`), Rendern, Stretch-Tabellen (`Loaded::with_stretch_mode`) und das Pixel-Auslesen laufen auf einem **Schnappschuss**
(`Arc<Loaded>`, `Session::snapshot`) außerhalb der Sperre. Kein Command wartet auf ein anderes, und alle Commands, die die Session anfassen,
sind `async` (`spawn_blocking` für die rechnenden), blockieren also nie den Hauptthread. `set_stretch_mode` setzt sein Ergebnis nur ein, wenn
noch dasselbe Bild offen ist (`Session::replace_if_current`), sonst `"superseded"`. Das Fenster nimmt nur die Antwort der neuesten Anfrage an
(`app/src/logic/latest.ts`). `pixel_at` ist billig und wird im Fenster gedrosselt: höchstens eine Anfrage gleichzeitig, danach nur der letzte Mauspunkt.

**Panic und Abbruch:** Das Release-Profil bricht bei einem Panic ab (`panic = "abort"`, wie in Planets). Kein Command-Pfad entpackt mit
`unwrap`/`expect`; dass eine kaputte Datei die App nicht beendet, hängt daran, dass die Leser Fehler zurückgeben statt zu paniken.

**Nach einem Fehler:** Schlägt `open_path` oder `open_index` fehl, bleibt das vorige Bild in der Session offen, das Fenster zeigt aber kein
Dokument, sondern den Fehlerzustand. Der Ordner und die Position gehören dem `Library`-Objekt (`crates/session/src/library.rs`), nicht dem Bild:
sie wandern auch bei einem Fehler zur angefragten Datei, so lässt sich über eine kaputte Datei hinweg weiterblättern.

**Library neben der Session:** `AppState` hält die Session (das Bild auf dem Schirm) hinter dem kurzen Mutex und die `Library` (Ordnerliste, Cache,
Vorabladen, Vorschaubilder) daneben. Die `Library` synchronisiert sich selbst und hält ihre Sperren nie über ein Dekodieren. Ein Öffnen läuft in drei
Schritten: `Library::scan` und `Library::load` (langsam, außerhalb jeder Sperre; `load` liefert das Bild aus dem Cache, wenn die Datei unverändert ist),
dann unter der Session-Sperre die Prüfung „noch die neueste Anfrage?“, `Session::install_shared` und `Library::arrive` (Position setzen,
Nachbarn ±1 zum Vorabladen vormerken, nur Speicherarbeit). Eine überholte Anfrage ändert deshalb weder das Bild noch die Position.

**Cache und Vorabladen:** Der Cache hält dekodierte Bilder (Schlüssel: Pfad, HDU, Ebene, Änderungszeit + Größe der Datei), Standard 3 Stück und
höchstens 2 GiB Samples; es fliegt das am längsten unbenutzte Bild, das Bild der offenen Datei nie. Ein Hintergrund-Thread dekodiert die
Nachbarn (der in Blätterrichtung zuerst) und trägt sie nur in den Cache ein, nie in die Session. Zieht der Nutzer weiter, werden nicht
begonnene Nachbarn verworfen und ein gerade fertig werdender, der kein Ziel mehr ist, weggeworfen (ein Dekodieren lässt sich nicht
unterbrechen). Öffnet der Nutzer eine Datei, die gerade vorgeladen wird, wartet er auf dieses Ergebnis, statt ein zweites Mal zu dekodieren.
Ein Öffnen hat Vorrang vor Vorabladen und Vorschaubildern. Eine als kaputt erkannte Nachbardatei wird mit Fehlertext und Dateistempel
gemerkt und nicht erneut gelesen.

**Nur lesend:** Die Session und die Library lesen Dateien und Ordner und schreiben nie hinein; die einzige geschriebene Datei ist
`settings.json` im App-Config-Ordner (`crates/session/src/library.rs`, Test `browsing_prefetching_and_thumbnails_never_write_into_the_folder`).

**Würfel:** Eine Tiefe von 3 gilt immer als RGB; ein Würfel aus drei Ebenen (z. B. drei Schmalband-Aufnahmen) bekommt deshalb keinen Ebenen-Regler.
