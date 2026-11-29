---
title: Sharing a view
group: Basics
order: 6.5
---
# Sharing a view

To show an image to someone who does not have Siderea Show, for a message, a forum post or a mail, save the view as a picture or copy it. You get the image as you see it: with the stretch, the channel view and the debayer you have switched on.

## Save as PNG or JPEG

Click **Export** in the toolbar and choose **Save as PNG…** or **Save as JPEG…**. On a Mac the same commands are in the **File** menu. A save dialog opens; pick the folder and the name, and the file is written there.

- The picture is the **whole image at full size**, not only the part that is visible in the window and not at the current zoom. A 6248 × 4176 image gives a 6248 × 4176 picture.
- It is drawn with the **current view state**: Auto on or off, Linked, the channel (RGB, R, G, B, L) and Debayer. Change these first, then export.
- The picture has 8 bits per channel in sRGB. It shows what the screen shows, not the original values, and it carries no header from the file. For the values themselves keep the original file.
- **PNG** keeps every pixel exactly; **JPEG** is smaller (quality 90) and fine for a message.
- The dialog starts in your Pictures folder, or on the Desktop, and never in the folder of the open file. The name is the name of the file with `-view` added, for example `M31-view.png`. You can pick any folder, the folder of the image too: the dialog is what decides, and nothing is written without it.

The original file is never changed, and a file that is open is never replaced: if you pick its own name, the export stops with a message.

## Include the info line

Tick **Include info line** in the Export menu to write the pinned header values (see [Header and pinned values](header-and-pinned-values)) into the bottom left corner of the picture, on the same plate as in the window. The box is available when something is pinned and the file has the values. The tick belongs to the export; it is independent of the info line in the window (**I**).

## Copy to the clipboard

**Copy to clipboard** in the Export menu, **Cmd+Shift+C** on a Mac or **Ctrl+Shift+C** on Windows and Linux puts the same picture on the clipboard, ready to paste into a chat or a document. The usual **Cmd/Ctrl+C** in a text field still copies text.

## Large images

The picture is made in the background, and the status bar shows when it is done or what went wrong. An image of more than 64 million pixels is too large to export. A 60 megapixel colour image needs a few hundred megabytes of memory while the picture is made.
