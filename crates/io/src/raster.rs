//! TIFF, PNG and JPEG readers (see `docs/formats.md`).
//!
//! PNG and JPEG are decoded by the `image` crate, TIFF by the `tiff` crate it is built on (the `image` wrapper cannot
//! return 32-bit gray samples). Every file is one HDU named "Image" with 1 (gray) or 3 (RGB) planes; alpha is dropped
//! and a PNG palette is expanded to RGB. Pixel values are the stored values: 8-bit data is 0..255, 16-bit data 0..65535,
//! floats as stored.
//!
//! `open` reads only the headers (cheap, no pixel decoding). Sizes are checked before anything is allocated: more than
//! 2^30 samples is rejected, an uncompressed TIFF must fit into the file, and the decoders get an allocation limit.

use crate::{
    CardSource, Document, Error, Format, Hdu, HduKind, HeaderCard, Image, ImageInfo, RawScale,
    SampleKind, Value,
};
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageError, Limits};
use rayon::prelude::*;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use tiff::decoder::{Decoder, DecodingResult};
use tiff::tags::Tag;

/// Most samples (width x height x channels) of one image; the decoded planes need 4 bytes per sample.
const MAX_SAMPLES: u64 = 1 << 30;
/// Allocation cap handed to the decoders (the raw decoded image, before the `f32` planes).
const MAX_ALLOC: u64 = 4 << 30;
/// A JPEG is decoded from memory, so its file size is capped.
const MAX_JPEG_BYTES: u64 = 1 << 32;
/// Chunks looked at while searching the PNG header for text; real files have a dozen.
const MAX_PNG_HEADER_CHUNKS: usize = 1000;

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

// ---- model -------------------------------------------------------------------------------------------------------

/// What the headers of a file say; enough to build the [`Hdu`] and to decode.
struct Probe {
    info: ImageInfo,
    /// Samples per pixel in the file, including alpha.
    stride: usize,
    cards: Vec<HeaderCard>,
}

/// A decoded image before it is wrapped into [`Image`].
struct Decoded {
    planes: Vec<Vec<f32>>,
    kind: SampleKind,
}

fn card(key: &str, value: Value, source: CardSource) -> HeaderCard {
    HeaderCard {
        key: key.into(),
        value,
        comment: None,
        source,
    }
}

fn file_card(key: &str, value: Value) -> HeaderCard {
    card(key, value, CardSource::File)
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

fn format_name(format: Format) -> &'static str {
    match format {
        Format::Tiff => "TIFF",
        Format::Png => "PNG",
        Format::Jpeg => "JPEG",
        Format::Fits => "FITS",
        Format::Xisf => "XISF",
    }
}

fn too_large(width: u64, height: u64) -> Error {
    Error::Malformed(format!(
        "The image is too large to open ({width} x {height} pixels)."
    ))
}

/// Rejects empty images and images with more than [`MAX_SAMPLES`] samples (also when the product overflows).
fn check_size(width: u64, height: u64, channels: usize) -> Result<(), Error> {
    if width == 0 || height == 0 {
        return Err(Error::Malformed("The image has no pixels.".into()));
    }
    match width
        .checked_mul(height)
        .and_then(|p| p.checked_mul(channels as u64))
    {
        Some(samples) if samples <= MAX_SAMPLES => Ok(()),
        _ => Err(too_large(width, height)),
    }
}

fn to_usize(v: u64) -> Result<usize, Error> {
    usize::try_from(v).map_err(|_| Error::Malformed("The image is too large to open.".into()))
}

fn io_error(e: io::Error, what: &str) -> Error {
    if e.kind() == io::ErrorKind::UnexpectedEof {
        Error::Malformed(format!("The {what} file is truncated."))
    } else {
        Error::Io(e)
    }
}

fn image_error(e: ImageError, what: &str) -> Error {
    match e {
        ImageError::IoError(e) => io_error(e, what),
        ImageError::Unsupported(e) => Error::Unsupported(format!(
            "This {what} file uses a feature that is not supported ({e})."
        )),
        ImageError::Limits(e) => {
            Error::Malformed(format!("The {what} image is too large to open ({e})."))
        }
        other => Error::Malformed(format!(
            "The {what} file is damaged or incomplete ({other})."
        )),
    }
}

fn tiff_error(e: tiff::TiffError) -> Error {
    match e {
        tiff::TiffError::IoError(e) => io_error(e, "TIFF"),
        tiff::TiffError::UnsupportedError(e) => Error::Unsupported(format!(
            "This TIFF file uses a feature that is not supported ({e})."
        )),
        tiff::TiffError::LimitsExceeded => {
            Error::Malformed("The TIFF image is too large to open.".into())
        }
        other => Error::Malformed(format!("The TIFF file is damaged or incomplete ({other}).")),
    }
}

// ---- format check ------------------------------------------------------------------------------------------------

fn has_signature(format: Format, head: &[u8]) -> bool {
    match format {
        Format::Png => head.starts_with(PNG_MAGIC),
        Format::Jpeg => head.starts_with(&[0xFF, 0xD8, 0xFF]),
        Format::Tiff => {
            head.starts_with(b"II*\0")
                || head.starts_with(b"MM\0*")
                || head.starts_with(b"II+\0")
                || head.starts_with(b"MM\0+")
        }
        Format::Fits | Format::Xisf => false,
    }
}

/// Explains a file that was picked by its extension but does not start like that format.
fn wrong_signature(path: &Path, format: Format, head: &[u8]) -> Error {
    if head.is_empty() {
        return Error::Malformed("The file is empty.".into());
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, |e| format!(".{}", e.to_ascii_lowercase()));
    let other = if head.starts_with(b"GIF8") {
        Some("GIF")
    } else if head.starts_with(b"BM") {
        Some("BMP")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("WebP")
    } else {
        None
    };
    match other {
        Some(other) => Error::Unsupported(format!(
            "The file has the extension {ext} but contains a {other} image, which Siderea Show cannot open."
        )),
        None => Error::Malformed(format!(
            "The file has the extension {ext} but is not a valid {} image.",
            format_name(format)
        )),
    }
}

fn read_head(path: &Path, file: &mut File, format: Format) -> Result<(), Error> {
    let mut head = Vec::with_capacity(16);
    file.by_ref().take(16).read_to_end(&mut head)?;
    if has_signature(format, &head) {
        Ok(())
    } else {
        Err(wrong_signature(path, format, &head))
    }
}

// ---- entry points ------------------------------------------------------------------------------------------------

/// Reads the headers of a TIFF, PNG or JPEG file into a one-HDU [`Document`].
pub(crate) fn open(path: &Path, format: Format) -> Result<Document, Error> {
    let probe = probe(path, format)?;
    let hdu = Hdu {
        index: 0,
        name: "Image".into(),
        kind: HduKind::Image,
        header: probe.cards,
        info: Some(probe.info),
    };
    Ok(Document {
        path: path.to_path_buf(),
        format,
        hdus: vec![hdu],
    })
}

/// Decodes the image of an opened document; `plane` picks one channel of an RGB image as mono.
pub(crate) fn read_image(doc: &Document, hdu: usize, plane: Option<usize>) -> Result<Image, Error> {
    let info = match (hdu, doc.hdus.first().and_then(|h| h.info.as_ref())) {
        (0, Some(info)) => info,
        _ => return Err(Error::Malformed(format!("The file has no image {hdu}."))),
    };
    if plane.is_some_and(|p| p >= info.depth) {
        return Err(Error::Malformed(format!(
            "The image has {} channel(s); channel {} does not exist.",
            info.depth,
            plane.unwrap_or(0)
        )));
    }
    let probe = probe(&doc.path, doc.format)?;
    if probe.info != *info {
        return Err(Error::Malformed(
            "The file has changed since it was opened.".into(),
        ));
    }
    let decoded = match doc.format {
        Format::Png => decode_png(&doc.path)?,
        Format::Jpeg => decode_jpeg(&doc.path)?,
        Format::Tiff => decode_tiff(&doc.path, &probe)?,
        Format::Fits | Format::Xisf => {
            return Err(Error::Unsupported("Not a raster image file.".into()));
        }
    };
    let Decoded { mut planes, kind } = decoded;
    if planes.len() != info.depth || planes.iter().any(|p| p.len() != info.width * info.height) {
        return Err(Error::Malformed(
            "The file has changed since it was opened.".into(),
        ));
    }
    if let Some(p) = plane {
        planes = vec![planes.swap_remove(p)];
    }
    Ok(Image {
        width: info.width,
        height: info.height,
        planes,
        raw: RawScale {
            kind,
            bzero: 0.0,
            bscale: 1.0,
        },
        cfa: None,
        // 8-bit exports are display-referred; 16-bit and float files may be linear stacks.
        nonlinear: kind == SampleKind::U8,
    })
}

fn probe(path: &Path, format: Format) -> Result<Probe, Error> {
    match format {
        Format::Png => probe_png(path),
        Format::Jpeg => probe_jpeg(path),
        Format::Tiff => probe_tiff(path),
        Format::Fits | Format::Xisf => Err(Error::Unsupported("Not a raster image file.".into())),
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    limits
}

/// Splits interleaved samples into planes; `stride` samples per pixel, the first `channels` of them are kept.
fn split_planes<T: Copy + Sync>(
    raw: &[T],
    stride: usize,
    channels: usize,
    conv: impl Fn(T) -> f32 + Sync,
) -> Vec<Vec<f32>> {
    (0..channels)
        .map(|c| {
            raw.par_chunks_exact(stride)
                .map(|pixel| conv(pixel[c]))
                .collect()
        })
        .collect()
}

// ---- EXIF --------------------------------------------------------------------------------------------------------

/// The Exif fields shown in the header.
#[derive(Default)]
struct Exif {
    make: Option<String>,
    model: Option<String>,
    software: Option<String>,
    date_time_original: Option<String>,
    exposure_time: Option<f64>,
    iso: Option<i64>,
}

impl Exif {
    /// Pushes the cards of the fields that are present (software excluded: its source depends on the format).
    fn push_cards(&self, cards: &mut Vec<HeaderCard>) {
        let mut push = |key: &str, value: Value, comment: Option<&str>| {
            let mut c = card(key, value, CardSource::Exif);
            c.comment = comment.map(str::to_string);
            cards.push(c);
        };
        if let Some(v) = &self.make {
            push("Make", Value::Text(v.clone()), None);
        }
        if let Some(v) = &self.model {
            push("Model", Value::Text(v.clone()), None);
        }
        if let Some(v) = &self.date_time_original {
            push("DateTimeOriginal", Value::Text(v.clone()), None);
        }
        if let Some(v) = self.exposure_time {
            push("ExposureTime", Value::Float(v), Some("seconds"));
        }
        if let Some(v) = self.iso {
            push("ISO", Value::Int(v), None);
        }
    }
}

fn clean_ascii(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let s = String::from_utf8_lossy(&bytes[..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn rational(num: u32, den: u32) -> Option<f64> {
    (den != 0).then(|| f64::from(num) / f64::from(den))
}

/// Minimal reader of the Exif block of a JPEG or PNG: a TIFF structure with the camera fields in IFD 0 and in the
/// Exif sub-IFD. Anything out of bounds or of an unexpected type is skipped.
struct ExifReader<'a> {
    data: &'a [u8],
    little: bool,
}

struct ExifEntry {
    tag: u16,
    ty: u16,
    count: usize,
    /// Offset of the 4-byte value field.
    field: usize,
}

impl<'a> ExifReader<'a> {
    fn u16_at(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    fn entries(&self, ifd: usize) -> Vec<ExifEntry> {
        let Some(n) = self.u16_at(ifd) else {
            return Vec::new();
        };
        (0..usize::from(n))
            .filter_map(|i| {
                let at = ifd + 2 + i * 12;
                Some(ExifEntry {
                    tag: self.u16_at(at)?,
                    ty: self.u16_at(at + 2)?,
                    count: usize::try_from(self.u32_at(at + 4)?).ok()?,
                    field: at + 8,
                })
            })
            .collect()
    }

    /// Start and length of the value: in the field itself when it fits into 4 bytes, else where the field points.
    fn locate(&self, e: &ExifEntry) -> Option<(usize, usize)> {
        let size = match e.ty {
            1 | 2 => 1,
            3 => 2,
            4 => 4,
            5 => 8,
            _ => return None,
        };
        let len = e.count.checked_mul(size)?;
        let start = if len <= 4 {
            e.field
        } else {
            usize::try_from(self.u32_at(e.field)?).ok()?
        };
        self.data.get(start..start.checked_add(len)?)?;
        Some((start, len))
    }

    fn ascii(&self, e: &ExifEntry) -> Option<String> {
        if e.ty != 2 {
            return None;
        }
        let (start, len) = self.locate(e)?;
        clean_ascii(&self.data[start..start + len])
    }

    fn unsigned(&self, e: &ExifEntry) -> Option<u32> {
        let (start, _) = self.locate(e)?;
        match e.ty {
            3 => self.u16_at(start).map(u32::from),
            4 => self.u32_at(start),
            _ => None,
        }
    }

    fn rational(&self, e: &ExifEntry) -> Option<f64> {
        if e.ty != 5 {
            return None;
        }
        let (start, _) = self.locate(e)?;
        rational(self.u32_at(start)?, self.u32_at(start + 4)?)
    }
}

/// Parses an Exif block; `data` may start with the `Exif\0\0` marker of a JPEG APP1 segment.
fn parse_exif(data: &[u8]) -> Exif {
    let data = data.strip_prefix(b"Exif\0\0").unwrap_or(data);
    let mut exif = Exif::default();
    let little = match data.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return exif,
    };
    let reader = ExifReader { data, little };
    if reader.u16_at(2) != Some(42) {
        return exif;
    }
    let Some(ifd0) = reader.u32_at(4).and_then(|o| usize::try_from(o).ok()) else {
        return exif;
    };
    let mut exif_ifd = None;
    for e in reader.entries(ifd0) {
        match e.tag {
            0x010F => exif.make = reader.ascii(&e),
            0x0110 => exif.model = reader.ascii(&e),
            0x0131 => exif.software = reader.ascii(&e),
            0x8769 => exif_ifd = reader.unsigned(&e).and_then(|o| usize::try_from(o).ok()),
            _ => {}
        }
    }
    if let Some(ifd) = exif_ifd {
        for e in reader.entries(ifd) {
            match e.tag {
                0x829A => exif.exposure_time = reader.rational(&e),
                0x8827 => exif.iso = reader.unsigned(&e).map(i64::from),
                0x9003 => exif.date_time_original = reader.ascii(&e),
                _ => {}
            }
        }
    }
    exif
}

// ---- PNG ---------------------------------------------------------------------------------------------------------

struct PngHeader {
    width: u64,
    height: u64,
    bit_depth: u8,
    color_type: u8,
    software: Option<String>,
}

/// Reads IHDR and the `Software` text chunk (when it comes before the pixel data) without decoding anything.
fn png_header(path: &Path) -> Result<PngHeader, Error> {
    let mut file = File::open(path)?;
    read_head(path, &mut file, Format::Png)?;
    let mut r = BufReader::new(file);
    r.seek(SeekFrom::Start(8))?;
    let mut ihdr = [0u8; 8 + 13];
    r.read_exact(&mut ihdr).map_err(|e| io_error(e, "PNG"))?;
    if &ihdr[4..8] != b"IHDR" {
        return Err(Error::Malformed(
            "The PNG file is damaged: its header chunk is missing.".into(),
        ));
    }
    let be32 = |at: usize| {
        u64::from(u32::from_be_bytes([
            ihdr[at],
            ihdr[at + 1],
            ihdr[at + 2],
            ihdr[at + 3],
        ]))
    };
    let mut header = PngHeader {
        width: be32(8),
        height: be32(12),
        bit_depth: ihdr[16],
        color_type: ihdr[17],
        software: None,
    };
    // Skip the CRC of IHDR, then look through the chunks before the pixel data.
    if r.seek_relative(4).is_err() {
        return Ok(header);
    }
    for _ in 0..MAX_PNG_HEADER_CHUNKS {
        let mut head = [0u8; 8];
        if r.read_exact(&mut head).is_err() {
            break;
        }
        let len = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        match &head[4..8] {
            b"IDAT" | b"IEND" => break,
            b"tEXt" if len <= 1 << 16 => {
                let mut body = vec![0u8; len as usize];
                if r.read_exact(&mut body).is_err() {
                    break;
                }
                if let Some(nul) = body.iter().position(|&b| b == 0)
                    && &body[..nul] == b"Software"
                {
                    // tEXt is Latin-1.
                    let value: String = body[nul + 1..].iter().map(|&b| char::from(b)).collect();
                    header.software = Some(value.trim().to_string()).filter(|s| !s.is_empty());
                }
                if r.seek_relative(4).is_err() {
                    break;
                }
            }
            _ => {
                let Ok(skip) = i64::try_from(len + 4) else {
                    break;
                };
                if r.seek_relative(skip).is_err() {
                    break;
                }
            }
        }
    }
    Ok(header)
}

fn probe_png(path: &Path) -> Result<Probe, Error> {
    let h = png_header(path)?;
    let (depth, color) = match h.color_type {
        0 => (1, "Grayscale"),
        2 => (3, "RGB"),
        3 => (3, "Palette"),
        4 => (1, "Grayscale + alpha"),
        6 => (3, "RGB + alpha"),
        other => {
            return Err(Error::Malformed(format!(
                "The PNG file is damaged: unknown colour type {other}."
            )));
        }
    };
    let stride = match h.color_type {
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 1,
    };
    check_size(h.width, h.height, depth)?;
    let sample = if h.bit_depth == 16 {
        SampleKind::U16
    } else {
        SampleKind::U8
    };
    let mut cards = vec![
        file_card("Format", text("PNG")),
        file_card("Width", Value::Int(h.width as i64)),
        file_card("Height", Value::Int(h.height as i64)),
        file_card("Bit depth", Value::Int(i64::from(h.bit_depth))),
        file_card("Color type", text(color)),
    ];
    // The decoder collects the Exif chunk while reading the headers.
    let file = File::open(path)?;
    let mut decoder = image::codecs::png::PngDecoder::new(BufReader::new(file))
        .map_err(|e| image_error(e, "PNG"))?;
    let exif = decoder
        .exif_metadata()
        .ok()
        .flatten()
        .map(|bytes| parse_exif(&bytes))
        .unwrap_or_default();
    match (&h.software, &exif.software) {
        (Some(s), _) => cards.push(file_card("Software", Value::Text(s.clone()))),
        (None, Some(s)) => cards.push(card("Software", Value::Text(s.clone()), CardSource::Exif)),
        (None, None) => {}
    }
    exif.push_cards(&mut cards);
    Ok(Probe {
        info: ImageInfo {
            width: to_usize(h.width)?,
            height: to_usize(h.height)?,
            depth,
            sample,
            compression: None,
        },
        stride,
        cards,
    })
}

fn decode_png(path: &Path) -> Result<Decoded, Error> {
    let file = File::open(path)?;
    let mut decoder = image::codecs::png::PngDecoder::new(BufReader::new(file))
        .map_err(|e| image_error(e, "PNG"))?;
    decoder
        .set_limits(limits())
        .map_err(|e| image_error(e, "PNG"))?;
    let img = DynamicImage::from_decoder(decoder).map_err(|e| image_error(e, "PNG"))?;
    from_dynamic(&img)
}

/// Planes of a decoded 8- or 16-bit gray or RGB image; alpha is dropped.
fn from_dynamic(img: &DynamicImage) -> Result<Decoded, Error> {
    let u8s = |raw: &[u8], stride: usize, channels: usize| Decoded {
        planes: split_planes(raw, stride, channels, f32::from),
        kind: SampleKind::U8,
    };
    let u16s = |raw: &[u16], stride: usize, channels: usize| Decoded {
        planes: split_planes(raw, stride, channels, f32::from),
        kind: SampleKind::U16,
    };
    Ok(match img {
        DynamicImage::ImageLuma8(b) => u8s(b.as_raw(), 1, 1),
        DynamicImage::ImageLumaA8(b) => u8s(b.as_raw(), 2, 1),
        DynamicImage::ImageRgb8(b) => u8s(b.as_raw(), 3, 3),
        DynamicImage::ImageRgba8(b) => u8s(b.as_raw(), 4, 3),
        DynamicImage::ImageLuma16(b) => u16s(b.as_raw(), 1, 1),
        DynamicImage::ImageLumaA16(b) => u16s(b.as_raw(), 2, 1),
        DynamicImage::ImageRgb16(b) => u16s(b.as_raw(), 3, 3),
        DynamicImage::ImageRgba16(b) => u16s(b.as_raw(), 4, 3),
        _ => {
            return Err(Error::Unsupported(
                "The decoder returned a pixel format that Siderea Show cannot show.".into(),
            ));
        }
    })
}

// ---- JPEG --------------------------------------------------------------------------------------------------------

/// The decoder shows a truncated JPEG as a partly grey image; an end-of-image marker (FF D9) near the end of the
/// file tells a complete file from a cut one (the marker cannot occur inside the entropy-coded data).
fn check_jpeg_end(file: &mut File) -> Result<(), Error> {
    const TAIL: u64 = 1 << 16;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
    let mut tail = Vec::new();
    file.by_ref().take(TAIL).read_to_end(&mut tail)?;
    if tail.windows(2).any(|w| w == [0xFF, 0xD9]) {
        Ok(())
    } else {
        Err(Error::Malformed("The JPEG file is truncated.".into()))
    }
}

fn jpeg_decoder(path: &Path) -> Result<image::codecs::jpeg::JpegDecoder<BufReader<File>>, Error> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() > MAX_JPEG_BYTES {
        return Err(Error::Unsupported(
            "The JPEG file is too large to open.".into(),
        ));
    }
    read_head(path, &mut file, Format::Jpeg)?;
    check_jpeg_end(&mut file)?;
    file.seek(SeekFrom::Start(0))?;
    image::codecs::jpeg::JpegDecoder::new(BufReader::new(file)).map_err(|e| image_error(e, "JPEG"))
}

fn probe_jpeg(path: &Path) -> Result<Probe, Error> {
    let mut decoder = jpeg_decoder(path)?;
    let (width, height) = decoder.dimensions();
    let (depth, stride, color) = match decoder.original_color_type() {
        ExtendedColorType::L8 => (1, 1, "Grayscale"),
        ExtendedColorType::Rgb8 => (3, 3, "RGB"),
        ExtendedColorType::Cmyk8 => (3, 3, "CMYK (shown as RGB)"),
        other => {
            return Err(Error::Unsupported(format!(
                "JPEG files with the colour layout {other:?} are not supported."
            )));
        }
    };
    check_size(u64::from(width), u64::from(height), depth)?;
    let exif = decoder
        .exif_metadata()
        .ok()
        .flatten()
        .map(|bytes| parse_exif(&bytes))
        .unwrap_or_default();
    let mut cards = vec![
        file_card("Format", text("JPEG")),
        file_card("Width", Value::Int(i64::from(width))),
        file_card("Height", Value::Int(i64::from(height))),
        file_card("Bit depth", Value::Int(8)),
        file_card("Color type", text(color)),
    ];
    if let Some(s) = &exif.software {
        cards.push(card("Software", Value::Text(s.clone()), CardSource::Exif));
    }
    exif.push_cards(&mut cards);
    Ok(Probe {
        info: ImageInfo {
            width: to_usize(u64::from(width))?,
            height: to_usize(u64::from(height))?,
            depth,
            sample: SampleKind::U8,
            compression: None,
        },
        stride,
        cards,
    })
}

fn decode_jpeg(path: &Path) -> Result<Decoded, Error> {
    let mut decoder = jpeg_decoder(path)?;
    decoder
        .set_limits(limits())
        .map_err(|e| image_error(e, "JPEG"))?;
    let img = DynamicImage::from_decoder(decoder).map_err(|e| image_error(e, "JPEG"))?;
    from_dynamic(&img)
}

// ---- TIFF --------------------------------------------------------------------------------------------------------

/// How the samples of a TIFF map to planes.
struct TiffLayout {
    /// Samples per pixel in the file.
    stride: usize,
    /// Planes of the model: 1 or 3.
    depth: usize,
    kind: SampleKind,
    bits: u8,
    color: &'static str,
    sample_format: &'static str,
}

fn tiff_decoder(path: &Path) -> Result<(Decoder<BufReader<File>>, u64), Error> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    read_head(path, &mut file, Format::Tiff)?;
    file.seek(SeekFrom::Start(0))?;
    let mut tiff_limits = tiff::decoder::Limits::default();
    tiff_limits.decoding_buffer_size = usize::try_from(MAX_ALLOC).unwrap_or(usize::MAX);
    let decoder = Decoder::new(BufReader::new(file))
        .map_err(tiff_error)?
        .with_limits(tiff_limits);
    Ok((decoder, len))
}

fn tiff_layout(color: tiff::ColorType, sample_format: u16) -> Result<TiffLayout, Error> {
    use tiff::ColorType as C;
    let (stride, depth, bits, name) = match color {
        C::Gray(b) => (1, 1, b, "Grayscale"),
        C::GrayA(b) => (2, 1, b, "Grayscale + alpha"),
        C::RGB(b) => (3, 3, b, "RGB"),
        C::RGBA(b) => (4, 3, b, "RGB + alpha"),
        C::CMYK(_) | C::CMYKA(_) => {
            return Err(Error::Unsupported(
                "CMYK TIFF files are not supported.".into(),
            ));
        }
        C::YCbCr(_) => {
            return Err(Error::Unsupported(
                "YCbCr TIFF files are not supported.".into(),
            ));
        }
        _ => {
            return Err(Error::Unsupported(
                "This colour layout of TIFF files is not supported.".into(),
            ));
        }
    };
    // 1 = unsigned integer (also the default), 2 = signed integer, 3 = floating point.
    let (kind, sample_format) = match (sample_format, bits) {
        (1, 8) => (SampleKind::U8, "Unsigned integer"),
        (1, 16) => (SampleKind::U16, "Unsigned integer"),
        (1, 32) => (SampleKind::U32, "Unsigned integer"),
        (2, 16) => (SampleKind::I16, "Signed integer"),
        (2, 32) => (SampleKind::I32, "Signed integer"),
        (2, 64) => (SampleKind::I64, "Signed integer"),
        (3, 16 | 32) => (SampleKind::F32, "Floating point"),
        (3, 64) => (SampleKind::F64, "Floating point"),
        _ => {
            return Err(Error::Unsupported(format!(
                "TIFF files with {bits}-bit samples of this type are not supported."
            )));
        }
    };
    Ok(TiffLayout {
        stride,
        depth,
        kind,
        bits,
        color: name,
        sample_format,
    })
}

fn compression_name(code: u16) -> String {
    match code {
        1 => "None".into(),
        2 => "CCITT RLE".into(),
        3 => "CCITT Group 3".into(),
        4 => "CCITT Group 4".into(),
        5 => "LZW".into(),
        6 | 7 => "JPEG".into(),
        8 | 32946 => "Deflate".into(),
        32773 => "PackBits".into(),
        50000 => "ZSTD".into(),
        50001 => "WebP".into(),
        other => format!("Unknown ({other})"),
    }
}

fn tiff_ascii(decoder: &mut Decoder<BufReader<File>>, tag: Tag) -> Option<String> {
    let value = decoder.find_tag(tag).ok().flatten()?.into_string().ok()?;
    clean_ascii(value.as_bytes())
}

/// Camera fields of the first image: Make, Model and Software live in IFD 0, the rest in the Exif sub-IFD.
fn tiff_exif(decoder: &mut Decoder<BufReader<File>>) -> Exif {
    let mut exif = Exif {
        make: tiff_ascii(decoder, Tag::Make),
        model: tiff_ascii(decoder, Tag::Model),
        software: tiff_ascii(decoder, Tag::Software),
        ..Exif::default()
    };
    let dir = decoder
        .find_tag(Tag::ExifDirectory)
        .ok()
        .flatten()
        .and_then(|v| v.into_ifd_pointer().ok())
        .and_then(|ptr| decoder.read_directory(ptr).ok());
    if let Some(dir) = dir {
        let mut tags = decoder.read_directory_tags(&dir);
        exif.date_time_original = tags
            .find_tag(Tag::Unknown(0x9003))
            .ok()
            .flatten()
            .and_then(|v| v.into_string().ok())
            .and_then(|s| clean_ascii(s.as_bytes()));
        exif.exposure_time =
            tags.find_tag(Tag::Unknown(0x829A))
                .ok()
                .flatten()
                .and_then(|v| match v {
                    tiff::decoder::ifd::Value::Rational(n, d) => rational(n, d),
                    _ => None,
                });
        exif.iso = tags
            .find_tag_unsigned::<u32>(Tag::Unknown(0x8827))
            .ok()
            .flatten()
            .map(i64::from);
    }
    exif
}

fn probe_tiff(path: &Path) -> Result<Probe, Error> {
    let (mut decoder, file_len) = tiff_decoder(path)?;
    let (width, height) = decoder.dimensions().map_err(tiff_error)?;
    let color = decoder.colortype().map_err(tiff_error)?;
    let sample_format = decoder
        .find_tag_unsigned_vec::<u16>(Tag::SampleFormat)
        .ok()
        .flatten()
        .and_then(|v| v.first().copied())
        .unwrap_or(1);
    let compression = decoder
        .find_tag_unsigned::<u16>(Tag::Compression)
        .ok()
        .flatten()
        .unwrap_or(1);
    let layout = tiff_layout(color, sample_format)?;
    check_size(u64::from(width), u64::from(height), layout.stride)?;
    // Uncompressed pixel data cannot be smaller than the geometry says.
    let bytes_per_sample = u64::from(layout.bits).div_ceil(8);
    let needed = u64::from(width) * u64::from(height) * layout.stride as u64 * bytes_per_sample;
    if compression == 1 && needed > file_len {
        return Err(Error::Malformed(format!(
            "The TIFF file is damaged: it is smaller ({file_len} bytes) than its {width} x {height} pixels need ({needed} bytes)."
        )));
    }
    let exif = tiff_exif(&mut decoder);
    let mut cards = vec![
        file_card("Format", text("TIFF")),
        file_card("Width", Value::Int(i64::from(width))),
        file_card("Height", Value::Int(i64::from(height))),
        file_card("Bit depth", Value::Int(i64::from(layout.bits))),
        file_card("Color type", text(layout.color)),
        file_card("Sample format", text(layout.sample_format)),
        file_card("Compression", Value::Text(compression_name(compression))),
    ];
    if let Some(s) = &exif.software {
        cards.push(file_card("Software", Value::Text(s.clone())));
    }
    exif.push_cards(&mut cards);
    Ok(Probe {
        info: ImageInfo {
            width: to_usize(u64::from(width))?,
            height: to_usize(u64::from(height))?,
            depth: layout.depth,
            sample: layout.kind,
            compression: (compression != 1).then(|| compression_name(compression)),
        },
        stride: layout.stride,
        cards,
    })
}

fn decode_tiff(path: &Path, probe: &Probe) -> Result<Decoded, Error> {
    let (mut decoder, _) = tiff_decoder(path)?;
    let color = decoder.colortype().map_err(tiff_error)?;
    let sample_format = decoder
        .find_tag_unsigned_vec::<u16>(Tag::SampleFormat)
        .ok()
        .flatten()
        .and_then(|v| v.first().copied())
        .unwrap_or(1);
    let layout = tiff_layout(color, sample_format)?;
    let mut result = DecodingResult::U8(Vec::new());
    let buffer = decoder
        .read_image_to_buffer(&mut result)
        .map_err(tiff_error)?;
    let pixels = probe.info.width * probe.info.height;
    // A planar file stores its planes one after the other; the reader falls back to the first plane when all do not fit.
    let planar = buffer.planes > 1;
    if planar && result.as_buffer(0).as_bytes().len() < buffer.complete_len {
        return Err(Error::Malformed(
            "The TIFF image is too large to open.".into(),
        ));
    }
    let take = layout.depth;

    macro_rules! planes_of {
        ($raw:expr, $conv:expr) => {
            tiff_planes($raw, pixels, probe.stride, take, planar, $conv)?
        };
    }
    let planes = match &result {
        DecodingResult::U8(v) => planes_of!(v, f32::from),
        DecodingResult::U16(v) => planes_of!(v, f32::from),
        DecodingResult::U32(v) => planes_of!(v, |x: u32| x as f32),
        DecodingResult::I16(v) => planes_of!(v, f32::from),
        DecodingResult::I32(v) => planes_of!(v, |x: i32| x as f32),
        DecodingResult::I64(v) => planes_of!(v, |x: i64| x as f32),
        DecodingResult::F16(v) => planes_of!(v, f32::from),
        DecodingResult::F32(v) => planes_of!(v, |x: f32| x),
        DecodingResult::F64(v) => planes_of!(v, |x: f64| x as f32),
        _ => {
            return Err(Error::Unsupported(
                "This sample type of TIFF files is not supported.".into(),
            ));
        }
    };
    Ok(Decoded {
        planes,
        kind: layout.kind,
    })
}

/// Splits the decoded samples of a TIFF into `take` planes, for chunky (interleaved) and planar files.
fn tiff_planes<T: Copy + Sync>(
    raw: &[T],
    pixels: usize,
    stride: usize,
    take: usize,
    planar: bool,
    conv: impl Fn(T) -> f32 + Sync,
) -> Result<Vec<Vec<f32>>, Error> {
    let short = || {
        Error::Malformed(
            "The TIFF file is damaged: it holds fewer pixels than its header says.".into(),
        )
    };
    if planar {
        (0..take)
            .map(|c| {
                let plane = raw.get(c * pixels..(c + 1) * pixels).ok_or_else(short)?;
                Ok(plane.par_iter().map(|&x| conv(x)).collect())
            })
            .collect()
    } else {
        if raw.len() < pixels * stride {
            return Err(short());
        }
        Ok(split_planes(&raw[..pixels * stride], stride, take, conv))
    }
}
