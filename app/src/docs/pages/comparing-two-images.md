---
title: Comparing two images
group: Basics
order: 7
---
# Comparing two images

Look at two images against each other: before and after, two nights, focus, tracking. Show them next to each other, or on top of each other with a blink in between.

## Start and stop

Press **C**, click **Compare** in the toolbar, or on a Mac choose **View > Compare**. Press **C** again, click **Exit** in the comparison bar, or press **Esc** to end it. The comparison needs a folder with at least two files; the status bar tells you when there is only one.

The first image is the one you were looking at, called **A**. The second one, **B**, is the next file of the folder (the previous one if A is the last). To pick another one, focus a tile in the filmstrip (click it or use **Tab**) and press **Shift+Enter**, or right-click the tile (or press the **Menu** key or **Shift+F10**) and choose **Compare with this**. On a Mac you can also **Option+click** a tile. Each of these also starts the comparison if it is off. The tiles of A and B carry their letters.

**←** and **→** page through the folder as before and change A only. B stays where it is until you pick another one, also when you open a file from another folder (the strip then has no tile for B).

## Side by side

The image area splits into two halves with a thin line between them. A small plate at the top left of each half shows the letter and the file name.

Zoom and move work in both halves at once, whichever you use: the same part of the image stays opposite the same part of the other one. Images of different size sit on each other at their top-left pixel; the smaller one ends earlier. **Fit** makes the larger of the two fit.

Both images use the same switches: Auto, Linked, the channel view and Debayer. Each image works out its own auto stretch from its own pixels, so two nights with a different sky background are both stretched sensibly. The histogram, the header and the info line in the panel always belong to image A.

The status bar shows which image the pointer is over, and the value of the pixel under it.

## Blinking

Press **B** (or click **Blink** in the comparison bar) to put the two images on top of each other, in the same place and at the same zoom, and show them in turn. A plate at the top left says which one you see now. Press **B** again to go back to side by side.

- **Time per image:** one second at first. Click the time in the comparison bar and drag the slider to anything from 0.5 to 2 seconds.
- **Space** or **Hold** stops the blinking on the image that is visible; **Space** or **Resume** lets it go on. Zoom and move work while it is held.
- The blinking never starts by itself: it begins when you press **B**.

## In a presentation

Comparing works in the full-screen presentation too, side by side or blinking. The comparison bar shows for two seconds after the mouse moves, below the bar with the position. **C**, **B** and **Space** work as usual. **Esc** ends the comparison first; the next **Esc** ends the presentation (see [Presenting](presenting)).

## If the second image cannot be read

The half of B shows the error for that file. A stays usable, and picking another tile gives a new second image. The old one is released.
