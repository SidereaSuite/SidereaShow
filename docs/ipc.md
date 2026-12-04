# IPC: Commands zwischen Fenster und Rust

Die Tauri-Shell (`app/src-tauri/src/lib.rs`) ist dünn: Ein Command übersetzt Argumente, ruft `show_session::Session` auf und verpackt
das Ergebnis. Die Formen (`app/src-tauri/src/dto.rs`, Gegenstück `app/src/types.ts`) sind der Vertrag mit dem Frontend. Alle
JSON-Felder sind **camelCase**. Spätere Tickets erweitern die Liste (Header, Histogramm, siehe die Schnittstellen im Plan).

**Fehler:** Ein fehlgeschlagenes Command lehnt mit einem **Text** ab, einem verständlichen englischen Satz (`show_io::Error`,
`SessionError`), den das Fenster anzeigt. Eine kaputte Datei führt nie zu einem Panic.

## Commands

| Command | Argumente | Ergebnis |
|---|---|---|
| `register_page` | – | `number`: die Epoche dieses Seitenladens (zählt je Aufruf hoch, siehe unten) |
| `open_path` | `path: string, epoch: number, requestId: number` | `DocumentDto` (ein Ordner öffnet sein erstes Bild, siehe unten) |
| `open_index` | `index: number, folderGen: number, epoch: number, requestId: number` | `DocumentDto` (Pfeiltasten, Home/End, Klick auf eine Kachel) |
| `folder` | – | `FolderDto` |
| `thumbnail` | `index: number, folderGen: number` | **Binär:** leer, 8 Nullbytes oder Breite, Höhe + RGBA (siehe unten) |
| `request_thumbnails` | `start: number, end: number, folderGen: number` | – |
| `get_settings` | – | `SettingsDto` |
| `set_settings` | `settings: SettingsDto` | – (schreibt `settings.json`) |
| `select_hdu` | `hdu: number, plane: number, epoch: number, requestId: number` | `DocumentDto` |
| `render_view` | `request: ViewRequestDto` | **Binär:** `outW · outH · 4` Bytes RGBA, oberste Zeile zuerst |
| `pixel_at` | `x: number, y: number` (Bildkoordinaten, Dezimalwerte) | `PixelDto` oder `null` |
| `compare_open` | `index: number, folderGen: number, epoch: number, requestId: number` | `CompareDto`: legt die Datei in den zweiten Platz des Vergleichs (siehe „Vergleich“) |
| `compare_close` | `epoch: number, requestId: number` | – (leert den zweiten Platz) |
| `render_view_b` | `request: ViewRequestDto` | **Binär:** wie `render_view`, für das zweite Bild |
| `pixel_at_b` | `x: number, y: number` | `PixelDto` oder `null` (zweites Bild) |
| `get_view_state` | – | `ViewStateDto` oder `null` ohne Bild |
| `set_auto_stretch` | `on: boolean` | `ViewStateDto` |
| `set_linked` | `on: boolean` | `ViewStateDto` |
| `set_channel_view` | `view: "rgb" \| "red" \| "green" \| "blue" \| "luminance"` | `ViewStateDto` |
| `set_debayer` | `enabled: boolean, pattern?: "RGGB" \| "BGGR" \| "GRBG" \| "GBRG"` | `ViewStateDto` |
| `get_histogram` | `kind: "input" \| "display"` | `HistogramDto` oder `null` ohne Bild |
| `get_header` | – | `HeaderDto` oder `null` ohne Bild |
| `export_suggestion` | `format: "png" \| "jpeg"` | `string` oder `null` ohne Bild: Pfad, mit dem der Speichern-Dialog beginnt |
| `set_export_enabled` | `enabled: boolean` | – (schaltet die Export-Einträge des File-Menüs am Mac; sonst ohne Wirkung) |
| `export_view` | **Binär** (siehe unten) | `string`: der geschriebene Pfad |
| `copy_view` | **Binär** (siehe unten) | – |
| `take_opened_files` | – | `string[]`: die Pfade, um die das System die App gebeten hat (Finder, Explorer, zweiter Start; `app/src-tauri/src/opening.rs`), ältester zuerst; danach ist die Warteschlange leer. Das Event `files-opened` (ohne Daten) meldet neue Pfade, siehe `docs/opening.md` |
| `update_install_supported` | – | `bool`: ob sich diese Installation selbst ersetzen kann (macOS-App, Windows-Installer, Linux-AppImage ja; Linux-`.deb` und portables Windows-ZIP nein, ebenso jeder Debug-Build; ein AppImage gilt nur, wenn `APPIMAGE` gesetzt ist **und** die Exe im Mount von `APPDIR` liegt, beide aufgelöst; `app/src-tauri/src/update_commands.rs`). Suchen, Laden und Installieren erledigt das Updater-Plugin direkt aus dem Fenster (Schlüssel `plugins.updater` in `tauri.conf.json`, Rechte in `capabilities/updater.json`), siehe `docs/release.md` |

**Neueste Anfrage zählt:** `open_path`, `select_hdu` und `render_view` tragen `epoch` (je Seitenladen eindeutig: das Backend zählt sie mit `register_page` hoch, das Fenster holt sie vor der ersten Anfrage; die Uhr taugt nicht, sie kann zwischen zwei Ladevorgängen zurückgestellt werden)
und `requestId` (zählt je Art von Anfrage innerhalb der Epoche hoch). Ist beim Start oder vor dem Einsetzen schon eine neuere Anfrage
derselben Art eingetroffen, endet die ältere mit dem Fehler `"superseded"` (das Fenster ignoriert ihn); eine ältere Öffnung wird nicht
eingesetzt. Eine neue Epoche (Neuladen der Seite, Cmd+R, Vite-Reload) setzt den Zähler zurück: `requestId` 1 der neuen Epoche gilt
wieder, Anfragen der alten Epoche, die noch laufen, werden verworfen (`app/src-tauri/src/latest.rs`).

`open_index` zählt wie `open_path` zur selben Art von Anfragen: die neueste gewinnt, eine ältere wird weder eingesetzt noch (wenn sie noch nicht
begonnen hat) dekodiert.

Dazu das Event `thumbnail-ready` (Nutzlast `{ index, failed, folderGen }`) und das Event `menu-action` (Nutzlast: Id des Menüeintrags, nur macOS), Ids siehe `app/src/logic/commands.ts`.

### `open_path`

Öffnet eine Datei und zeigt das **erste Bild**. Ist `path` ein **Ordner** (auf das Fenster gezogen, oder vom System übergeben), öffnet es das erste unterstützte Bild darin (natürliche Reihenfolge wie die Dateiliste, ohne Unterordner und versteckte Dateien) und listet diesen Ordner; hat er keines, lehnt es mit „This folder has no image Siderea Show can open.“ ab und lässt Fenster und Ordnerposition, wie sie waren (`open_path_in`, `Library::first_in`). Die Kanalwahl gehört zum Zustand der Ansicht (`set_channel_view`), nicht zur Anfrage. Dekodiert außerhalb der Sperre (`spawn_blocking`); die Session wird nur zum Austauschen
gesperrt. Schlägt es fehl, bleibt das vorige Bild in der Session offen, das Fenster zeigt den Fehlerzustand.

### `select_hdu`

Wechselt auf ein anderes Bild der geöffneten Datei oder auf eine andere Ebene eines Würfels (`plane` zählt ab 0, für Nicht-Würfel 0).
Der Zustand der Ansicht (Auto, Linked, Kanalwahl, Debayer) bleibt; Auto-Stretch und Debayer rechnen für das neue Bild neu.

### `open_index`, `folder`

`folder` liefert die Dateien des Ordners der offenen Datei (nur unterstützte Endungen, nicht rekursiv, ohne versteckte Dateien und die
macOS-Begleitdateien `._…`, **natürlich sortiert**: `Light_2` vor `Light_10`, Groß-/Kleinschreibung egal) und die Position der aktuellen:
`FolderDto { index, folderGen, files: [{ path, fileName }] }`. Ein erneutes `open_path` auf eine Datei, die die Liste nicht kannte (andere Endung), lässt die Generation unverändert, solange sich die Liste nicht ändert. Ohne offene Datei ist die Liste leer.

`folderGen` ist die **Ordner-Generation**: Sie zählt hoch, sobald die Liste ersetzt oder umgeordnet wird (anderer Ordner, eine Datei, die die Liste nicht kannte und einsortiert wurde, ein Neu-Einlesen mit anderem Ergebnis). Ein erneutes Einlesen mit gleicher Liste ändert sie nicht. Ein Index gilt nur zusammen mit der Generation, aus der er stammt. Die Liste wird nur bei `open_path` neu gelesen, nicht bei `open_index`; Dateien, die während des Blätterns dazukommen, erscheinen erst nach dem nächsten `open_path`. Das Fenster ruft `folder` nach jedem `open_path` (auch einem gescheiterten) und bei einem `superseded` der Vorschaubild-Aufrufe auf; beim Blättern ersetzt es nur `index`, bis die Antwort da ist (`browsingTo` in `app/src/state.ts`), damit ein spätes Einlesen die Position nicht zurücksetzt.

`open_index(i, folderGen)` öffnet die Datei an Position `i` **der Liste mit der Generation `folderGen`**; ist der Ordner inzwischen ein anderer (die Generation weicht ab), lehnt der Befehl mit `superseded` ab und das Fenster liest `folder` neu (auch ein überholtes `open_path` im Fenster löst ein neues Einlesen aus, weil das Backend die Datei trotzdem erreicht haben kann). Er öffnet die Datei an Position `i` (das Fenster rechnet `i` aus `folder.index ± 1` selbst, es gibt kein Umbrechen am Ende). Die
Position wandert auch dann, wenn die Datei kaputt ist: das Fenster zeigt den Fehlerzustand, der nächste Schritt geht von dort weiter. Eine
Datei, deren **Inhalt** sich als kaputt erwiesen hat (beim Vorabladen oder bei einem früheren Öffnen), liefert beim Blättern ihren Fehler sofort (ohne neu zu lesen), bis sich die Datei ändert: das Command `open_index` benutzt dafür `Library::load_browsing`. Ein Öffnen über `open_path` (Dialog, Ablegen, „Öffnen mit“) liest die Datei dagegen immer neu (`Library::load`). Ein Lesefehler (Datei nicht erreichbar, Cloud-Platzhalter noch nicht geladen) wird nie gemerkt.

### `thumbnail`, `request_thumbnails`, `thumbnail-ready`

`request_thumbnails(start, end, folderGen)` bittet um die Vorschaubilder der Dateien `start..end` (am Ende des Ordners abgeschnitten). Sie entstehen im
Hintergrund (Auto-STF, lange Kante 160 px, nie vergrößert), die zuletzt erbetenen zuerst; hinter einem Öffnen oder Vorabladen warten sie.
Jedes fertige (oder gescheiterte) Vorschaubild meldet das Event `thumbnail-ready { index, failed, folderGen }`; das Fenster ignoriert ein Event, dessen `folderGen` nicht die von `folder` ist. Hat sich der Ordner seit `folderGen` geändert, lehnen `request_thumbnails` und `thumbnail` mit `"superseded"` ab (das Fenster liest `folder` neu); Aufträge für den verlassenen Ordner, die noch nicht begonnen haben, werden verworfen.

`thumbnail(i, folderGen)` liefert den Stand als Binärantwort, ohne JSON:

| Antwort | Bedeutung |
|---|---|
| leer (0 Bytes) | noch nicht fertig (oder nicht erbeten) |
| genau 8 Nullbytes | die Datei ließ sich nicht lesen: Fehler-Marke zeigen |
| `u32 LE width`, `u32 LE height`, dann `width · height · 4` Bytes RGBA | das Vorschaubild, oberste Zeile zuerst |

Bis zu 512 Vorschaubilder bleiben im Speicher (LRU), die Warteschlange hält höchstens 512 Aufträge (ältere, weit weggescrollte fallen heraus); ein verdrängtes ist wieder „leer“ und wird mit `request_thumbnails` neu erbeten.
**Das Fenster** (`app/src/state.ts`) schickt den Bereich der sichtbaren Kacheln (mit 8 Kacheln Rand) bei jeder Änderung des Bereichs erneut (nicht zweimal hintereinander denselben): das Backend stellt den neuesten Auftrag nach vorn, Kacheln, die wieder ins Bild kommen, werden also vor dem Weggescrollten gemacht. Kacheln mit Fehler-Marke werden wieder erbeten (das Backend versucht einen Lesefehler erneut, eine kaputte Datei nicht). Es hält höchstens 400 Vorschaubilder; zuerst fliegen die, die am weitesten von der Mitte der sichtbaren Kacheln entfernt sind. Ein noch nicht fertiges Bild liest es einmal beim Erbitten (was das Backend schon hatte, wird nicht erneut gemeldet), danach kommt `thumbnail-ready`.

Ein Vorschaubild geht den **billigen Weg** (`crates/session/src/thumbs.rs`): die Datei wird gelesen (`read_image`, Ebene 0 eines Würfels), mit einem Boxmittel auf die Vorschaugröße verkleinert und gezeichnet, dann werden die Samples wieder losgelassen. Es entsteht keine Pyramide, keine Stretch-Tabelle und keine Statistik des ganzen Bildes im Speicher, und der Cache bekommt nichts. Die Statistik für den Auto-STF kommt aus dem Bild **in voller Größe** (dieselbe Stichprobe wie in der Hauptansicht), nicht aus dem verkleinerten: das Mitteln würde das Rauschen und damit die MAD schrumpfen lassen und vor allem die Vorschau heller und härter stretchen als das Bild. Die Normierung (Anzeigebereich, bei Float-Daten 0…Maximum) nimmt ebenfalls das volle Bild; ob ein Bild schon gestreckt ist, wird am vollen Bild entschieden. **Bayer-Rohbilder** (Muster im Header) werden in Farbe gezeichnet: ein 2×2-Block des Mosaiks ist ein Farbpixel, die Vorschau entsteht auf diesem Raster (ein 6248×4176-Mosaik wird 160×106), ohne das Bild zu debayern; die Statistik nimmt die Stichprobe der R-, G- und B-Plätze. Liegt das Bild schon im Cache, wird es für die Vorschau wiederverwendet (derselbe Weg, ab dem verkleinern). Es läuft höchstens ein Hintergrund-Dekodieren zugleich (Vorabladen oder Vorschaubild), ein Öffnen im Fenster hat Vorrang. Ein Vorschaubild, das an einem Lesefehler scheiterte, wird bei der nächsten Anfrage erneut versucht; eines, dessen Datei kaputt ist, nicht.

### `get_settings`, `set_settings`

`SettingsDto` (camelCase, auch so in `settings.json`): `pinned: string[]`, `panelOpen`, `panelWidth` (CSS-Pixel, **0 = Standardbreite**),
`filmstripOpen`, `infoLine`, `autoStretch`, `theme` (`"system"` oder `"redlight"`: Red Light an, Taste `R`, Mac: View > Red Light, Knopf in der Werkzeugleiste; `"system"` folgt dem System. Jeder andere Wert, auch `"dark"`/`"light"` älterer Dateien, gilt wie `"system"`; das Fenster wertet das aus, das Backend speichert den Text unverändert). `set_settings` ersetzt alles und schreibt sofort; das Fenster schickt immer das ganze Objekt.
`autoStretch` (Auto-Stretch an/aus, Standard an) gehört der Ansicht: `set_auto_stretch` schreibt es, `set_settings` übernimmt den Wert aus dem Objekt nicht. Eine alte
Datei mit `stretchMode` wird gelesen (`autoStf` = an, jeder andere Wert = aus) und beim nächsten Speichern ohne das alte Feld geschrieben.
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
| `epoch` | die Epoche des Seitenladens (siehe oben) |

Die Antwort hat **keinen Kopf**: Breite und Höhe kennt das Fenster aus der Anfrage. Gewählt wurde die IPC-Antwort statt eines eigenen
URI-Schemas, Messung und Begründung in `docs/gui-toolkit.md`. Pixel außerhalb des Bildes sind transparent (Alpha 0).

### `pixel_at`

Die Werte des Bildpixels, das den Punkt enthält. `PixelDto`: `x`, `y` (Bildpixel, ganzzahlig), `raw` (physikalische Werte je Kanal,
bei Ganzzahldaten die **Kamera-ADU**, auch bei 16 Bit mit BZERO 32768) und `norm` (derselbe Wert auf 0…1 des Anzeigebereichs).
Nicht endliche Werte kommen als `null`.

### Ansicht: `get_view_state`, `set_auto_stretch`, `set_linked`, `set_channel_view`, `set_debayer`

Show ist ein Viewer: es gibt **nur Auto-Stretch an/aus**. An: `auto_stf` aus den Statistiken des angezeigten Bildes (bei **Linked** ein gemeinsamer Satz für
alle Kanäle, sonst je Kanal). Aus: linear über den Anzeigebereich (Schwarz 0, Weiß 1). Asinh, Log und Manuell bleiben in `show-core`, die Oberfläche kennt sie nicht.

Der **Zustand der Ansicht** (Auto, Linked, Kanalwahl, Debayer) gehört der Session, nicht dem Bild, und bleibt beim Blättern. Zwei Ausnahmen gelten für
ein Bild allein: eine Wahl des Musters für eine Datei ohne Header-Muster, und die Auto-Wahl auf einem **bereits gestreckten Bild** (`Image::nonlinear` oder
ein Float-Bild, das so aussieht): solche Bilder öffnen mit Auto aus, ohne dass der gemerkte Zustand sich ändert; wer dort Auto einschaltet, schaltet es
nur für dieses Bild ein. Die Auto-Wahl (`autoStretch` in `settings.json`) schreibt `set_auto_stretch` selbst, **nach** der Antwort in einer eigenen Aufgabe (die Platte verzögert die Antwort nicht, ein Schreibfehler macht eine gelungene Änderung nicht zum Fehler und wird nur protokolliert); `set_settings` lässt das Feld unberührt. Ein anderes Bild derselben Datei (HDU, Ebene) behält ein gewähltes Muster; eine Auto-Wahl auf einem gestreckten Bild gilt dort nur, wenn das nächste Bild auch gestreckt ist. Schaltet man um, während die nächste Datei gerade eingesetzt wird, gelten für diese die Regeln des neuen Bildes.

`ViewStateDto.imageId` kennzeichnet das Bild auf dem Schirm (ändert sich mit jedem eingesetzten Bild, bleibt bei Ansichtsänderungen). Das Fenster verwirft die Antwort einer Änderung, deren Bild nicht mehr das aktuelle ist (`app/src/logic/viewChange.ts`).

Jedes `set_*` antwortet mit dem ganzen neuen `ViewStateDto`. Wurde die Änderung von einer neueren Änderung oder einer neuen Datei überholt, bevor ihr Bild fertig
war, antwortet es mit `"superseded"`; die Änderung selbst bleibt im Zustand (siehe Nebenläufigkeit). Das Fenster schickt die Änderungen nacheinander in der
Reihenfolge, in der der Nutzer sie macht.

- `set_linked(on)`: gemeinsamer oder je-Kanal-Stretch (nur Farbbilder; bei Mono ohne Wirkung).
- `set_channel_view(view)`: welche Kanäle ein Farbbild zeigt. Ein Mono-Bild zeigt immer seinen Kanal. Die Kanalwahl steckt im Zustand, nicht im
  `ViewRequestDto` von `render_view`.
- `set_debayer(enabled, pattern?)`: schaltet Debayer (`debayer.available` ist wahr, wenn der Header die Datei als Bayer kennzeichnet — `BAYERPAT`, auch mit unlesbarem Wert — oder wenn ein Muster gewählt wurde; eine Mono-Datei ohne Hinweis bekommt die Zeile erst nach einer Wahl, am Mac über View > Debayer Pattern). Hat die Datei ein Muster im Header (`BAYERPAT`, XISF `ColorFilterArray`), debayert die Session beim Laden, solange
  Debayer an ist (Standard). Ohne Header-Muster wählt der Nutzer eines (`pattern`), das Debayer einschaltet und nur für dieses Bild gilt; ein Header-Muster
  hat Vorrang. Beim Umschalten wird aus dem schon dekodierten Mosaik neu abgeleitet, **ohne die Datei erneut zu lesen**. Pyramide und Statistik des
  abgeleiteten Bildes entstehen außerhalb der Sperre; der Statusleisten-Wert und `pixel_at` zeigen dann die Farbwerte des debayerten Bildes.

`get_view_state` liefert denselben Zustand ohne Änderung (das Fenster nutzt es, um nach einem Fehler wieder einzusteigen).

### Vergleich: `compare_open`, `compare_close`, `render_view_b`, `pixel_at_b`

Der Vergleich zweier Bilder (SIDSHOW-20, Oberfläche: `docs/design.md`, „Vergleich“) hat in der Session einen **zweiten Platz**, „B“, neben dem Bild auf dem Schirm („A“).
Gewählt wurden **eigene Commands für B** statt eines `slot`-Parameters an den bestehenden: der Weg ohne Vergleich bleibt Zeile für Zeile derselbe (kein Zweig, kein
zusätzlicher Parameter in `render_view` und `pixel_at`), und B hat eigene „neueste Anfrage zählt“-Zähler, so dass sich das Zeichnen von A und B nie gegenseitig überholt.
Die Ansicht (`set_auto_stretch`, `set_linked`, `set_channel_view`, `set_debayer`) bleibt **eine**: sie gilt für beide Bilder.

- `compare_open(index, folderGen, epoch, requestId)` liest die Datei an Position `index` der Dateiliste mit der Generation `folderGen` (`Library::path_in_generation`; ein Pfad müsste als Text durch die Schnittstelle, den ein Dateiname ohne Unicode nicht übersteht; ein Ordner, der inzwischen ein anderer ist, ist `"superseded"`) und liest sie über die `Library` (ein Bild aus dem Cache kostet nichts, `Library::load_cancellable`), legt sie in den zweiten
  Platz (`Session::set_compare`, unter der Session-Sperre wie der Einsatz eines Bildes: nur die neueste Anfrage füllt den Platz) und merkt sie in der `Library` als
  Vergleichsbild (`Library::mark_compare`). Antwort: `CompareDto { path, fileName, image: ImageDto, imageId }` (Größe und Format des Bildes, wie es gezeigt wird; `imageId`
  zählt je Bild im Platz hoch). Es zählt zur Art „Vergleich“ (`compares` in `AppState`): eine neuere `compare_open` oder `compare_close` überholt eine ältere mit
  `"superseded"`; eine Datei, die sich nicht lesen lässt, lehnt mit ihrem Fehlertext ab und **leert den Platz** (Bild, abgeleitete Ansicht und Schutz im Cache, unter derselben Sperre und nur, wenn keine neuere Anfrage übernommen hat): das Fenster zeigt den Fehler an der Stelle von B, das Backend hält nichts Unsichtbares fest. Der Ordner und die Position der `Library` ändern sich
  nicht, und auch das Vorabladen richtet sich weiter nach A.
- `compare_close(epoch, requestId)` beendet den Vergleich: Platz leeren und Schutz im Cache aufheben (der Cache wird sofort auf seine Grenzen zurückgeschnitten), beides in einem
  Schritt unter der Session-Sperre (`Session::clear_compare_if`) und nur, wenn keine neuere Anfrage der Art „Vergleich“ da ist: ein älteres Close, das ein neueres Open überholt hat
  (schnelles C, C, C), ändert nichts. Ein `compare_open`, der noch unterwegs ist, wird danach nicht mehr eingesetzt. Das Freigeben eines großen Bildes läuft in `spawn_blocking`.
- `render_view_b(request)` und `pixel_at_b(x, y)` sind `render_view` und `pixel_at` für B, mit denselben Formen. `render_view_b` hat einen eigenen Zähler (`renders_b`). Ist der
  Platz leer, lehnt `render_view_b` mit „There is no second image to compare with.“ ab, `pixel_at_b` antwortet `null`.

**B sieht die Ansicht von A.** Der Platz hält nur das dekodierte Bild (`Loaded`). Was man davon sieht (`Shown`: Debayer, Auto-Stretch aus **den eigenen Statistiken von B**, Tabellen)
entsteht beim ersten Zugriff (`Session::compare_snapshot`) für den Zustand dieses Augenblicks und wird gemerkt, solange sich der Zustand nicht ändert. Ändert A die Ansicht
(Auto, Linked, Kanal, Debayer), ist B beim nächsten Zugriff neu abgeleitet (das debayerte Bild und die Tabellen werden dabei wiederverwendet, wo die Änderung sie nicht berührt), so
dass die beiden nie auseinanderlaufen und keine Änderung zwei Dinge anstoßen muss. `render_view_b` prüft nach dem Ableiten noch einmal, ob es überholt wurde, damit angestaute Anfragen keine Kachel mehr zeichnen, die niemand will. Ein Ableiten zugleich: ein Mutex (`compare_derive`) lässt eine gleichzeitige Anfrage
(Zeichnen und Pixelwert) warten, statt das Mosaik zweimal zu debayern. Die Wahl „Auto“ auf einem bereits gestreckten Bild gilt für B nur, wenn B auch gestreckt ist (wie beim
Blättern); ein gewähltes Debayer-Muster gilt für ein einziges Bild und also nicht für B (nur wenn B dasselbe Dokument ist wie A). `ViewStateDto.compareChannels` sagt dem Fenster, wie viele Ebenen B nach einer Änderung hat (3 nach Debayer), ohne dass B dafür abgeleitet wird (`Session::compare_channels`), damit die Statusleiste stimmt.

**Cache und Speicher.** Das Bild von B liegt wie jedes im Cache der `Library` und zählt im Budget (Zahl und Bytes); solange es im Platz liegt, wird es wie das Bild auf dem
Schirm **nie verdrängt** (`Cache::set_compared`, geschützt unter dem Stempel, mit dem es geladen wurde) und ein Vorabladen schiebt es nicht hinaus: `Cache::fits_next_to` zählt
es neben dem Bild auf dem Schirm mit, passt eine Nachbarin nicht daneben, wird sie nicht aufgenommen (bei drei Einträgen bleibt dann für A, B und einen Nachbarn Platz; der
zweite Nachbar fällt weg, wie bisher bei zu wenig Platz). Wird B durch eine andere Datei ersetzt oder der Vergleich beendet, ist das Bild wieder ein gewöhnlicher Eintrag. Das
debayerte Bild von B (`Shown`) zählt, wie das von A, **nicht** zum Cache-Budget, solange es gezeigt wird: bei einem 26-MP-Mosaik kommen während des Vergleichs etwa 420 MB dazu. Der ungünstige Fall sind zwei 60-MP-RGB-Float-Bilder: je rund 720 MB Samples plus Pyramide (etwa ein Drittel), zusammen knapp 1,9 GB im Cache (Budget 2 GiB, beide geschützt, ein Nachbar findet daneben keinen Platz); da die Bilder schon Farbe haben, kommt kein Debayer-Bild dazu. Bayer-Mosaike dieser Größe kosten je zusätzlich das Vierfache des Mosaiks außerhalb des Budgets.

Tests der Commands (`app/src-tauri/src/lib.rs`, die Rümpfe stehen als `compare_open_in`, `compare_close_in`, `render_view_b_in` für `&AppState`): überholtes Close, überholtes Open, Fehler beim Öffnen gibt den Platz und den Schutz frei, ein überholter Fehler lässt den Platz der neueren Anfrage, kein erneutes Dekodieren beim Zeichnen nach einer Ansichtsänderung, überholtes Zeichnen. Tests: `crates/session/src/view.rs` (`the_second_slot_…`, `a_clear_that_is_refused_…`, `both_images_follow_the_same_view_state_…`, `two_callers_asking_…`), `crates/session/src/cache.rs`
(`the_image_compared_with_…`, `a_prefetch_does_not_fit_when_the_compared_…`), `crates/session/src/library.rs` (`the_compared_image_…`, `marking_another_image_…`),
`app/src-tauri/src/dto.rs` (`the_second_image_of_a_comparison_…`).

### `get_header`

Die Karten des angezeigten Bildes (seiner HDU) in Dateireihenfolge und die daraus berechneten Werte. Es wird nichts dekodiert, die Antwort ist billig;
das Fenster fragt nach jedem eingesetzten Bild (Datei, HDU, Ebene) neu. `HeaderDto`:

- `path`, `hdu`: Datei und HDU, zu der der Header gehört (`{ index, name }`: `PRIMARY`, `EXTNAME`, bei XISF die Bild-Id). Das Backend antwortet für das Bild, das es gerade hält; das Fenster verwirft eine Antwort, deren `path` und `hdu.index` nicht zum angezeigten Bild passen (das neuere Bild fragt selbst).
- `cards`: `{ key, value, kind, comment, source }`. `value` ist immer Text: FITS-Schreibweise für Zahlen (`300.0`, `1e-7`), `T`/`F` für Wahrheitswerte,
  Text ohne Anführungszeichen. `kind`: `text`, `int`, `float`, `bool`, `empty`. `source`: `fits`, `fitsCompression` (Z-Karten kachelkomprimierter Bilder),
  `xisfProperty`, `exif`, `file`. `COMMENT` und `HISTORY` kommen als einzelne Zeilen, das Fenster faltet sie. Eine Extension mit `INHERIT = T` bekommt hinter ihren eigenen Karten die des Primär-Headers (`header::inherited_cards`: ohne Struktur- und Skalierungskarten, ohne COMMENT/HISTORY und ohne Schlüssel, die sie selbst hat; ihr `comment` endet auf „inherited from the primary header“), und die berechneten Werte nutzen sie mit.
- `derived`: `{ key, value, kind, formula, sources }` aus `show_io::derive` (`crates/io/src/derived.rs`, rein und einzeln getestet). Ein Wert fehlt, wenn
  eine Eingabe fehlt; es wird nie geraten. Reihenfolge und Formeln:

| `key` | Wert | Formel / Quellen |
|---|---|---|
| `Pixel scale` | `1.41″/px` | 206,265 × Pixelgröße [µm] / Brennweite [mm]. **`XPIXSZ` (und `XPIXELSZ`) ist die Pixelgröße nach dem Binning** (MaxIm DL, N.I.N.A.), das Binning wird nicht noch einmal angewendet. Eine **unbinnte** Größe (`PIXSIZE1`, XISF `Instrument:Sensor:XPixelSize`) wird mit dem Binning (`XBINNING`, XISF `Instrument:Sensor:XBinning`; ohne Angabe 1) multipliziert und nennt es in Formel und Quellen. Brennweite `FOCALLEN`, `FOCAL` oder XISF `Instrument:Telescope:FocalLength` (**Meter**, wird ×1000 genommen). Der Tooltip nennt die Regel |
| `Field of view` | `146.8′ × 98.1′` | Pixel scale × Bildbreite bzw. -höhe / 60 (Größe aus der HDU), dieselben Quellen |
| `Total exposure` | `1h 40m 00s` | `EXPTIME` (sonst `EXPOSURE`) × `NCOMBINE` (sonst `STACKCNT`, sonst 1); bis 60 s als `45 s`, darüber `5m 00s` bzw. `1h 02m 05s` |
| `RA / Dec` | `00h 42m 44s  +41° 16′ 07″` | `RA`/`DEC` (Grad, auch als Text), sonst `OBJCTRA`/`OBJCTDEC` (sexagesimal, RA in Stunden), sonst `CRVAL1`/`CRVAL2` (nur bei `CTYPE1` `RA…` oder ohne `CTYPE1`); RA 0…360, Dec ±90, sonst fehlt der Wert; Minuszeichen U+2212 (auch U+2212 oder ein Halbgeviertstrich im Text zählt als Minus; Text mit anderen Buchstaben als `h m s d` ist kein Winkel). Eine einzelne Zahl in `OBJCTRA` sind Stunden, in `RA` Grad |
| `Local time` | ISO-Zeit in UTC | `DATE-OBS` (oder XISF `Observation:Time:Start`), nur mit Datum **und** Uhrzeit ohne Zeitzone; ein reines Datum in `DATE-OBS` wird mit `TIME-OBS` ergänzt. Tage werden gegen die Monatslänge geprüft (Schaltjahr), die Schaltsekunde 60 gilt nicht |

  `kind` ist `text` oder `utc`. Bei `utc` ist `value` eine UTC-Zeit (`2026-11-21T22:41:07.512Z`): das Backend kennt die Zeitzone des Rechners nicht (keine Datumsbibliothek
  im Kern), das Fenster macht daraus mit `Intl` die lokale Zeit `2026-11-21 23:41` (`app/src/logic/localTime.ts`).

**Anheften:** `SettingsDto.pinned` hält die Schlüssel in Anheft-Reihenfolge, global (nicht je Datei). Berechnete Werte stehen als `derived:<key>` darin
(`derived:Pixel scale`); doppelte Einträge einer von Hand bearbeiteten Datei entfernt das Fenster beim Laden. Ein Schlüssel, den die offene Datei nicht hat, bleibt angeheftet; das Panel zeigt ihn gedimmt mit „—“, die Info-Zeile lässt ihn aus.
`infoLine` schaltet die Info-Zeile im Bild (Taste `I`, Mac: View > Info Line). Beides schreibt das Fenster mit `set_settings`.

### Export: `export_suggestion`, `export_view`, `copy_view` (SIDSHOW-21)

Exportiert wird immer das **ganze Bild in voller Auflösung** (100 %, nicht der sichtbare Ausschnitt), gezeichnet mit dem Zustand der Ansicht auf dem Schirm
(Auto, Linked, Kanalwahl, Debayer) als 8-Bit-sRGB (`Shown::render` mit `x0 = y0 = 0`, `scale = 1`, Größe des Bildes, `app/src-tauri/src/export.rs`).
Der Renderer nimmt höchstens 64 Mio. Pixel; ein größeres Bild antwortet mit seinem Satz. Rendern und Kodieren laufen in `spawn_blocking`.

**Körper von `export_view` und `copy_view`** (Roh-Bytes, kein JSON, damit das Bild der Info-Zeile nicht durch JSON geht): ein `u32` little endian mit der Länge des
JSON-Kopfes, der Kopf `{ path?, format?: "png" | "jpeg", quality?: 1..100, imageId?: number, overlay?: { width, height } }` und, wenn `overlay` da ist, genau `width · height · 4`
Bytes RGBA (gerade, nicht vormultipliziert). Das Fenster baut ihn in `app/src/logic/export.ts` (`packRequest`), Rust liest ihn mit `export::parse_body`; ein
kaputter Körper, eine falsche Länge oder ein Bild über 16384 × 1024 ist ein Fehler, nie ein Panic. `quality` fehlt: 90.

**Wohin geschrieben wird:** nur dorthin, wo die Person es im Speichern-Dialog gewählt hat (`path`). `export_suggestion` liefert nur den **Vorschlag**
`<Name der Datei ohne Endung>-view.png|jpg` im ersten **vorhandenen** Ordner (`is_dir`) aus Bilder, Schreibtisch, Home, der **nicht** der Ordner der geöffneten Datei ist
(sonst nur der Name). Die geöffneten Dateien (das erste Bild und das zweite eines Vergleichs) sind nie ein Ziel (`export_view` lehnt ab, auch bei anderer Schreibweise desselben Pfades). `imageId` ist `ViewStateDto.imageId` des Bildes, für das der Export gewählt wurde: ist beim Ausführen ein anderes Bild auf dem Schirm (Öffnen-mit während der Dialog offen war), lehnt der Export mit „The image changed while the dialog was open. Export again.“ ab, statt unter dem Namen des ersten das zweite zu schreiben. Fehlt dem Pfad die Endung
des Formats, wird sie angehängt; gibt es die Datei mit der angehängten Endung schon, bricht der Export ab (der Dialog hat nur nach dem getippten Namen gefragt). Geschrieben wird unter einem temporären Namen im Zielordner und dann umbenannt; scheitert etwas, bleibt weder ein halbes Ziel noch
die temporäre Datei zurück.

**Vergleich:** Während eines Vergleichs (SIDSHOW-20) exportieren und kopieren beide Commands das **erste Bild** (das Bild der Session), auch wenn der Blink gerade das zweite zeigt.
Das steht auf der Hilfeseite, im Export-Menü und in der Meldung beim Kopieren. **Fehler:** Ein Bild über 64 Mio. Pixel antwortet „The image is too large to export (more than 64 megapixels, or wider or taller than 32768 pixels).“ (ein Streifen-Export ohne diese Grenze ist nicht gebaut); Schreibfehler (Platte voll) und Kodierfehler haben getrennte Sätze; ein Puffer, der nicht
angelegt werden kann (`RenderError::OutOfMemory`), ist ein Fehlersatz statt eines Abbruchs.

**Info-Zeile:** Das Fenster zeichnet das Plättchen (Text, Schrift, Farben der Tokens, Größe nach dem Bild: `overlayStyle`) auf ein kleines Canvas und schickt die
Pixel als `overlay`; Rust mischt es mit Alpha in die linke untere Ecke (Rand = halbe Plättchenhöhe, `Frame::burn`). So funktioniert es bei jeder Bildgröße
(auch bei 60 MP, wo ein Canvas in Bildgröße zu groß wäre) und Rust braucht keine Schrift.

**Zwischenablage:** `copy_view` schreibt das Bild mit `arboard` (`set_image`, macOS, Windows und Linux inkl. Wayland) aus Rust, nicht über die Browser-Zwischenablage:
`navigator.clipboard.write` braucht eine frische Nutzergeste, die nach dem Rendern abgelaufen ist, und WebKitGTK kann keine Bild-Einträge. Das `Clipboard`-Objekt lebt im
`AppState`, weil unter Linux das Programm die Daten ausliefert, solange es läuft. `BSL-1.0` (`clipboard-win`, `error-code`, nur Windows) steht dafür in `deny.toml` und
`about.toml`; die FSF führt sie als GPL-kompatibel.

### `get_histogram`

`kind` `input`: die Werte der Datei auf dem Anzeigebereich, vor dem Stretch; `display`: nach dem Stretch (was der Bildschirm zeigt). Der Kern zählt jedes Pixel
(4096 Bins); die Antwort summiert je 16 Bins zu **256** (`HistogramDto { kind, colour, bins }`, bei Farbbildern `bins` = R, G, B, Luminanz, bei Mono nur
Luminanz), das reicht für die Breite des Panels und hält die Antwort klein. Das Zählen läuft außerhalb der Sperre; es wird je Bild (Input) und je Bild und Stretch
(Display) einmal gemacht und gemerkt. Das Fenster zeichnet die Y-Achse logarithmisch (`log(1 + n)`).

## DTOs

- **`FolderDto`:** `index`, `folderGen`, `files` (`path`, `fileName`).
- **`SettingsDto`:** siehe `get_settings`.

- **`DocumentDto`:** `path`, `fileName`, `format` (`FITS`, `XISF`, …), `hdus` (nur Bild-HDUs: `index`, `name`, `width`, `height`, `depth`),
  `hdu` (Index des angezeigten Bildes), `plane`, `planeCount` (Ebenen eines Würfels, sonst 1), `image`, `view`.
- **`ImageDto`:** `width`, `height`, `channels` (1 oder 3; nach Debayer 3), `bitsPerSample`, `floatingPoint`, `cfa` (`"RGGB"` … oder `null`), `nonlinear`.
- **`ViewStateDto`:** `auto`, `linked`, `channel` (`rgb`, `red`, `green`, `blue`, `luminance`), `channels` (Ebenen des angezeigten Bildes, 1 oder 3),
  `debayer` (`available`: Einzelebenen-Bild, das ein Mosaik sein kann; `enabled`: gerade debayert; `pattern`: Muster aus Header oder Wahl, sonst `null`;
  `fromHeader`; `failed`: Debayer ist an, aber das Farbbild dieses Bildes ist zu groß (mehr als 2^29 Werte, also dreimal das Mosaik über der Grenze der Leser) oder passt nicht in den Speicher, das Mosaik wird gezeigt), `compareChannels` (Ebenen des zweiten Bildes, `null` ohne Vergleich), `black` und `white` (Schwarz- und Weißpunkt des Stretch auf 0…1, je Kanal; ohne Auto 0 und 1).
- **`HistogramDto`:** `kind`, `colour`, `bins` (siehe `get_histogram`).
- **`CompareDto`:** `path`, `fileName`, `image` (`ImageDto`), `imageId` (siehe „Vergleich“).

## Nebenläufigkeit

Die Session hält das Bild auf dem Schirm und den Zustand der Ansicht hinter einer **eigenen kurzen Sperre** (`Session`, alle Methoden `&self`), die nur für einen
Zeigertausch, einen Zeigerklon oder ein paar Feldschreibungen gehalten wird. Dekodieren (`Loaded::load`, `Loaded::select`), Debayer, Pyramide, Stretch-Tabellen, Rendern,
Histogramm und das Pixel-Auslesen laufen auf einem **Schnappschuss** (`Arc<Shown>`, `Session::snapshot`) oder auf dem noch nicht eingesetzten neuen Bild
außerhalb der Sperre. Kein Command wartet auf ein anderes, und alle Commands, die die Session anfassen, sind `async` (`spawn_blocking` für die rechnenden), blockieren
also nie den Hauptthread. Das Fenster nimmt nur die Antwort der neuesten Anfrage an (`app/src/logic/latest.ts`). `pixel_at` ist billig und wird im Fenster gedrosselt:
höchstens eine Anfrage gleichzeitig, danach nur der letzte Mauspunkt.

**Zustand und Version:** Jede Änderung der Ansicht wird **sofort in den gemeinsamen Zustand geschrieben** und zählt eine Version hoch (`Session::begin`); danach wird
außerhalb der Sperre das Bild dazu gebaut und nur eingesetzt, wenn die Version noch dieselbe ist (`Session::commit`). So geht von zwei schnell aufeinanderfolgenden Änderungen
vom selben Schnappschuss keine verloren: die spätere baut auf dem Zustand der früheren auf, und das Bild der früheren wird verworfen (sie antwortet `"superseded"`).
Ein neu dekodiertes Bild setzt `Session::show_if` ein (`wanted` wird vor jedem Ableiten gefragt, ein überholter Open rechnet also kein Debayer mehr): es leitet das Bild außerhalb der Sperre mit dem Zustand **des Augenblicks vor dem Tausch** ab und rechnet neu, wenn sich der
Zustand währenddessen geändert hat; ein Wechsel der Datei zählt die Version ebenfalls hoch, ein überholtes Bild einer Änderung wird deshalb nie über die neue Datei gelegt.
**Speicher:** Das debayerte Bild (drei Ebenen plus Pyramide, etwa das Vierfache des Mosaiks) entsteht auf zwei Wegen. Beim **Öffnen** (Dialog, Ablegen, `open_path`) und beim Einschalten von Debayer entsteht es in der angezeigten `Shown` und zählt **nicht** zum Cache-Budget, solange es angezeigt wird (beim Tausch sind altes und neues Bild kurz beide da); das kostet beim Einsetzen das Debayer (26 MP: rund 100 ms, Release). Der **Prefetch** dagegen debayert die Nachbarn, **bevor** sie in den Cache kommen (`Loaded::with_debayer`): das Bild hängt als `derived` am `Loaded`, `Shown::derive` nimmt es, statt neu zu rechnen, und `Loaded::bytes()` zählt es mit, das Budget sieht also Mosaik und Farbbild zusammen (26 MP Bayer: rund 140 MB + 420 MB je Eintrag, drei Einträge passen in die 2 GiB). Der Prefetch richtet sich nach dem Debayer-Schalter des Fensters (`Library::set_prefetch_debayer`, vom Command `set_debayer` gesetzt, Standard an): bei „aus“ werden die Nachbarn nur roh dekodiert. Es wird nur vorbereitet, was ein Muster **im Header** hat; ein vom Nutzer gewähltes Muster gilt nur für das eine Bild auf dem Schirm und wird nie auf einen Nachbarn übertragen (Regel aus SIDSHOW-12).

Tests: `crates/session/src/view.rs` (`two_changes_made_from_the_same_snapshot_both_stay…`, `a_file_is_shown_with_the_state_of_the_moment_it_is_installed…`,
`a_change_made_while_the_new_file_is_being_prepared_is_not_lost`, ein Mehr-Thread-Test).

**Panic und Abbruch:** Das Release-Profil bricht bei einem Panic ab (`panic = "abort"`, wie in Planets). Kein Command-Pfad entpackt mit
`unwrap`/`expect`; dass eine kaputte Datei die App nicht beendet, hängt daran, dass die Leser Fehler zurückgeben statt zu paniken.

**Nach einem Fehler:** Schlägt `open_path` oder `open_index` fehl, bleibt das vorige Bild in der Session offen, das Fenster zeigt aber kein
Dokument, sondern den Fehlerzustand. Der Ordner und die Position gehören dem `Library`-Objekt (`crates/session/src/library.rs`), nicht dem Bild:
sie wandern auch bei einem Fehler zur angefragten Datei, so lässt sich über eine kaputte Datei hinweg weiterblättern.

**Library neben der Session:** `AppState` hält die Session (das Bild auf dem Schirm) hinter dem kurzen Mutex und die `Library` (Ordnerliste, Cache,
Vorabladen, Vorschaubilder) daneben. Die `Library` synchronisiert sich selbst und hält ihre Sperren nie über ein Dekodieren. Ein Öffnen läuft in drei
Schritten: `Library::scan` und `Library::load` bzw. `load_browsing` (langsam, außerhalb jeder Sperre; liefert das Bild aus dem Cache, wenn die Datei unverändert ist),
dann die Prüfung „noch die neueste Anfrage?“ und `Library::mark_shown` + `Library::arrive` (beides unter der Session-Sperre, als `commit` von `Session::show`) und der Tausch (das Bild als „auf dem Schirm“ vermerken, Position setzen,
Nachbarn ±1 zum Vorabladen vormerken, nur Speicherarbeit). Nur ein **eingesetztes** Bild wird als „auf dem Schirm“ vermerkt und ist damit vor dem Verdrängen im Cache geschützt: ein überholtes Laden (`load` allein) ändert das nicht. Eine überholte Anfrage ändert deshalb weder das Bild noch die Position.

**Cache und Vorabladen:** Der Cache hält dekodierte Bilder (Schlüssel: Pfad, HDU, Ebene und der Dateistempel: Größe, Änderungszeit und auf Unix Inode, Gerät und Änderungszeit des Inodes `ctime`, auf Windows die Erstellzeit; so fällt auch ein gleich großes Überschreiben mit zurückgesetzter Änderungszeit auf, ohne Dateiinhalt zu lesen), Standard 3 Stück und
höchstens 2 GiB Samples; es fliegt das am längsten unbenutzte Bild, nur das Bild **auf dem Schirm** nie (andere Ebenen und HDUs derselben Datei sind gewöhnliche Einträge, ein Würfel füllt den Cache also nicht). Ein Hintergrund-Thread dekodiert die
Nachbarn (der in Blätterrichtung zuerst) und trägt sie nur in den Cache ein, nie in die Session. Zieht der Nutzer weiter, werden nicht
begonnene Nachbarn verworfen und ein gerade fertig werdender, der kein Ziel mehr ist, weggeworfen (ein Dekodieren lässt sich nicht
unterbrechen). Öffnet der Nutzer eine Datei, die gerade vorgeladen wird, wartet er auf dieses Ergebnis, statt ein zweites Mal zu dekodieren.
**Gehaltene Taste:** Das Fenster schickt nie mehr als ein `open_index` zugleich: solange eines unterwegs ist, merkt es nur die zuletzt erreichte Position und schickt sie, wenn die Antwort da ist (Drücken ←→ dreimal schnell: erste und letzte Position, nichts dazwischen). Zusätzlich bricht das Backend ein überholtes Laden an sicheren Stellen ab (`Loaded::load_cancellable`, `Library::load_cancellable`): nach dem Lesen der Header, nach dem Lesen der Samples (vor Pyramide und Statistik) und vor dem Debayern des Prefetch; es antwortet dann mit `superseded` und hinterlässt nichts im Cache und nichts im Fehlerspeicher. Ein Prefetch bricht ab, wenn seine Datei kein Ziel mehr ist.

**Prefetch und Budget:** Das Debayern im Prefetch geschieht nur, wenn Mosaik plus Farbbild (etwa das Vierfache des Mosaiks) neben dem Bild auf dem Schirm und dem anderen Nachbarn ins Budget passen; sonst bleibt der Nachbar roh (besser als keiner). Ein Prefetch verdrängt nie das Bild auf dem Schirm und nie den Cache-Eintrag des anderen Ziels: passt er nicht daneben, wird er nicht aufgenommen und nichts verdrängt (`Cache::insert_prefetch`). Das Bild „auf dem Schirm“ ist unter dem Dateistempel geschützt, mit dem es geladen wurde (`Loaded::stamp`), nicht unter dem zuletzt gemerkten.

Ein Öffnen hat Vorrang vor Vorabladen und Vorschaubildern und wartet **nie** auf Hintergrundarbeit: der Prefetch nimmt zuerst den gemeinsamen Hintergrund-Platz (`bg`, höchstens ein Hintergrund-Dekodieren) und beansprucht die Datei erst dann; eine Datei, auf die ein Öffnen wartet, ist also nie hinter einem Vorschaubild-Dekodieren „reserviert“. Eine Datei mit kaputtem Inhalt wird mit Fehlertext und Dateistempel
gemerkt; Vorabladen und Vorschaubilder lesen sie nicht erneut, ein Öffnen über `open_path` schon. Bilder, die den Cache verlassen, gibt der Vorabladen-Thread frei, nicht der Aufrufer unter der Session-Sperre.

**Nur lesend:** Die Session und die Library lesen Dateien und Ordner und schreiben nie hinein; die einzige geschriebene Datei ist
`settings.json` im App-Config-Ordner (`crates/session/src/library.rs`, Test `browsing_prefetching_and_thumbnails_never_write_into_the_folder`).

**Würfel:** Eine Tiefe von 3 gilt immer als RGB; ein Würfel aus drei Ebenen (z. B. drei Schmalband-Aufnahmen) bekommt deshalb keinen Ebenen-Regler.
