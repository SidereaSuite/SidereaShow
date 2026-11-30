---
title: Supported formats
group: Reference
order: 8
---
# Supported formats

Siderea Show reads the file itself, not just its name: a file with the wrong extension still opens when you drop it onto the window and its content is a supported format. (The Open dialog lists only the extensions in the table.)

| Format | Extensions | Notes |
|---|---|---|
| FITS | `.fit` `.fits` `.fts` | 8, 16, 32 and 64-bit integers and 32 and 64-bit floating point, mono, colour (three planes) and cubes; several HDUs |
| FITS, tile-compressed | `.fz` | see below |
| XISF | `.xisf` | PixInsight and Siril files, one or more images; compressed with zlib, LZ4 or Zstandard |
| TIFF | `.tif` `.tiff` | 8, 16, 32 and 64-bit integers and 16, 32 and 64-bit floating point, grey and RGB |
| PNG | `.png` | 8 and 16 bits, grey, RGB, with or without alpha, palette |
| JPEG | `.jpg` `.jpeg` | grey and RGB |

## FITS

- 16-bit images stored with `BZERO 32768`, the usual format of astronomy cameras, show the camera ADU in the pixel read-out.
- A Bayer pattern is read from `BAYERPAT`, with `XBAYROFF` and `YBAYROFF`. Rows are shown as in PixInsight and Siril: the first row of the file is the bottom of the image, unless `ROWORDER` says `TOP-DOWN`.
- A file with several images lists them in the **HDU** menu. Tables and other parts without pixels are not listed.

## Compressed FITS (.fz)

The compression of `fpack` is read when it is one of these:

| Compression | |
|---|---|
| `RICE_1` | yes |
| `GZIP_1` and `GZIP_2` | yes |
| `NOCOMPRESS` | yes |
| `HCOMPRESS_1`, `PLIO_1` | **not supported**: the header opens, the image does not |

Floating-point images quantised with or without dither are restored.

## XISF

Monolithic XISF files are read: the header and the data in one file. **Distributed XISF** files (a separate header file, `.xish`) are not supported. Complex numbers, 64-bit integers and the Lab colour space are not supported either. The orientation of the image is ignored.

## TIFF, PNG and JPEG

- 8-bit files open with Auto off, because they are nearly always finished, stretched exports.
- **Not supported TIFF:** palette TIFF, CMYK, YCbCr, Lab, files with fewer than 8 bits per sample, 8-bit signed, and files with more channels than RGB plus alpha.
- Alpha channels are ignored. Of a multi-page TIFF only the first page is shown.
- The orientation tag of a photo is not applied, so a phone photo taken upright can appear turned.

## Limits

- An image can have at most **2^29 samples** (about 537 million: width × height × channels). That is about 537 megapixels of mono or 179 megapixels of RGB. Larger files are refused with a message, not opened. This holds for every format, plain FITS included.
- A JPEG file can be at most 1 GiB.
- A file that is cut off, damaged or only partly copied shows an error instead of a half image.
