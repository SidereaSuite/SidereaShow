---
title: Browsing a folder
group: Basics
order: 5
---
# Browsing a folder

When you open a file, Siderea Show looks at the folder it is in. If the folder holds more than one supported image, you can page through them without opening each one.

## Keys

| Key | What it does |
|---|---|
| **→** | The next file |
| **←** | The previous file |
| **Home** | The first file of the folder |
| **End** | The last file of the folder |

The files are ordered by name, with numbers read as numbers: `frame_9` comes before `frame_10`. There is no wrap-around: at the last file **→** does nothing, and the same at the first file with **←**. Hold a key to run through the folder. The keys work while the focus is on the filmstrip too, but not while you type in a text field.

Siderea Show loads the neighbours of the current image in the background, and for colour-camera frames it also makes the colour image (debayer) ahead of time, so the next one is usually there as soon as you press the key. If you switch **Debayer** off, the neighbours are prepared as raw frames.

When the next file has the same size as the current one, the zoom and the position stay as they are, so you can follow one star from frame to frame. A file of another size opens fitted into the window.

## The filmstrip

A strip of thumbnails along the bottom of the window shows the files of the folder, each with its name below. The current one has an orange frame; its name is brighter. **Click** a thumbnail to open that file. The strip scrolls by itself to keep the current image in view, and the mouse wheel scrolls it sideways. At its right end it shows the position, for example **12 / 48**.

The chevron at the right end folds the strip away to a thin bar with the position, and unfolds it again. Siderea Show remembers the choice for the next start.

Thumbnails are made in the background, the ones in view first. A file whose thumbnail is not there yet shows a grey tile with its extension. A file that cannot be read shows a red warning mark instead. Thumbnails of colour-camera frames are shown in colour.

The strip appears only when the folder has more than one supported file.

## A broken file in the folder

If one file cannot be read, the image area shows the error for that file, and you can go on with **←** and **→**. One bad file does not stop the others.

## Settings stay while you page

The stretch switches stay as they are from file to file, except that an image that is already stretched opens with Auto off. Pinned header values stay pinned.

Siderea Show never changes the folder: it reads the files and nothing else.
