//! TIFF, PNG and JPEG readers (see `docs/formats.md`).
//!
//! PNG and JPEG are decoded by the `image` crate, TIFF by the `tiff` crate it is built on (the `image` wrapper cannot
//! return 32-bit gray samples). Every file is one HDU named "Image" with 1 (gray) or 3 (RGB) planes; alpha is dropped
//! and a PNG palette is expanded to RGB. Pixel values are the stored values: 8-bit data is 0..255, 16-bit data 0..65535,
//! floats as stored.
//!
//! `open` reads only the headers (cheap, no pixel decoding). Sizes are checked before anything is allocated: more than
//! 2^29 samples is rejected, an uncompressed TIFF must fit into the file, and the decoders get an allocation limit.

use crate::{
    CardSource, Document, Error, Format, Hdu, HduKind, HeaderCard, Image, ImageInfo, RawScale,
    SampleKind, Value,
};
use image::{ColorType, ExtendedColorType, ImageDecoder, ImageError, Limits};
use rayon::prelude::*;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use tiff::decoder::Decoder;
use tiff::tags::Tag;

/// Most samples (width x height x channels) of one image; the decoded planes need 4 bytes per sample.
const MAX_SAMPLES: u64 = 1 << 29;
/// Allocation cap handed to the decoders (the raw decoded image, before the `f32` planes).
const MAX_ALLOC: u64 = 4 << 30;
/// A JPEG is decoded from memory, so its file size is capped.
const MAX_JPEG_BYTES: u64 = 1 << 30;
/// Chunks looked at while searching the PNG header for text; real files have a dozen.
const MAX_PNG_HEADER_CHUNKS: usize = 1000;

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

// ---- model -------------------------------------------------------------------------------------------------------

/// What the headers of a file say; enough to build the [`Hdu`] and to decode.
struct Probe {
    info: ImageInfo,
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
    let decoded = match doc.format {
        Format::Png => decode_png(&doc.path)?,
        Format::Jpeg => decode_jpeg(&doc.path)?,
        Format::Tiff => decode_tiff(&doc.path)?,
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

fn too_large_to_open(samples: usize) -> Error {
    Error::Unsupported(format!(
        "This image is too large to open ({samples} samples)."
    ))
}

/// A zero-filled vector of `n` items that reports an allocation failure instead of aborting.
fn zeroed<T: Clone + Default>(n: usize, samples: usize) -> Result<Vec<T>, Error> {
    let mut v = Vec::new();
    v.try_reserve_exact(n)
        .map_err(|_| too_large_to_open(samples))?;
    v.resize(n, T::default());
    Ok(v)
}

/// Sample types of a decoded buffer; the bytes are in native byte order.
#[derive(Clone, Copy)]
enum Sample {
    U8,
    U16,
    U32,
    I16,
    I32,
    I64,
    F16,
    F32,
    F64,
}

impl Sample {
    fn size(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 | Self::I16 | Self::F16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::I64 | Self::F64 => 8,
        }
    }

    fn kind(self) -> SampleKind {
        match self {
            Self::U8 => SampleKind::U8,
            Self::U16 => SampleKind::U16,
            Self::U32 => SampleKind::U32,
            Self::I16 => SampleKind::I16,
            Self::I32 => SampleKind::I32,
            Self::I64 => SampleKind::I64,
            Self::F16 | Self::F32 => SampleKind::F32,
            Self::F64 => SampleKind::F64,
        }
    }
}

/// Where the samples of a decoded byte buffer are.
struct RawLayout {
    sample: Sample,
    /// Samples per pixel in an interleaved buffer, including alpha.
    stride: usize,
    /// Planar buffer: bytes from the start of one plane to the next; `None` for interleaved samples.
    plane_bytes: Option<usize>,
    pixels: usize,
    /// Planes of the model that are taken (1 or 3); alpha and anything after it is dropped.
    channels: usize,
}

/// Converts the bytes of a decoded image into `f32` planes (one fallible allocation per plane).
fn planes_from_raw(raw: &[u8], l: &RawLayout) -> Result<Vec<Vec<f32>>, Error> {
    let size = l.sample.size();
    let needed = match l.plane_bytes {
        Some(pb) => pb
            .checked_mul(l.channels - 1)
            .and_then(|v| v.checked_add(l.pixels.checked_mul(size)?)),
        None => l
            .pixels
            .checked_mul(l.stride)
            .and_then(|v| v.checked_mul(size)),
    };
    if needed.is_none_or(|n| raw.len() < n) {
        return Err(Error::Malformed(
            "The image is damaged: it holds fewer pixels than its header says.".into(),
        ));
    }
    match l.sample {
        Sample::U8 => build_planes(raw, l, |b| f32::from(b[0])),
        Sample::U16 => build_planes(raw, l, |b| f32::from(u16::from_ne_bytes([b[0], b[1]]))),
        Sample::I16 => build_planes(raw, l, |b| f32::from(i16::from_ne_bytes([b[0], b[1]]))),
        Sample::F16 => build_planes(raw, l, |b| half_to_f32(u16::from_ne_bytes([b[0], b[1]]))),
        Sample::U32 => build_planes(raw, l, |b| {
            u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as f32
        }),
        Sample::I32 => build_planes(raw, l, |b| {
            i32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as f32
        }),
        Sample::F32 => build_planes(raw, l, |b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]])),
        Sample::I64 => build_planes(raw, l, |b| {
            i64::from_ne_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
        }),
        Sample::F64 => build_planes(raw, l, |b| {
            f64::from_ne_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
        }),
    }
}

/// IEEE 754 half precision to `f32`.
fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1F);
    let fraction = f32::from(bits & 0x03FF);
    match exponent {
        0 => sign * fraction * 2f32.powi(-24),
        0x1F if fraction == 0.0 => sign * f32::INFINITY,
        0x1F => f32::NAN,
        e => sign * (1.0 + fraction / 1024.0) * 2f32.powi(e - 15),
    }
}

/// `raw` is long enough for `l` (checked by the caller), so the slices below are in bounds.
fn build_planes(
    raw: &[u8],
    l: &RawLayout,
    conv: impl Fn(&[u8]) -> f32 + Sync,
) -> Result<Vec<Vec<f32>>, Error> {
    let size = l.sample.size();
    (0..l.channels)
        .map(|c| {
            let mut plane = zeroed::<f32>(l.pixels, l.pixels.saturating_mul(l.channels))?;
            plane.par_iter_mut().enumerate().for_each(|(i, out)| {
                let at = match l.plane_bytes {
                    Some(pb) => c * pb + i * size,
                    None => (i * l.stride + c) * size,
                };
                *out = conv(&raw[at..at + size]);
            });
            Ok(plane)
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
    /// Only BYTE, ASCII, SHORT, LONG and RATIONAL values are located; any other type is skipped.
    fn locate(&self, e: &ExifEntry) -> Option<(usize, usize)> {
        let size = match e.ty {
            1 | 2 => 1,
            3 => 2,
            4 => 4,
            5 => 8,
            _ => return None,
        };
        let len = e.count.checked_mul(size)?;
        // An empty value has no bytes to read (the field then belongs to nobody).
        if len == 0 {
            return None;
        }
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

    /// The first SHORT or LONG value (ISO and the Exif pointer have one; a longer list is read as its first item).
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

/// The PNG header with its size already checked, plus the model's channel count and the colour type's name.
fn png_geometry(path: &Path) -> Result<(PngHeader, usize, &'static str), Error> {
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
    check_size(h.width, h.height, depth)?;
    Ok((h, depth, color))
}

fn probe_png(path: &Path) -> Result<Probe, Error> {
    let (h, depth, color) = png_geometry(path)?;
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
        file_card("Compression", text("Deflate")),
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
        cards,
    })
}

/// Layout of the buffer an `image` decoder fills for this colour type (8- or 16-bit gray or RGB, alpha dropped).
fn dynamic_layout(color: ColorType, pixels: usize) -> Result<RawLayout, Error> {
    let (sample, stride, channels) = match color {
        ColorType::L8 => (Sample::U8, 1, 1),
        ColorType::La8 => (Sample::U8, 2, 1),
        ColorType::Rgb8 => (Sample::U8, 3, 3),
        ColorType::Rgba8 => (Sample::U8, 4, 3),
        ColorType::L16 => (Sample::U16, 1, 1),
        ColorType::La16 => (Sample::U16, 2, 1),
        ColorType::Rgb16 => (Sample::U16, 3, 3),
        ColorType::Rgba16 => (Sample::U16, 4, 3),
        _ => {
            return Err(Error::Unsupported(
                "The decoder returned a pixel format that Siderea Show cannot show.".into(),
            ));
        }
    };
    Ok(RawLayout {
        sample,
        stride,
        plane_bytes: None,
        pixels,
        channels,
    })
}

/// Decodes into a buffer that is allocated fallibly, then converts it to planes.
fn decode_with<D: ImageDecoder>(mut decoder: D, what: &str) -> Result<Decoded, Error> {
    decoder
        .set_limits(limits())
        .map_err(|e| image_error(e, what))?;
    let (width, height) = decoder.dimensions();
    let pixels = to_usize(u64::from(width) * u64::from(height))?;
    let layout = dynamic_layout(decoder.color_type(), pixels)?;
    let bytes = to_usize(decoder.total_bytes())?;
    let mut buf = zeroed::<u8>(bytes, pixels.saturating_mul(layout.stride))?;
    decoder
        .read_image(&mut buf)
        .map_err(|e| image_error(e, what))?;
    Ok(Decoded {
        planes: planes_from_raw(&buf, &layout)?,
        kind: layout.sample.kind(),
    })
}

fn decode_png(path: &Path) -> Result<Decoded, Error> {
    png_geometry(path)?;
    let file = File::open(path)?;
    let decoder = image::codecs::png::PngDecoder::new(BufReader::new(file))
        .map_err(|e| image_error(e, "PNG"))?;
    decode_with(decoder, "PNG")
}

// ---- JPEG --------------------------------------------------------------------------------------------------------

/// True if the marker structure of the file is complete up to an end-of-image marker (FF D9). The decoder shows a
/// truncated JPEG as a partly grey image, so this tells a complete file from a cut one. The segments are walked
/// by their lengths, so an `FF D9` inside an embedded Exif thumbnail does not count, and data after the marker
/// (motion-photo videos, trailers) is ignored.
fn jpeg_is_complete(d: &[u8]) -> bool {
    let mut i = 2; // after SOI
    loop {
        if d.get(i) != Some(&0xFF) {
            return false;
        }
        // Fill bytes before a marker.
        while d.get(i + 1) == Some(&0xFF) {
            i += 1;
        }
        let Some(&marker) = d.get(i + 1) else {
            return false;
        };
        i += 2;
        match marker {
            0xD9 => return true,
            // Markers without a length: TEM, RSTn, SOI.
            0x01 | 0xD0..=0xD8 => {}
            _ => {
                let (Some(&hi), Some(&lo)) = (d.get(i), d.get(i + 1)) else {
                    return false;
                };
                let len = usize::from(u16::from_be_bytes([hi, lo]));
                if len < 2 {
                    return false;
                }
                i += len;
                if marker == 0xDA {
                    // Entropy-coded data runs to the next marker; FF 00 is a stuffed byte, FF Dn a restart.
                    loop {
                        match d.get(i) {
                            None => return false,
                            Some(&0xFF) => match d.get(i + 1) {
                                None => return false,
                                Some(0x00 | 0xD0..=0xD7) => i += 2,
                                Some(_) => break,
                            },
                            Some(_) => i += 1,
                        }
                    }
                }
            }
        }
    }
}

type JpegDecoder = image::codecs::jpeg::JpegDecoder<io::Cursor<Vec<u8>>>;

/// Reads the whole file (the decoder needs it in memory anyway), checks signature and completeness.
fn jpeg_decoder(path: &Path) -> Result<JpegDecoder, Error> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() > MAX_JPEG_BYTES {
        return Err(Error::Unsupported(
            "The JPEG file is too large to open.".into(),
        ));
    }
    let mut data = Vec::new();
    data.try_reserve_exact(usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX))
        .map_err(|_| Error::Unsupported("The JPEG file is too large to open.".into()))?;
    file.by_ref()
        .take(MAX_JPEG_BYTES + 1)
        .read_to_end(&mut data)?;
    if !has_signature(Format::Jpeg, &data) {
        return Err(wrong_signature(
            path,
            Format::Jpeg,
            &data[..data.len().min(16)],
        ));
    }
    if !jpeg_is_complete(&data) {
        return Err(Error::Malformed("The JPEG file is truncated.".into()));
    }
    image::codecs::jpeg::JpegDecoder::new(io::Cursor::new(data)).map_err(|e| image_error(e, "JPEG"))
}

/// Dimensions, channel count and colour name of a JPEG, size already checked.
fn jpeg_geometry(decoder: &JpegDecoder) -> Result<(u32, u32, usize, &'static str), Error> {
    let (width, height) = decoder.dimensions();
    let (depth, color) = match decoder.original_color_type() {
        ExtendedColorType::L8 => (1, "Grayscale"),
        ExtendedColorType::Rgb8 => (3, "RGB"),
        ExtendedColorType::Cmyk8 => (3, "CMYK (shown as RGB)"),
        other => {
            return Err(Error::Unsupported(format!(
                "JPEG files with the colour layout {other:?} are not supported."
            )));
        }
    };
    check_size(u64::from(width), u64::from(height), depth)?;
    Ok((width, height, depth, color))
}

fn probe_jpeg(path: &Path) -> Result<Probe, Error> {
    let mut decoder = jpeg_decoder(path)?;
    let (width, height, depth, color) = jpeg_geometry(&decoder)?;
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
        file_card("Compression", text("JPEG (DCT)")),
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
        cards,
    })
}

fn decode_jpeg(path: &Path) -> Result<Decoded, Error> {
    let decoder = jpeg_decoder(path)?;
    jpeg_geometry(&decoder)?;
    decode_with(decoder, "JPEG")
}

// ---- TIFF --------------------------------------------------------------------------------------------------------

/// How the samples of a TIFF map to planes.
struct TiffLayout {
    /// Samples per pixel in the file.
    stride: usize,
    /// Planes of the model: 1 or 3.
    depth: usize,
    sample: Sample,
    bits: u8,
    color: &'static str,
    sample_format: &'static str,
}

type TiffDecoder = Decoder<BufReader<File>>;

fn tiff_decoder(path: &Path) -> Result<(TiffDecoder, u64), Error> {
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
    let (sample, sample_format) = match (sample_format, bits) {
        (1, 8) => (Sample::U8, "Unsigned integer"),
        (1, 16) => (Sample::U16, "Unsigned integer"),
        (1, 32) => (Sample::U32, "Unsigned integer"),
        (2, 16) => (Sample::I16, "Signed integer"),
        (2, 32) => (Sample::I32, "Signed integer"),
        (2, 64) => (Sample::I64, "Signed integer"),
        (3, 16) => (Sample::F16, "Floating point"),
        (3, 32) => (Sample::F32, "Floating point"),
        (3, 64) => (Sample::F64, "Floating point"),
        _ => {
            return Err(Error::Unsupported(format!(
                "TIFF files with {bits}-bit samples of this type are not supported."
            )));
        }
    };
    Ok(TiffLayout {
        stride,
        depth,
        sample,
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

fn tiff_ascii(decoder: &mut TiffDecoder, tag: Tag) -> Option<String> {
    let value = decoder.find_tag(tag).ok().flatten()?.into_string().ok()?;
    clean_ascii(value.as_bytes())
}

/// Camera fields of the first image: Make, Model and Software live in IFD 0, the rest in the Exif sub-IFD.
fn tiff_exif(decoder: &mut TiffDecoder) -> Exif {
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

/// Geometry, sample layout and compression code of the first image, with the size checks of this reader applied.
fn tiff_geometry(
    decoder: &mut TiffDecoder,
    file_len: u64,
) -> Result<(u32, u32, TiffLayout, u16), Error> {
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
    Ok((width, height, layout, compression))
}

fn probe_tiff(path: &Path) -> Result<Probe, Error> {
    let (mut decoder, file_len) = tiff_decoder(path)?;
    let (width, height, layout, compression) = tiff_geometry(&mut decoder, file_len)?;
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
            sample: layout.sample.kind(),
            compression: (compression != 1).then(|| compression_name(compression)),
        },
        cards,
    })
}

fn decode_tiff(path: &Path) -> Result<Decoded, Error> {
    let (mut decoder, file_len) = tiff_decoder(path)?;
    let (width, height, layout, _) = tiff_geometry(&mut decoder, file_len)?;
    let pixels = to_usize(u64::from(width) * u64::from(height))?;
    let samples = pixels.saturating_mul(layout.stride);
    // A planar file is read as its planes one after the other, an interleaved one as it is.
    let buffer = decoder.image_buffer_layout().map_err(tiff_error)?;
    let plane_bytes = if buffer.planes > 1 {
        Some(
            buffer
                .plane_stride
                .ok_or_else(|| Error::Malformed("The TIFF file is damaged.".into()))?
                .get(),
        )
    } else {
        None
    };
    let mut raw = zeroed::<u8>(buffer.complete_len, samples)?;
    decoder.read_image_bytes(&mut raw).map_err(tiff_error)?;
    let raw_layout = RawLayout {
        sample: layout.sample,
        stride: layout.stride,
        plane_bytes,
        pixels,
        channels: layout.depth,
    };
    Ok(Decoded {
        planes: planes_from_raw(&raw, &raw_layout)?,
        kind: layout.sample.kind(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A buffer that cannot be reserved is an `Err`, not an allocator abort.
    #[test]
    fn an_impossible_allocation_is_an_unsupported_error() {
        match zeroed::<u8>(usize::MAX, 7) {
            Err(Error::Unsupported(m)) => {
                assert_eq!(m, "This image is too large to open (7 samples).")
            }
            other => panic!("expected Unsupported, got {:?}", other.map(|v| v.len())),
        }
        assert_eq!(zeroed::<f32>(3, 3).unwrap(), vec![0.0; 3]);
    }

    #[test]
    fn half_floats_convert_exactly() {
        assert_eq!(half_to_f32(0x3C00), 1.0);
        assert_eq!(half_to_f32(0xC000), -2.0);
        assert_eq!(half_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(half_to_f32(0x7BFF), 65504.0);
        assert_eq!(half_to_f32(0x7C00), f32::INFINITY);
        assert!(half_to_f32(0x7E00).is_nan());
    }

    #[test]
    fn jpeg_markers_are_walked_not_searched() {
        // SOI, APP1 (length 6) holding FF D9, then the file ends: no end of its own.
        let cut = [0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x06, 0xFF, 0xD9, 0, 0];
        assert!(!jpeg_is_complete(&cut));
        let mut whole = cut.to_vec();
        whole.extend([0xFF, 0xD9, 1, 2, 3]);
        assert!(jpeg_is_complete(&whole));
    }
}
