# Changelog — Siderea Show

## Unreleased

### English

- App window: opens a FITS file with the Open button, Cmd/Ctrl+O or drag and drop and shows it with zoom (mouse wheel, pinch, keys) and pan, a toolbar with Fit / 100 %, stretch mode (Auto-STF, Linear, Asinh, Log), HDU and cube plane selection, a resizable side panel (placeholders for now) and a status bar with size, bit depth, pixel position and value. Dark and light follow the system; on the Mac there is a menu bar. A broken file shows an error instead of crashing the app.
- Folder and settings in the engine: opening a file reads its folder (natural order, `Light_2` before `Light_10`), the neighbours are decoded in the background so the next image is ready at once, thumbnails (auto-stretched, 160 px) are made in the background, and the side panel remembers whether it is open and how wide it is in a settings file in the app config folder. The folder strip itself follows later. The app never writes into the folder of your images.
- Repository foundation: Cargo workspace with the crates `show-core`, `show-io` and `show-session`, pinned toolchain, licence checks and CI. No user-visible features yet.

### Deutsch

- App-Fenster: öffnet eine FITS-Datei mit dem Öffnen-Knopf, Cmd/Strg+O oder per Drag & Drop und zeigt sie mit Zoom (Mausrad, Pinch, Tasten) und Pan, dazu eine Werkzeugleiste mit Fit / 100 %, Stretch-Modus (Auto-STF, Linear, Asinh, Log), HDU- und Würfel-Ebenen-Auswahl, ein in der Breite ziehbares Seitenpanel (vorerst Platzhalter) und eine Statusleiste mit Größe, Bittiefe, Pixelposition und -wert. Dunkel und Hell folgen dem System; am Mac gibt es eine Menüleiste. Eine kaputte Datei zeigt eine Fehlermeldung, statt die App abstürzen zu lassen.
- Ordner und Einstellungen in der Engine: Beim Öffnen einer Datei wird ihr Ordner gelesen (natürliche Sortierung, `Light_2` vor `Light_10`), die Nachbarn werden im Hintergrund dekodiert, sodass das nächste Bild sofort da ist, Vorschaubilder (automatisch gestreckt, 160 px) entstehen im Hintergrund, und das Seitenpanel merkt sich in einer Einstellungsdatei im App-Config-Ordner, ob es offen ist und wie breit. Der Ordner-Streifen selbst folgt später. Die App schreibt nie in den Ordner der Bilder.
- Repo-Grundlage: Cargo-Workspace mit den Crates `show-core`, `show-io` und `show-session`, festgelegte Toolchain, Lizenzprüfung und CI. Noch keine sichtbaren Funktionen.
