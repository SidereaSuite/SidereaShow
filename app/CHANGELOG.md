# Changelog — Siderea Show

## Unreleased

### English

- App window: opens a FITS file with the Open button, Cmd/Ctrl+O or drag and drop and shows it with zoom (mouse wheel, pinch, keys) and pan, a toolbar with Fit / 100 %, stretch mode (Auto-STF, Linear, Asinh, Log), HDU and cube plane selection, a resizable side panel (placeholders for now) and a status bar with size, bit depth, pixel position and value. Dark and light follow the system; on the Mac there is a menu bar. A broken file shows an error instead of crashing the app.
- Repository foundation: Cargo workspace with the crates `show-core`, `show-io` and `show-session`, pinned toolchain, licence checks and CI. No user-visible features yet.

### Deutsch

- App-Fenster: öffnet eine FITS-Datei mit dem Öffnen-Knopf, Cmd/Strg+O oder per Drag & Drop und zeigt sie mit Zoom (Mausrad, Pinch, Tasten) und Pan, dazu eine Werkzeugleiste mit Fit / 100 %, Stretch-Modus (Auto-STF, Linear, Asinh, Log), HDU- und Würfel-Ebenen-Auswahl, ein in der Breite ziehbares Seitenpanel (vorerst Platzhalter) und eine Statusleiste mit Größe, Bittiefe, Pixelposition und -wert. Dunkel und Hell folgen dem System; am Mac gibt es eine Menüleiste. Eine kaputte Datei zeigt eine Fehlermeldung, statt die App abstürzen zu lassen.
- Repo-Grundlage: Cargo-Workspace mit den Crates `show-core`, `show-io` und `show-session`, festgelegte Toolchain, Lizenzprüfung und CI. Noch keine sichtbaren Funktionen.
