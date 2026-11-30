---
title: Auto stretch and histogram
group: Basics
order: 3
---
# Auto stretch and histogram

Raw astronomy data is dark: nearly all values sit close to black, and the interesting detail is in that narrow range. The **stretch** brightens it for display. It changes only what you see on screen, never the file.

## Siderea Show stretches automatically only

There are no sliders for black point, white point or midtones, and no other stretch modes. Siderea Show is a viewer: it gives you a good first look, quickly. If you want to stretch an image by hand, process it or save the result, use **Siderea Stack**.

## Auto

**Auto** (toolbar or **A**) is on for linear data. It sets the black point just below the background noise and lifts the background to a dark grey, the way the automatic screen stretch of other astronomy programs does. Every file calculates its own stretch, so each image looks right on its own when you move from file to file.

When Auto is off, the image is shown **linear**: the values of the file are mapped straight to the display range, with no brightening.

Images that are already stretched, such as JPEG and PNG files with 8 bits and finished images in floating point, open with Auto off. Whether Auto is on is remembered for the next start.

## Linked

For colour images **Linked** (**L**) chooses how Auto treats the three channels:

- **On:** one stretch for all channels. The colour of the background stays as recorded, so a colour cast shows.
- **Off:** each channel is stretched on its own. This neutralises a colour cast in the background.

Linked works with Auto on.

## Channels

For colour images a row of buttons picks which channels you see: **RGB**, **R**, **G**, **B** or **L** (luminance, the mean of the three).

## Debayer

A raw frame from a colour camera is a mosaic: every pixel has only one colour. When the header names the pattern (`BAYERPAT`), a **Debayer** switch appears. **Colour** shows the frame as a colour image, **Raw** shows the mosaic as it was recorded. **D** switches.

If the file is marked as a Bayer frame but the header has no readable pattern, the row shows a pattern menu (RGGB, BGGR, GRBG, GBRG) next to the switch: pick the one of your camera. A frame with no mark at all shows no Debayer row; on a Mac, **View > Debayer Pattern** lets you pick the pattern, and the row then appears with the same menu. Siderea Show does not look at the image to guess the pattern. If a picked pattern looks wrong, try another one.

The colour image is three times the size of the mosaic. A frame with more than 179 megapixels, or one that does not fit in memory, stays a mosaic: the row then says so, and **Colour** and **D** have no effect on that frame.

## Histogram

The **Stretch** section of the panel plots a histogram: how many pixels have each value, on a logarithmic height. Colour images show the three channels as red, green and blue lines and the luminance as a grey area.

- **Input** shows the values of the file, before the stretch.
- **Display** shows them after the stretch, as they appear on screen.

With Auto on, two thin lines in the Input histogram mark where the stretch put the black point and the white point.
