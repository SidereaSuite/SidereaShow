# Changelog — Siderea Show

## Unreleased

### English

- View FITS (also tile-compressed `.fz`), XISF, TIFF, PNG and JPEG files. Open a file with the Open button, Cmd/Ctrl+O, drag and drop (a file, or a folder: its first image opens) or Open With in the file manager, and look at it with zoom (mouse wheel, pinch, keys; Fit and 100 %), pan and a status bar with size, bit depth, colour and the value under the pointer. A broken file shows a message instead of crashing the app. Siderea Show never changes your files.
- Auto stretch: the image opens stretched so that faint detail shows. **Auto** (key A) switches the automatic stretch on or off; **Linked** (L) uses one stretch for all channels or one each; a channel view (RGB, R, G, B, L) and a histogram of the values and of what the screen shows are in the panel. Already stretched files open with Auto off. There are no handles to stretch by hand.
- Colour cameras: raw frames with a Bayer pattern are shown in colour. **Debayer** (D) switches between colour and the raw mosaic, with a pattern menu when the header has no pattern. A frame too large to show in colour stays a mosaic and says so.
- Header: every keyword of the file with a filter, pinned values (star) that stay for every file and show in an info line on the image (I), and derived values such as pixel scale, field of view and total exposure.
- Browse a folder: the arrow keys, Home and End step through the images, the filmstrip shows thumbnails, and the next image is usually ready before you press the key. A folder with 100 files and one broken file keeps working.
- Files with more than one image: **HDU** menu and a **Plane** slider for cubes. Dragging the slider no longer starts a decode for every plane it passes.
- **Compare** (C): two images side by side with linked zoom and position, or blinking between them in the same place (B, Space to hold). The second image is the next file or the tile you choose in the filmstrip (Shift+Enter, the tile menu or, on a Mac, Option+click).
- **Export**: saves the whole image at full size as a PNG or JPEG with the current stretch, channel view and Debayer, or copies it to the clipboard (Cmd+Shift+C, Ctrl+Shift+C on Windows and Linux), optionally with the pinned values written into the corner. The save dialog starts in Pictures or on the Desktop, never in the folder of the image, and a file that is open, the second image of a comparison included, is never replaced.
- **Present** (F): full screen with only the image and an optional info line.
- Help and About: help pages with a page list and search open from the Help menu on a Mac, the ? button on Windows and Linux, or F1; About shows the version, the licence (GPL-3.0-or-later), the source code link and the licences of everything the app contains. Dark and light follow the system.

### Deutsch

- FITS (auch kachelkomprimiert `.fz`), XISF, TIFF, PNG und JPEG ansehen. Eine Datei öffnet man mit dem Open-Knopf, Cmd/Strg+O, per Drag & Drop (eine Datei oder ein Ordner: dann öffnet sein erstes Bild) oder mit „Öffnen mit“ im Dateimanager, und betrachtet sie mit Zoom (Mausrad, Pinch, Tasten; Fit und 100 %), Pan und einer Statusleiste mit Größe, Bittiefe, Farbe und dem Wert unter dem Zeiger. Eine kaputte Datei zeigt eine Meldung, statt die App abstürzen zu lassen. Siderea Show ändert nie eine Datei.
- Auto-Stretch: das Bild öffnet so gestreckt, dass schwache Details sichtbar sind. **Auto** (Taste A) schaltet den automatischen Stretch an oder aus; **Linked** (L) nutzt einen gemeinsamen Stretch für alle Kanäle oder je Kanal einen eigenen; im Panel stehen eine Kanalwahl (RGB, R, G, B, L) und ein Histogramm der Werte und dessen, was der Bildschirm zeigt. Bereits gestreckte Dateien öffnen mit Auto aus. Griffe zum Strecken von Hand gibt es nicht.
- Farbkameras: Rohbilder mit Bayer-Muster erscheinen in Farbe. **Debayer** (D) schaltet zwischen Farbe und dem Rohmosaik um, mit einer Musterwahl, wenn der Header kein Muster hat. Ein Bild, das zu groß für die Farbansicht ist, bleibt ein Mosaik und sagt das.
- Header: jedes Schlüsselwort der Datei mit Filter, angeheftete Werte (Stern), die für jede Datei bleiben und in einer Info-Zeile im Bild stehen (I), und berechnete Werte wie Pixelmaßstab, Bildfeld und Gesamtbelichtung.
- Ordner durchblättern: die Pfeiltasten, Pos1 und Ende gehen durch die Bilder, der Filmstreifen zeigt Vorschaubilder, und das nächste Bild ist meist schon da, bevor man die Taste drückt. Ein Ordner mit 100 Dateien und einer kaputten läuft weiter.
- Dateien mit mehr als einem Bild: **HDU**-Menü und ein **Plane**-Regler für Würfel. Das Ziehen des Reglers startet nicht mehr für jede Ebene, an der er vorbeikommt, eine Dekodierung.
- **Compare** (C): zwei Bilder nebeneinander mit gekoppeltem Zoom und Ausschnitt, oder blinkend an derselben Stelle (B, Leertaste zum Anhalten). Das zweite Bild ist die nächste Datei oder die Kachel, die man im Filmstreifen wählt (Umschalt+Enter, Kachelmenü oder am Mac Option+Klick).
- **Export**: speichert das ganze Bild in voller Größe als PNG oder JPEG mit dem aktuellen Stretch, der Kanalwahl und Debayer, oder kopiert es in die Zwischenablage (Cmd+Shift+C, unter Windows und Linux Strg+Shift+C), auf Wunsch mit den angehefteten Werten in der Ecke. Der Speichern-Dialog beginnt in Bilder oder auf dem Schreibtisch, nie im Ordner des Bildes, und eine geöffnete Datei, auch das zweite Bild eines Vergleichs, wird nie ersetzt.
- **Present** (F): Vollbild mit nur dem Bild und auf Wunsch einer Info-Zeile.
- Hilfe und About: Hilfeseiten mit Seitenliste und Suche öffnen sich über das Help-Menü am Mac, den ?-Knopf unter Windows und Linux oder F1; About zeigt Version, Lizenz (GPL-3.0-or-later), den Link zum Quellcode und die Lizenzen aller enthaltenen Komponenten. Dunkel und Hell folgen dem System.
