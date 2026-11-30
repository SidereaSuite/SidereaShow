---
title: Header and pinned values
group: Basics
order: 4
---
# Header and pinned values

The **Header** section of the panel lists everything the file says about itself: the keywords of a FITS header, the properties of an XISF file, the tags of a TIFF or JPEG. Press **P** if the panel is hidden.

## Find a keyword

Type into **Filter keywords**. The list narrows to the rows whose key, value or comment contain your text. **Esc** clears the field.

## Pin the values you care about

Move the pointer over a row and click the **star**, or focus the row and press **Enter**. The row moves to the group **Pinned** at the top, and it stays pinned for the next file and the next start, so you see the same values while you page through a folder.

- **Drag** a pinned row to change the order. With the keyboard, press **Alt+↑** or **Alt+↓** on a focused row.
- A pinned keyword that is not in the current file is shown dimmed, with a dash.

## Derived values

Some useful values are not stored in any header. Siderea Show works them out when the header has what it needs, and lists them as **Derived**:

| Value | Worked out from |
|---|---|
| Pixel scale (″/px) | pixel size, binning and focal length |
| Field of view (′ × ′) | pixel scale and image size |
| Total exposure | exposure time times the number of stacked frames |
| RA / Dec | the pointing keywords, shown as h m s and ° ′ ″ |
| Local time | the start of the exposure, in your time zone |

Hover a derived value to see how it was calculated and which keys went into it. A value whose inputs are missing is not shown; Siderea Show never guesses. Derived values can be pinned like any other row.

## The info line

The pinned values also appear on the image as one line at the bottom left, for example `M 31 · 300 s · Gain 100 · −10 °C`. Press **I** to show or hide it. The line is cut with "…" when it does not fit, so pin the most important values first.

## Copy a value

Right-click a row, or press the **Menu** key (or **Shift+F10**) on a focused row, to **Copy value** or **Copy card**.

## All cards

Below the derived values all cards of the file are listed in file order. An extension of a FITS file that says `INHERIT = T` also has the keywords of the primary header (many mosaic cameras and pipelines keep `OBJECT`, `EXPTIME` or `DATE-OBS` only there): they follow its own cards, their comment says they are inherited, and they can be pinned and used for the derived values. Keywords the extension has itself win, and the structural and scaling cards of the primary header are not inherited. `COMMENT` and `HISTORY` lines are folded into one row each. XISF files and compressed FITS files add groups for their own properties, folded away until you open them.
