---
title: Getting started
group: Basics
order: 1
---
# Getting started

Siderea Show is a viewer for astronomy images. It opens a file, shows it stretched so that you can see the faint detail, and lets you read the header and the pixel values. It never changes a file: nothing you do in the window writes to the image or to its folder.

## Open an image

There are four ways to open a file:

- Click **Open** in the toolbar, or press **Ctrl+O** (**Cmd+O** on a Mac), and pick a file.
- Drag a file from the file manager onto the window. A frame around the image area shows where to drop it. A folder works too: Siderea Show opens the first image in it and lists that folder. A folder without an image says so in the status bar; the image you were looking at stays.
- Choose **Open With** in the file manager and pick Siderea Show.
- Double-click a file in the file manager, once Siderea Show is set as the program for that type.

If several files arrive at once, Siderea Show shows the first one.

The next page, [Viewing](viewing), tells you how to move around the image. Which files can be opened is listed under [Supported formats](supported-formats).

## What you see

- The **toolbar** at the top: Open, the name of the file, the zoom controls and the switches for the stretch.
- The **image area** in the middle, with the info line and the zoom badge on top of the image.
- The **panel** on the right with the sections Stretch and Header. Press **P** to hide it.
- The **status bar** at the bottom: size, bit depth and colour of the image, and the pixel under the pointer.

## Files with more than one image

A FITS file can hold several images (HDUs), for example the pixels and a mask. A menu in the toolbar, **HDU 1 / 3**, switches between them. A file with a cube of planes shows a **Plane** slider next to it; drag it to step through the planes.

## When a file does not open

The image area then shows one sentence about what went wrong and the name of the file. Nothing else is lost: open another file, or move on to the next one in the folder. [Supported formats](supported-formats) lists what Siderea Show cannot read.

Find this help again at any time: press **F1** or **?**, or click the **?** button in the toolbar. On a Mac it is in the **Help** menu.
