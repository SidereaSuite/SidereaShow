# Siderea Show

Siderea Show is a fast viewer for astronomy images. Open a FITS or XISF file straight from your file manager and see it
properly stretched right away, with its histogram and every header value. Step through a night's frames with the arrow keys,
or switch to full screen to show them to your friends. Siderea Show only shows your files and never changes them.

One app for macOS, Windows and Linux, part of the Siderea suite next to Siderea Stack and Siderea Planets. Free software under
the GPL-3.0-or-later.

> **Status:** version 0.1.0 is built and being prepared for its first release; there is no download yet. See
> [the design](docs/superpowers/specs/2026-11-29-siderea-show-design.md) and [the UI mockup](docs/design/mockup.html).

## What it does

- **Formats:** FITS (`.fit`, `.fits`, `.fts`, tile-compressed `.fz`), XISF, TIFF, PNG, JPEG
- **Stretch:** automatic screen stretch (STF) that you switch on or off, linked or per channel, with the histogram of the values and of what the screen shows
- **Colour cameras:** raw frames with a Bayer pattern are shown in colour (Debayer on and off)
- **Header:** every keyword with search; pin the values you care about and see them on every file and on the image
- **Browse:** arrow keys and a filmstrip for all images in the folder
- **Compare:** two images side by side, one over the other, or blinking, with one shared zoom and position
- **Share:** save the view as a PNG or JPEG, or copy it to the clipboard
- **Present:** full screen with only the image and an optional info line
- **Open with Siderea Show** on macOS, Windows and Linux, and drag and drop of files and folders

## License

[GPL-3.0-or-later](LICENSE)
