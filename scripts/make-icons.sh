#!/usr/bin/env bash
# Rebuilds the app icon files from the own artwork docs/design/icon/icon.svg (adapted from Siderea Planets).
#
#   scripts/make-icons.sh            renders the master PNG and writes the icon set to app/src-tauri/icons/
#   scripts/make-icons.sh --check    only renders the master PNG into build/icon (no changes in the repo)
#
# What it does:
#   1. renders docs/design/icon/icon.svg to a 1024 px PNG (docs/design/icon/icon-1024.png, the master) with rsvg-convert
#      (brew install librsvg) or, when that is missing, ImageMagick (`magick`, its own SVG renderer);
#   2. runs `pnpm tauri icon` on the master and writes icon.icns, icon.ico, the PNGs and the Square*Logo files to
#      app/src-tauri/icons/ (the mobile sets Tauri also writes are removed, the app is desktop only).
#
# Edit the SVG, run this script, commit the changed files. Runs with the bash 3.2 of macOS.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
icon="$root/docs/design/icon"
master="$icon/icon-1024.png"

check=0
case "${1:-}" in
  "") ;;
  --check) check=1; master="$root/build/icon/icon-1024.png" ;;
  *) echo "usage: scripts/make-icons.sh [--check]" >&2; exit 2 ;;
esac

mkdir -p "$(dirname "$master")"
if command -v rsvg-convert >/dev/null; then
  rsvg-convert -w 1024 -h 1024 "$icon/icon.svg" -o "$master"
elif command -v magick >/dev/null; then
  magick -background none -density 96 "$icon/icon.svg" -resize 1024x1024 "PNG32:$master"
else
  echo "Neither rsvg-convert nor magick is installed: brew install librsvg" >&2
  exit 1
fi
echo "wrote ${master#"$root"/}"

[ "$check" = 1 ] && exit 0

cd "$root/app"
[ -d node_modules ] || pnpm install --frozen-lockfile
pnpm tauri icon "$master" --output src-tauri/icons
# Tauri also writes the mobile sets; the app is desktop only, so they stay out of the repo.
rm -rf src-tauri/icons/android src-tauri/icons/ios
echo "wrote app/src-tauri/icons/"
