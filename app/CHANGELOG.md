# Changelog — Siderea Show

## Unreleased

## 1.1.0 — 2026-12-04

### English

- **Red Light** (key R, the moon button in the toolbar, View > Red Light on a Mac): turns the whole interface red on near-black for the night at the telescope, so the window does not spoil your dark adaptation. The image itself and exported pictures keep their colours. In Red Light the three colour curves of the histogram are told apart by their stroke (solid, dashed, dotted). The switch is remembered; with it off the window follows the system as before.
- New look: Siderea Show now uses Carbon, the shared design of the Siderea apps. Buttons, switches, fields, menus and dialogs have one shape throughout, the symbols are line icons, header rows are a little taller and the help text is larger. The plates over the image use the monospaced font and stay dark in the light appearance.
- Fixed: the file name in the name plates of a comparison no longer has a gap in the middle, and the controls over the image are no longer white in the light appearance.

### Deutsch

- **Red Light** (Taste R, der Mond-Knopf in der Toolbar, am Mac View > Red Light): färbt die ganze Oberfläche rot auf Fast-Schwarz, für die Nacht am Teleskop, damit das Fenster die Dunkeladaption nicht stört. Das Bild selbst und exportierte Bilder behalten ihre Farben. In Rotlicht unterscheiden sich die drei Farbkurven des Histogramms durch die Strichart (durchgezogen, gestrichelt, gepunktet). Der Schalter wird gemerkt; ist er aus, folgt das Fenster wie bisher dem System.
- Neues Aussehen: Siderea Show nutzt jetzt Carbon, das gemeinsame Design der Siderea-Apps. Schaltflächen, Umschalter, Felder, Menüs und Dialoge haben durchgehend eine Form, die Symbole sind Strichsymbole, die Header-Zeilen sind etwas höher und der Hilfetext ist größer. Die Plaketten über dem Bild stehen in der Mono-Schrift und bleiben auch in der hellen Erscheinung dunkel.
- Behoben: der Dateiname in den Namensplaketten eines Vergleichs hat keine Lücke mehr in der Mitte, und die Bedienelemente über dem Bild sind in der hellen Erscheinung nicht mehr weiß.

## 1.0.0 — 2026-11-30

### English

- View FITS (also tile-compressed `.fz`), XISF, TIFF, PNG and JPEG files. Open a file with the Open button, Cmd/Ctrl+O, drag and drop (a file, or a folder: its first image opens) or Open With in the file manager, and look at it with zoom (mouse wheel, pinch, keys; Fit and 100 %), pan and a status bar with size, bit depth, colour and the value under the pointer. A broken file shows a message instead of crashing the app. Siderea Show never changes your files.
- Auto stretch: the image opens stretched so that faint detail shows. **Auto** (key A) switches the automatic stretch on or off; **Linked** (L) uses one stretch for all channels or one each; a channel view (RGB, R, G, B, L) and a histogram of the values and of what the screen shows are in the panel. Already stretched files open with Auto off. There are no handles to stretch by hand.
- Colour cameras: raw frames with a Bayer pattern are shown in colour. **Debayer** (D) switches between colour and the raw mosaic, with a pattern menu when the header has no pattern. A frame too large to show in colour stays a mosaic and says so.
- Header: every keyword of the file (an extension that inherits also shows the keywords of the primary header) with a filter, pinned values (star) that stay for every file and show in an info line on the image (I), and derived values such as pixel scale, field of view and total exposure.
- Browse a folder: the arrow keys, Home and End step through the images, the filmstrip shows thumbnails, and the next image is usually ready before you press the key. A folder with 100 files and one broken file keeps working.
- Files with more than one image: **HDU** menu and a **Plane** slider for cubes; while you drag the slider, the planes in between are skipped: the one being decoded and the one you stop at are decoded.
- **Compare** (C): two images side by side with linked zoom and position, or blinking between them in the same place (B, Space to hold). The second image is the next file or the tile you choose in the filmstrip (Shift+Enter, the tile menu or, on a Mac, Option+click).
- **Export**: saves the whole image at full size as a PNG or JPEG with the current stretch, channel view and Debayer, or copies it to the clipboard (Cmd+Shift+C, Ctrl+Shift+C on Windows and Linux), optionally with the pinned values written into the corner. The save dialog starts in Pictures or on the Desktop, never in the folder of the image, and a file that is open, the second image of a comparison included, is never replaced.
- **Present** (F): full screen with only the image and an optional info line.
- Help and About: help pages with a page list and search open from the Help menu on a Mac, the ? button on Windows and Linux, or F1; About shows the version, the licence (GPL-3.0-or-later), the source code link and the licences of everything the app contains. Dark and light follow the system.
- **Updates**: Siderea Show looks for a new release on GitHub when it starts (at most once a day; switch it off in About) and offers **Install and Restart**, **Later** or **Skip This Version**. **Check for Updates…** is in the Siderea Show menu on a Mac and in About. The update is checked against a signature before it is installed. A Linux `.deb` and the portable Windows ZIP do not update themselves; the dialog points to the release page.

### Deutsch

- FITS (auch kachelkomprimiert `.fz`), XISF, TIFF, PNG und JPEG ansehen. Eine Datei öffnet man mit dem Open-Knopf, Cmd/Strg+O, per Drag & Drop (eine Datei oder ein Ordner: dann öffnet sein erstes Bild) oder mit „Öffnen mit“ im Dateimanager, und betrachtet sie mit Zoom (Mausrad, Pinch, Tasten; Fit und 100 %), Pan und einer Statusleiste mit Größe, Bittiefe, Farbe und dem Wert unter dem Zeiger. Eine kaputte Datei zeigt eine Meldung, statt die App abstürzen zu lassen. Siderea Show ändert nie eine Datei.
- Auto-Stretch: das Bild öffnet so gestreckt, dass schwache Details sichtbar sind. **Auto** (Taste A) schaltet den automatischen Stretch an oder aus; **Linked** (L) nutzt einen gemeinsamen Stretch für alle Kanäle oder je Kanal einen eigenen; im Panel stehen eine Kanalwahl (RGB, R, G, B, L) und ein Histogramm der Werte und dessen, was der Bildschirm zeigt. Bereits gestreckte Dateien öffnen mit Auto aus. Griffe zum Strecken von Hand gibt es nicht.
- Farbkameras: Rohbilder mit Bayer-Muster erscheinen in Farbe. **Debayer** (D) schaltet zwischen Farbe und dem Rohmosaik um, mit einer Musterwahl, wenn der Header kein Muster hat. Ein Bild, das zu groß für die Farbansicht ist, bleibt ein Mosaik und sagt das.
- Header: jedes Schlüsselwort der Datei (eine Extension, die erbt, zeigt auch die Schlüsselwörter des Primär-Headers) mit Filter, angeheftete Werte (Stern), die für jede Datei bleiben und in einer Info-Zeile im Bild stehen (I), und berechnete Werte wie Pixelmaßstab, Bildfeld und Gesamtbelichtung.
- Ordner durchblättern: die Pfeiltasten, Pos1 und Ende gehen durch die Bilder, der Filmstreifen zeigt Vorschaubilder, und das nächste Bild ist meist schon da, bevor man die Taste drückt. Ein Ordner mit 100 Dateien und einer kaputten läuft weiter.
- Dateien mit mehr als einem Bild: **HDU**-Menü und ein **Plane**-Regler für Würfel; beim Ziehen des Reglers werden die Ebenen dazwischen übersprungen: die gerade laufende und die, bei der man verweilt, werden dekodiert.
- **Compare** (C): zwei Bilder nebeneinander mit gekoppeltem Zoom und Ausschnitt, oder blinkend an derselben Stelle (B, Leertaste zum Anhalten). Das zweite Bild ist die nächste Datei oder die Kachel, die man im Filmstreifen wählt (Umschalt+Enter, Kachelmenü oder am Mac Option+Klick).
- **Export**: speichert das ganze Bild in voller Größe als PNG oder JPEG mit dem aktuellen Stretch, der Kanalwahl und Debayer, oder kopiert es in die Zwischenablage (Cmd+Shift+C, unter Windows und Linux Strg+Shift+C), auf Wunsch mit den angehefteten Werten in der Ecke. Der Speichern-Dialog beginnt in Bilder oder auf dem Schreibtisch, nie im Ordner des Bildes, und eine geöffnete Datei, auch das zweite Bild eines Vergleichs, wird nie ersetzt.
- **Present** (F): Vollbild mit nur dem Bild und auf Wunsch einer Info-Zeile.
- Hilfe und About: Hilfeseiten mit Seitenliste und Suche öffnen sich über das Help-Menü am Mac, den ?-Knopf unter Windows und Linux oder F1; About zeigt Version, Lizenz (GPL-3.0-or-later), den Link zum Quellcode und die Lizenzen aller enthaltenen Komponenten. Dunkel und Hell folgen dem System.
- **Updates**: Siderea Show sucht beim Start nach einem neuen Release auf GitHub (höchstens einmal am Tag; in About abschaltbar) und bietet **Install and Restart**, **Later** oder **Skip This Version** an. **Check for Updates…** steht am Mac im Menü Siderea Show und in About. Das Update wird vor der Installation gegen eine Signatur geprüft. Ein Linux-`.deb` und das portable Windows-ZIP aktualisieren sich nicht selbst; der Dialog verweist dann auf die Release-Seite.
