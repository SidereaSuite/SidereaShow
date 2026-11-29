# IPC: Commands zwischen Fenster und Rust

Die Tauri-Shell (`app/src-tauri/src/lib.rs`) ist dünn: Ein Command übersetzt Argumente, ruft `show_session::Session` auf und verpackt
das Ergebnis. Die Formen (`app/src-tauri/src/dto.rs`, Gegenstück `app/src/types.ts`) sind der Vertrag mit dem Frontend. Alle
JSON-Felder sind **camelCase**. Spätere Tickets erweitern die Liste (Header, Histogramm, Ordner, Einstellungen, siehe die Schnittstellen im Plan).

**Fehler:** Ein fehlgeschlagenes Command lehnt mit einem **Text** ab, einem verständlichen englischen Satz (`show_io::Error`,
`SessionError`), den das Fenster anzeigt. Eine kaputte Datei führt nie zu einem Panic.

## Commands

| Command | Argumente | Ergebnis |
|---|---|---|
| `open_path` | `path: string` | `DocumentDto` |
| `select_hdu` | `hdu: number, plane: number` | `DocumentDto` |
| `render_view` | `request: ViewRequestDto` | **Binär:** `outW · outH · 4` Bytes RGBA, oberste Zeile zuerst |
| `pixel_at` | `x: number, y: number` (Bildkoordinaten, Dezimalwerte) | `PixelDto` oder `null` |
| `get_stretch` | – | `StretchDto` oder `null` ohne Bild |
| `set_stretch_mode` | `mode: "autoStf" \| "linear" \| "asinh" \| "log"` | `StretchDto` |
| `take_opened_files` | – | `string[]` (bis SIDSHOW-16 immer leer) |

Dazu das Event `menu-action` (Nutzlast: Id des Menüeintrags, nur macOS), Ids siehe `app/src/logic/commands.ts`.

### `open_path`

Öffnet eine Datei und zeigt das **erste Bild**. Dekodiert außerhalb der Sperre (`spawn_blocking`); die Session wird nur zum Austauschen
gesperrt. Schlägt es fehl, bleibt das vorige Bild in der Session offen, das Fenster zeigt den Fehlerzustand.

### `select_hdu`

Wechselt auf ein anderes Bild der geöffneten Datei oder auf eine andere Ebene eines Würfels (`plane` zählt ab 0, für Nicht-Würfel 0).
Ein Stretch außer Auto-STF bleibt erhalten; Auto-STF rechnet für das neue Bild neu.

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

- **`DocumentDto`:** `path`, `fileName`, `format` (`FITS`, `XISF`, …), `hdus` (nur Bild-HDUs: `index`, `name`, `width`, `height`, `depth`),
  `hdu` (Index des angezeigten Bildes), `plane`, `planeCount` (Ebenen eines Würfels, sonst 1), `image`, `stretch`.
- **`ImageDto`:** `width`, `height`, `channels` (1 oder 3), `bitsPerSample`, `floatingPoint`, `cfa` (`"RGGB"` … oder `null`), `nonlinear`.
- **`StretchDto`:** `mode` (`autoStf`, `linear`, `asinh`, `log`, `manual`), `strength` (nur Asinh), `linked`, `black`, `mid`, `white` (je drei Werte).

## Nebenläufigkeit

Die Session liegt hinter einem `Mutex` im Tauri-State. Öffnen und Rendern laufen in `spawn_blocking`, damit die Oberfläche nie einfriert.
Eine neuere Render-Anfrage verdrängt ältere (`requestId`, Backend) und das Fenster nimmt nur die Antwort der neuesten an (Frontend).
`pixel_at` ist billig und wird im Fenster gedrosselt: höchstens eine Anfrage gleichzeitig, danach nur der letzte Mauspunkt.
