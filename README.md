# Siderea Show

[![CI](https://github.com/SidereaSuite/SidereaShow/actions/workflows/ci.yml/badge.svg)](https://github.com/SidereaSuite/SidereaShow/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

Siderea Show is a fast viewer for astronomy images. Open a FITS or XISF file straight from your file manager and see it
properly stretched right away, with its histogram and every header value. Step through a night's frames with the arrow keys,
or switch to full screen to show them to your friends. Siderea Show only shows your files and never changes them.

One app for macOS, Windows and Linux, part of the Siderea suite next to Siderea Stack and Siderea Planets. Free software under
the GPL-3.0-or-later.

**Project site and documentation: <https://sidereasuite.github.io/SidereaShow/>**

## Download

Get the newest version from the [latest release](https://github.com/SidereaSuite/SidereaShow/releases/latest) (`<version>` is the
version number, for example `0.1.0`):

| System | File | Notes |
|---|---|---|
| macOS (Apple silicon and Intel) | `Siderea-Show_<version>_macOS-universal.dmg` | Signed and notarised by Apple. Open the disk image and drag the app to Applications. |
| Windows 10 and 11 (64 bit) | `Siderea-Show_<version>_Windows-x64-setup.exe` | Installer. Not code-signed yet, so SmartScreen may warn: choose "More info", then "Run anyway". |
| Windows (64 bit), no installation | `Siderea-Show_<version>_Windows-x64-portable.zip` | The program only; it does not update itself. |
| Linux (64 bit) | `Siderea-Show_<version>_Linux-x64.AppImage` | Runs on most distributions: `chmod +x` it, then start it. Updates itself. |
| Debian and Ubuntu (64 bit) | `Siderea-Show_<version>_Linux-x64.deb` | Install with `sudo apt install ./<file>.deb`. It does not update itself; download the new file. |

The installed apps look for a new release when they start (switch this off in About) and offer to install it. Every release has a
`SHA256SUMS.txt` to check your download.

## What it does

- **Formats:** FITS (`.fit`, `.fits`, `.fts`, tile-compressed `.fz`), XISF, TIFF, PNG, JPEG
- **Stretch:** automatic screen stretch (STF) that you switch on or off, linked or per channel, with the histogram of the values and of what the screen shows
- **Colour cameras:** raw frames with a Bayer pattern are shown in colour (Debayer on and off)
- **Header:** every keyword with search; pin the values you care about and see them on every file and on the image
- **Browse:** arrow keys and a filmstrip for all images in the folder
- **Compare:** two images side by side or blinking in the same place, with one shared zoom and position
- **Share:** save the view as a PNG or JPEG, or copy it to the clipboard
- **Present:** full screen with only the image and an optional info line
- **Open with Siderea Show** on macOS, Windows and Linux, and drag and drop of files and folders

## Build from source

Rust (the toolchain is pinned in `rust-toolchain.toml`), Node 24 and pnpm are needed, plus the
[Tauri system libraries](https://v2.tauri.app/start/prerequisites/) on Linux.

```bash
cargo test --workspace            # image model, readers, session
cd app && pnpm install
pnpm tauri dev                    # the app with hot reload
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks to run before a pull request.

## License

[GPL-3.0-or-later](LICENSE)
