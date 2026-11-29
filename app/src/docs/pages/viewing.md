---
title: Viewing
group: Basics
order: 2
---
# Viewing

An image opens fitted into the window. From there you zoom and move it, and read the value of any pixel.

## Zoom

- Turn the **mouse wheel** or pinch on a trackpad: the image zooms around the pointer.
- Press **+** and **−**, or click the buttons in the toolbar or in the zoom badge on the image.
- Press **0** or click **Fit** to fit the whole image into the window. It then keeps fitting when you resize the window.
- Press **1** or click **100 %** to show one image pixel per screen pixel.
- **Double-click** the image to switch between Fit and 100 %, around the point you clicked.

From 100 % upwards the pixels are shown as hard squares, not smoothed, so that you see what the sensor recorded.

## Move

**Drag** the image with the mouse. You can push it almost out of the window, but a strip of it always stays in reach. Press **0** to bring it back into the middle.

## Pixel values

Move the pointer over the image. The status bar at the bottom shows the position and the value of the pixel under it:

`x 3120  y 2088 · 1832 ADU (0.0280)`

- **x** and **y** count from the top-left pixel, which is 0 / 0.
- The number in front is the value stored in the file. For integer files it is the camera value in **ADU**; a 16-bit FITS file written with `BZERO 32768` shows the ADU of the camera, not a negative number. Floating-point files show the number as it is, without a unit.
- The number in brackets is the same value scaled to the range 0 to 1 that the display uses.
- A colour image shows **R**, **G** and **B** values.

The value is the one in the file, not the stretched value you see on screen. See [Auto stretch and histogram](auto-stretch-and-histogram) for what the stretch does.
