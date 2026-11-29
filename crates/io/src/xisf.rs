//! XISF 1.0 reader (monolithic files, see `docs/formats.md`).
//!
//! A monolithic file is the 8-byte signature `XISF0100`, the header length (`u32`, little endian), 4 reserved bytes,
//! the XML header and then the attached data blocks. `open` parses the XML into one [`Hdu`] per `<Image>`;
//! `read_image` parses it again, locates its image and decodes the samples of the wanted planes into `f32`.
//!
//! Every size taken from the XML is checked before memory is reserved: attachments against the file length, the
//! uncompressed size against the image geometry, and a decompressor never produces more than the declared size.

use crate::fits::{bayer_from_cards, parse_value};
use crate::{
    BayerPattern, CardSource, Document, Error, Format, Hdu, HduKind, HeaderCard, Image, ImageInfo,
    RawScale, SampleKind, Value,
};
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use rayon::prelude::*;
use std::fs::File;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

const SIGNATURE: &[u8; 8] = b"XISF0100";
/// Upper bound for the XML header (embedded data blocks live inside it); real headers stay far below.
const MAX_HEADER_BYTES: u64 = 64 * 1024 * 1024;
/// A header-only `open` stays cheap; files with more images than this are rejected.
const MAX_IMAGES: usize = 10_000;
/// Deepest element nesting accepted; real headers need about 4.
const MAX_DEPTH: usize = 128;
/// LZ4 cannot expand a block by more than this factor; anything claiming more is corrupt.
const LZ4_MAX_RATIO: u64 = 255;
/// Deflate cannot expand a stream by more than about 1032 : 1.
const ZLIB_MAX_RATIO: u64 = 1032;
/// A zstd block of up to 128 KiB can be a 4-byte RLE block, so a stream cannot expand by more than 32768 : 1.
const ZSTD_MAX_RATIO: u64 = 32768;
/// Slack on the ratio checks for headers and checksums of tiny streams.
const RATIO_SLACK: u64 = 1024;
/// Most samples (width x height x channels) of one image; the decoded planes need 4 bytes per sample.
const MAX_SAMPLES: usize = 1 << 29;

const DISTRIBUTED: &str = "Distributed XISF files (separate header and data) are not supported.";

// ---- model -------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sample {
    U8,
    U16,
    U32,
    F32,
    F64,
}

impl Sample {
    fn size(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 => 2,
            Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn kind(self) -> SampleKind {
        match self {
            Self::U8 => SampleKind::U8,
            Self::U16 => SampleKind::U16,
            Self::U32 => SampleKind::U32,
            Self::F32 => SampleKind::F32,
            Self::F64 => SampleKind::F64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Codec {
    Zlib,
    Lz4,
    Lz4Hc,
    Zstd,
}

impl Codec {
    fn name(self) -> &'static str {
        match self {
            Self::Zlib => "zlib",
            Self::Lz4 => "lz4",
            Self::Lz4Hc => "lz4hc",
            Self::Zstd => "zstd",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Compression {
    codec: Codec,
    shuffle: bool,
    /// Size of the data after decompression and before unshuffling.
    uncompressed: u64,
    /// Item size of the byte shuffling.
    item_size: usize,
    /// `(compressed, uncompressed)` size of every independently compressed subblock; empty = one block.
    subblocks: Vec<(u64, u64)>,
}

impl Compression {
    fn label(&self) -> String {
        format!(
            "{}{}",
            self.codec.name(),
            if self.shuffle { "+sh" } else { "" }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Base64,
    Hex,
}

/// Where the bytes of an image come from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Attachment {
        pos: u64,
        size: u64,
    },
    /// Inline or embedded text; empty while headers are parsed without data.
    Text {
        encoding: Encoding,
        text: String,
    },
}

/// One `<Image>` as declared in the header.
struct Decl {
    hdu: Hdu,
    sample: Sample,
    width: usize,
    height: usize,
    channels: usize,
    /// 3 for RGB colour spaces, else the channel count.
    depth: usize,
    planar: bool,
    big_endian: bool,
    cfa: Option<BayerPattern>,
    source: Source,
    compression: Option<Compression>,
    /// Bytes of the whole uncompressed sample block.
    block_bytes: usize,
}

impl Decl {
    /// Width x height x channels; checked against the cap when the header is parsed.
    fn samples(&self) -> usize {
        self.width * self.height * self.channels
    }
}

// ---- header ------------------------------------------------------------------------------------------------------

fn cut_off() -> Error {
    Error::Malformed("The XISF file is cut off: it ends inside the header.".into())
}

/// True if the leading bytes look like the XML of a distributed XISF header (`.xish`) rather than a monolithic file.
fn looks_like_xml(head: &[u8]) -> bool {
    let text = head.trim_ascii_start();
    let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
    text.starts_with(b"<?xml") || text.starts_with(b"<xisf")
}

/// Reads the XML header of a monolithic file: validates the signature and length, returns the UTF-8 text.
fn read_header_xml(file: &mut File, file_len: u64, path: &Path) -> Result<String, Error> {
    file.seek(SeekFrom::Start(0))?;
    let mut head = [0u8; 16];
    let got = file.read(&mut head)?;
    let mut filled = got;
    while filled < head.len() {
        let n = file.read(&mut head[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    let head = &head[..filled];
    if !head.starts_with(SIGNATURE) {
        let is_xish = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("xish"));
        if is_xish || looks_like_xml(head) {
            return Err(Error::Unsupported(DISTRIBUTED.into()));
        }
        return Err(Error::Malformed(
            "This is not an XISF file: it does not start with the XISF0100 signature.".into(),
        ));
    }
    let Some(len_bytes) = head.get(8..12) else {
        return Err(cut_off());
    };
    let header_len = u64::from(u32::from_le_bytes([
        len_bytes[0],
        len_bytes[1],
        len_bytes[2],
        len_bytes[3],
    ]));
    if header_len > MAX_HEADER_BYTES {
        return Err(Error::Malformed(format!(
            "The XISF header is larger than {} MiB, which is not supported.",
            MAX_HEADER_BYTES / (1024 * 1024)
        )));
    }
    if head.len() < 16 || 16 + header_len > file_len {
        return Err(cut_off());
    }
    let mut xml = vec![0u8; header_len as usize];
    file.read_exact(&mut xml).map_err(|e| match e.kind() {
        ErrorKind::UnexpectedEof => cut_off(),
        _ => Error::Io(e),
    })?;
    // The header is padded with NUL bytes.
    while xml.last() == Some(&0) {
        xml.pop();
    }
    String::from_utf8(xml)
        .map_err(|_| Error::Malformed("The XISF header is not valid UTF-8 text.".into()))
}

// ---- XML ---------------------------------------------------------------------------------------------------------

fn xml_error(e: impl std::fmt::Display) -> Error {
    Error::Malformed(format!("The XISF header is not valid XML: {e}."))
}

struct Attrs(Vec<(String, String)>);

impl Attrs {
    fn of(e: &BytesStart<'_>) -> Result<Attrs, Error> {
        let mut out = Vec::new();
        for a in e.attributes() {
            let a = a.map_err(xml_error)?;
            let value = a
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(xml_error)?;
            out.push((a.key.0.to_string(), value.into_owned()));
        }
        Ok(Attrs(out))
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// An image under construction while its element is open.
struct Pending {
    decl: Decl,
    location: Location,
    /// Text of the element itself (inline data).
    text: String,
    /// A `<ColorFilterArray>` element was seen (even one that is not a 2x2 Bayer pattern).
    cfa_element: bool,
    /// The embedded `<Data>` child: encoding, compression override and text.
    data: Option<(Encoding, Option<Compression>, String)>,
}

enum Location {
    Attachment { pos: u64, size: u64 },
    Inline(Encoding),
    Embedded,
}

struct PendingProp {
    id: String,
    ty: String,
    attrs: Attrs,
    text: String,
}

struct Parser {
    file_len: u64,
    /// Most samples of one image; a parameter so tests can use a small cap.
    max_samples: usize,
    /// A root element has been opened; a second one is an error.
    root_seen: bool,
    /// Index of the image whose inline/embedded text is kept (decoding); `None` while only opening.
    keep: Option<usize>,
    path: Vec<String>,
    images: Vec<Decl>,
    pending: Option<Pending>,
    prop: Option<PendingProp>,
    file_cards: Vec<HeaderCard>,
}

fn is_path(path: &[String], want: &[&str]) -> bool {
    path.len() == want.len() && path.iter().zip(want).all(|(a, b)| a == b)
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

/// Parses the header into one declaration per `<Image>`. `keep` selects the image whose inline data is retained.
fn parse(
    xml: &str,
    file_len: u64,
    keep: Option<usize>,
    max_samples: usize,
) -> Result<Vec<Decl>, Error> {
    let mut reader = Reader::from_str(xml);
    let mut p = Parser {
        file_len,
        max_samples,
        root_seen: false,
        keep,
        path: Vec::new(),
        images: Vec::new(),
        pending: None,
        prop: None,
        file_cards: Vec::new(),
    };
    loop {
        match reader.read_event().map_err(xml_error)? {
            Event::Start(e) => {
                p.enter(local(e.name().0), Attrs::of(&e)?)?;
            }
            Event::Empty(e) => {
                p.enter(local(e.name().0), Attrs::of(&e)?)?;
                p.leave()?;
            }
            Event::End(_) => p.leave()?,
            Event::Text(t) => p.text(&t),
            Event::CData(t) => p.text(&t),
            Event::GeneralRef(r) => match r.resolve_char_ref().map_err(xml_error)? {
                Some(c) => p.text(c.encode_utf8(&mut [0u8; 4])),
                None => match &*r {
                    "lt" => p.text("<"),
                    "gt" => p.text(">"),
                    "amp" => p.text("&"),
                    "apos" => p.text("'"),
                    "quot" => p.text("\""),
                    // Custom entities are never expanded.
                    _ => {}
                },
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if !p.path.is_empty() {
        return Err(xml_error("an element is not closed"));
    }
    if p.images.is_empty() {
        return Err(Error::Malformed("The file contains no images.".into()));
    }
    // File-level metadata is shown with every image.
    for d in &mut p.images {
        d.hdu.header.extend(p.file_cards.iter().cloned());
    }
    Ok(p.images)
}

impl Parser {
    fn enter(&mut self, name: &str, attrs: Attrs) -> Result<(), Error> {
        if self.path.len() >= MAX_DEPTH {
            return Err(Error::Malformed(
                "The XISF header nests its elements too deeply.".into(),
            ));
        }
        if self.path.is_empty() && name != "xisf" {
            return Err(Error::Malformed(format!(
                "This is not an XISF header: the root element is <{name}>, not <xisf>."
            )));
        }
        if self.path.is_empty() {
            if self.root_seen {
                return Err(xml_error("more than one root element"));
            }
            self.root_seen = true;
        }
        self.path.push(name.to_string());
        let path = &self.path;
        if is_path(path, &["xisf", "Image"]) {
            if self.images.len() >= MAX_IMAGES {
                return Err(Error::Malformed(format!(
                    "The file has more than {MAX_IMAGES} images, which is not supported."
                )));
            }
            let number = self.images.len() + 1;
            self.pending = Some(begin_image(
                &attrs,
                number,
                self.file_len,
                self.max_samples,
            )?);
        } else if is_path(path, &["xisf", "Image", "FITSKeyword"]) {
            if let (Some(p), Some(card)) = (&mut self.pending, fits_card(&attrs)) {
                p.decl.hdu.header.push(card);
            }
        } else if is_path(path, &["xisf", "Image", "ColorFilterArray"]) {
            if let Some(p) = &mut self.pending {
                p.decl.cfa = cfa_of(&attrs);
                p.cfa_element = true;
            }
        } else if is_path(path, &["xisf", "Image", "Data"]) {
            if let Some(p) = &mut self.pending
                && p.data.is_none()
                && matches!(p.location, Location::Embedded)
            {
                let encoding = encoding_of(attrs.get("encoding").unwrap_or(""))?;
                let compression = match attrs.get("compression") {
                    Some(c) => Some(parse_compression(c, attrs.get("subblocks"), &p.decl)?),
                    None => None,
                };
                p.data = Some((encoding, compression, String::new()));
            }
        } else if is_path(path, &["xisf", "Image", "Property"])
            || is_path(path, &["xisf", "Metadata", "Property"])
        {
            self.prop = Some(PendingProp {
                id: attrs.get("id").unwrap_or("").to_string(),
                ty: attrs.get("type").unwrap_or("String").to_string(),
                attrs,
                text: String::new(),
            });
        }
        Ok(())
    }

    fn text(&mut self, s: &str) {
        let path = &self.path;
        if is_path(path, &["xisf", "Image", "Property"])
            || is_path(path, &["xisf", "Metadata", "Property"])
        {
            if let Some(prop) = &mut self.prop {
                prop.text.push_str(s);
            }
        } else if self.keep == Some(self.images.len()) {
            if is_path(path, &["xisf", "Image", "Data"]) {
                if let Some((_, _, text)) = self.pending.as_mut().and_then(|p| p.data.as_mut()) {
                    text.push_str(s);
                }
            } else if is_path(path, &["xisf", "Image"])
                && let Some(p) = &mut self.pending
                && matches!(p.location, Location::Inline(_))
            {
                p.text.push_str(s);
            }
        }
    }

    fn leave(&mut self) -> Result<(), Error> {
        if is_path(&self.path, &["xisf", "Image"]) {
            if let Some(p) = self.pending.take() {
                self.images.push(finish_image(p)?);
            }
        } else if (is_path(&self.path, &["xisf", "Image", "Property"])
            || is_path(&self.path, &["xisf", "Metadata", "Property"]))
            && let Some(prop) = self.prop.take()
            && let Some(card) = property_card(prop)
        {
            if self.path.get(1).map(String::as_str) == Some("Image") {
                if let Some(p) = &mut self.pending {
                    p.decl.hdu.header.push(card);
                }
            } else {
                self.file_cards.push(card);
            }
        }
        self.path.pop();
        Ok(())
    }
}

// ---- images ------------------------------------------------------------------------------------------------------

fn bad_geometry(g: &str) -> Error {
    Error::Malformed(format!(
        "An image has an invalid geometry '{g}'; expected width:height:channels."
    ))
}

fn begin_image(
    a: &Attrs,
    number: usize,
    file_len: u64,
    max_samples: usize,
) -> Result<Pending, Error> {
    let geometry = a
        .get("geometry")
        .ok_or_else(|| Error::Malformed("An image has no geometry attribute.".into()))?;
    let parts: Vec<&str> = geometry.split(':').collect();
    let nums: Vec<u64> = parts
        .iter()
        .map(|p| p.trim().parse::<u64>().map_err(|_| bad_geometry(geometry)))
        .collect::<Result<_, _>>()?;
    if nums.len() > 3 {
        return Err(Error::Unsupported(
            "Images with more than two dimensions are not supported.".into(),
        ));
    }
    let [w, h, c] = nums[..] else {
        return Err(bad_geometry(geometry));
    };
    if w == 0 || h == 0 || c == 0 {
        return Err(bad_geometry(geometry));
    }
    let to_usize = |v: u64| usize::try_from(v).map_err(|_| bad_geometry(geometry));
    let (width, height, channels) = (to_usize(w)?, to_usize(h)?, to_usize(c)?);

    let format = a
        .get("sampleFormat")
        .ok_or_else(|| Error::Malformed("An image has no sampleFormat attribute.".into()))?;
    let sample = match format {
        "UInt8" => Sample::U8,
        "UInt16" => Sample::U16,
        "UInt32" => Sample::U32,
        "Float32" => Sample::F32,
        "Float64" => Sample::F64,
        "UInt64" | "Complex32" | "Complex64" => {
            return Err(Error::Unsupported(format!(
                "The sample format {format} is not supported; Siderea Show reads UInt8, UInt16, UInt32, Float32 and Float64."
            )));
        }
        other => {
            return Err(Error::Malformed(format!(
                "An image has the unknown sample format '{other}'."
            )));
        }
    };

    let depth = match a.get("colorSpace").unwrap_or("Gray") {
        "Gray" => channels,
        "RGB" => {
            if channels < 3 {
                return Err(Error::Malformed(format!(
                    "An RGB image needs at least three channels, but this one has {channels}."
                )));
            }
            3
        }
        "CIELab" => {
            return Err(Error::Unsupported(
                "The color space CIELab is not supported.".into(),
            ));
        }
        other => {
            return Err(Error::Malformed(format!(
                "An image has the unknown color space '{other}'."
            )));
        }
    };
    let planar = match a.get("pixelStorage").unwrap_or("Planar") {
        "Planar" => true,
        "Normal" => false,
        other => {
            return Err(Error::Malformed(format!(
                "An image has the unknown pixel storage '{other}'."
            )));
        }
    };
    let big_endian = match a.get("byteOrder").unwrap_or("little") {
        "little" => false,
        "big" => true,
        other => {
            return Err(Error::Malformed(format!(
                "An image has the unknown byte order '{other}'."
            )));
        }
    };

    let too_large = || {
        Error::Malformed(format!(
            "Image {number} is too large: its geometry exceeds what Siderea Show reads \
             ({max_samples} samples) or multiplies beyond what a file can hold."
        ))
    };
    let samples = [width, height, channels]
        .iter()
        .try_fold(1usize, |acc, &d| acc.checked_mul(d))
        .filter(|&n| n <= max_samples)
        .ok_or_else(too_large)?;
    let block_bytes = samples.checked_mul(sample.size()).ok_or_else(too_large)?;

    let location = a
        .get("location")
        .ok_or_else(|| Error::Malformed("An image has no location attribute.".into()))?;
    let location = if location.starts_with("path(") || location.starts_with("url(") {
        return Err(Error::Unsupported(DISTRIBUTED.into()));
    } else if let Some(rest) = location.strip_prefix("attachment:") {
        let (pos, size) = rest.split_once(':').ok_or_else(|| bad_location(location))?;
        let pos = pos
            .trim()
            .parse::<u64>()
            .map_err(|_| bad_location(location))?;
        let size = size
            .trim()
            .parse::<u64>()
            .map_err(|_| bad_location(location))?;
        let end = pos.checked_add(size).filter(|&e| e <= file_len);
        if end.is_none() {
            return Err(Error::Malformed(format!(
                "The data of image {number} is cut off: the file ends before the data block \
                 (position {pos}, {size} bytes, file size {file_len})."
            )));
        }
        Location::Attachment { pos, size }
    } else if let Some(enc) = location.strip_prefix("inline:") {
        Location::Inline(encoding_of(enc)?)
    } else if location == "embedded" {
        Location::Embedded
    } else {
        return Err(bad_location(location));
    };

    let mut decl = Decl {
        hdu: Hdu {
            index: number - 1,
            name: a
                .get("id")
                .filter(|id| !id.is_empty())
                .map_or_else(|| format!("Image {number}"), str::to_string),
            kind: HduKind::Image,
            header: Vec::new(),
            info: None,
        },
        sample,
        width,
        height,
        channels,
        depth,
        planar,
        big_endian,
        cfa: None,
        source: Source::Text {
            encoding: Encoding::Hex,
            text: String::new(),
        },
        compression: None,
        block_bytes,
    };
    if let Some(c) = a.get("compression") {
        decl.compression = Some(parse_compression(c, a.get("subblocks"), &decl)?);
    }
    if let (Location::Attachment { size, .. }, Some(c)) = (&location, &decl.compression) {
        let compressed: u64 = if c.subblocks.is_empty() {
            *size
        } else {
            c.subblocks
                .iter()
                .try_fold(0u64, |acc, &(csize, _)| acc.checked_add(csize))
                .ok_or_else(|| bad_subblocks(a.get("subblocks").unwrap_or("")))?
        };
        if compressed > *size {
            return Err(Error::Malformed(format!(
                "The compressed data of image {number} needs {compressed} bytes, but its block holds only {size}."
            )));
        }
    }
    if let (Location::Attachment { size, .. }, None) = (&location, &decl.compression)
        && *size < block_bytes as u64
    {
        return Err(Error::Malformed(format!(
            "The data block of image {number} is smaller ({size} bytes) than its geometry needs ({block_bytes} bytes)."
        )));
    }
    Ok(Pending {
        decl,
        location,
        text: String::new(),
        cfa_element: false,
        data: None,
    })
}

fn bad_location(location: &str) -> Error {
    Error::Malformed(format!(
        "An image has the invalid data location '{location}'."
    ))
}

fn bad_subblocks(s: &str) -> Error {
    Error::Malformed(format!("An image has the invalid subblocks list '{s}'."))
}

fn encoding_of(name: &str) -> Result<Encoding, Error> {
    match name.trim() {
        "base64" => Ok(Encoding::Base64),
        "hex" => Ok(Encoding::Hex),
        other => Err(Error::Malformed(format!(
            "An image has the unknown data encoding '{other}'; expected base64 or hex."
        ))),
    }
}

/// Parses `codec[+sh]:uncompressed-size[:item-size]` and the optional `subblocks="c,u:c,u"` list.
fn parse_compression(
    attr: &str,
    subblocks: Option<&str>,
    decl: &Decl,
) -> Result<Compression, Error> {
    let bad = || {
        Error::Malformed(format!(
            "An image has the invalid compression attribute '{attr}'."
        ))
    };
    let mut parts = attr.split(':');
    let head = parts.next().ok_or_else(bad)?;
    let (name, shuffle) = match head.strip_suffix("+sh") {
        Some(n) => (n, true),
        None => (head, false),
    };
    let codec = match name {
        "zlib" => Codec::Zlib,
        "lz4" => Codec::Lz4,
        "lz4hc" => Codec::Lz4Hc,
        "zstd" => Codec::Zstd,
        other => {
            return Err(Error::Unsupported(format!(
                "The compression codec '{other}' is not supported; Siderea Show reads zlib, lz4, lz4hc and zstd."
            )));
        }
    };
    let uncompressed = parts
        .next()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .ok_or_else(bad)?;
    let item_size = match parts.next() {
        Some(s) => s.trim().parse::<usize>().map_err(|_| bad())?,
        None => decl.sample.size(),
    };
    if parts.next().is_some() || item_size == 0 {
        return Err(bad());
    }
    if uncompressed != decl.block_bytes as u64 {
        return Err(Error::Malformed(format!(
            "The compressed data of an image declares {uncompressed} bytes after decompression, \
             but its geometry needs {} bytes.",
            decl.block_bytes
        )));
    }
    let mut blocks = Vec::new();
    if let Some(list) = subblocks {
        for item in list.split(':') {
            let (c, u) = item.split_once(',').ok_or_else(|| bad_subblocks(list))?;
            let c = c.trim().parse::<u64>().map_err(|_| bad_subblocks(list))?;
            let u = u.trim().parse::<u64>().map_err(|_| bad_subblocks(list))?;
            blocks.push((c, u));
        }
        let total = blocks
            .iter()
            .try_fold(0u64, |acc, &(_, u)| acc.checked_add(u))
            .ok_or_else(|| bad_subblocks(list))?;
        if total != uncompressed {
            return Err(Error::Malformed(format!(
                "The subblocks of an image decompress to {total} bytes, but {uncompressed} are declared."
            )));
        }
    }
    Ok(Compression {
        codec,
        shuffle,
        uncompressed,
        item_size,
        subblocks: blocks,
    })
}

fn finish_image(p: Pending) -> Result<Decl, Error> {
    let Pending {
        mut decl,
        location,
        text,
        cfa_element,
        data,
    } = p;
    decl.source = match location {
        Location::Attachment { pos, size } => Source::Attachment { pos, size },
        Location::Inline(encoding) => Source::Text { encoding, text },
        Location::Embedded => {
            let Some((encoding, compression, text)) = data else {
                return Err(Error::Malformed(format!(
                    "Image '{}' has embedded data but no <Data> element.",
                    decl.hdu.name
                )));
            };
            if compression.is_some() {
                decl.compression = compression;
            }
            Source::Text { encoding, text }
        }
    };
    decl.hdu.info = Some(ImageInfo {
        width: decl.width,
        height: decl.height,
        depth: decl.depth,
        sample: decl.sample.kind(),
        compression: decl.compression.as_ref().map(Compression::label),
    });
    // A colour image or a cube has no single mosaic.
    if decl.channels != 1 {
        decl.cfa = None;
    } else if !cfa_element {
        // Siril writes no <ColorFilterArray>, only the FITS keywords. XISF rows are top-down: no ROWORDER flip.
        decl.cfa = bayer_from_cards(&decl.hdu.header);
    }
    Ok(decl)
}

fn cfa_of(a: &Attrs) -> Option<BayerPattern> {
    let (w, h) = (a.get("width")?.trim(), a.get("height")?.trim());
    if w != "2" || h != "2" {
        return None;
    }
    match a.get("pattern")?.trim().to_ascii_uppercase().as_str() {
        "RGGB" => Some(BayerPattern::Rggb),
        "BGGR" => Some(BayerPattern::Bggr),
        "GRBG" => Some(BayerPattern::Grbg),
        "GBRG" => Some(BayerPattern::Gbrg),
        _ => None,
    }
}

// ---- header cards ------------------------------------------------------------------------------------------------

fn fits_card(a: &Attrs) -> Option<HeaderCard> {
    let name = a.get("name")?.trim();
    if name.is_empty() {
        return None;
    }
    let value = a.get("value").unwrap_or("");
    let comment = a
        .get("comment")
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    if name == "COMMENT" || name == "HISTORY" {
        // These carry their text in the comment attribute, as the FITS reader keeps it as the value.
        let text = if value.trim().is_empty() {
            comment.unwrap_or_default()
        } else {
            value.trim().to_string()
        };
        return Some(HeaderCard {
            key: name.to_string(),
            value: Value::Text(text),
            comment: None,
            source: CardSource::Fits,
        });
    }
    let (value, inline_comment) = parse_value(value);
    Some(HeaderCard {
        key: name.to_string(),
        value,
        comment: comment.or(inline_comment),
        source: CardSource::Fits,
    })
}

fn property_card(p: PendingProp) -> Option<HeaderCard> {
    if p.id.is_empty() {
        return None;
    }
    let comment = p
        .attrs
        .get("comment")
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_string);
    let raw = p.attrs.get("value");
    let count = |key: &str| p.attrs.get(key).and_then(|v| v.trim().parse::<u64>().ok());
    let values = |n: u64| Value::Text(format!("({n} value{})", if n == 1 { "" } else { "s" }));
    let value = match p.ty.as_str() {
        "Boolean" => match raw.map(str::trim) {
            Some("true" | "1") => Value::Bool(true),
            Some("false" | "0") => Value::Bool(false),
            _ => Value::Text(raw.unwrap_or("").to_string()),
        },
        "Int8" | "Int16" | "Int32" | "Int64" | "UInt8" | "UInt16" | "UInt32" => raw
            .and_then(|v| v.trim().parse::<i64>().ok())
            .map_or_else(|| Value::Text(raw.unwrap_or("").to_string()), Value::Int),
        "UInt64" => raw.map_or(Value::Empty, |v| {
            v.trim()
                .parse::<u64>()
                .ok()
                .and_then(|n| i64::try_from(n).ok())
                .map_or_else(|| Value::Text(v.trim().to_string()), Value::Int)
        }),
        "Float32" | "Float64" => raw
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map_or_else(|| Value::Text(raw.unwrap_or("").to_string()), Value::Float),
        "Complex32" | "Complex64" => values(1),
        ty if ty.ends_with("Vector") => values(count("length").unwrap_or(0)),
        ty if ty.ends_with("Matrix") => values(
            count("rows")
                .unwrap_or(0)
                .saturating_mul(count("columns").unwrap_or(0)),
        ),
        // String, TimePoint and anything unknown.
        _ => match raw {
            Some(v) => Value::Text(v.to_string()),
            None if !p.text.is_empty() => Value::Text(p.text),
            None if p.attrs.get("location").is_some() => Value::Text("(data block)".into()),
            None => Value::Text(String::new()),
        },
    };
    Some(HeaderCard {
        key: p.id,
        value,
        comment,
        source: CardSource::XisfProperty,
    })
}

// ---- open --------------------------------------------------------------------------------------------------------

pub(crate) fn open(path: &Path) -> Result<Document, Error> {
    open_with(path, MAX_SAMPLES)
}

fn open_with(path: &Path, max_samples: usize) -> Result<Document, Error> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let xml = read_header_xml(&mut file, len, path)?;
    let hdus = parse(&xml, len, None, max_samples)?
        .into_iter()
        .map(|d| d.hdu)
        .collect();
    Ok(Document {
        path: path.to_path_buf(),
        format: Format::Xisf,
        hdus,
    })
}

// ---- decoding ----------------------------------------------------------------------------------------------------

pub(crate) fn read_image(doc: &Document, hdu: usize, plane: Option<usize>) -> Result<Image, Error> {
    read_image_with(doc, hdu, plane, MAX_SAMPLES)
}

fn read_image_with(
    doc: &Document,
    hdu: usize,
    plane: Option<usize>,
    max_samples: usize,
) -> Result<Image, Error> {
    let Some(known) = doc.hdus.get(hdu) else {
        return Err(Error::Malformed(format!(
            "The file has no image {hdu}; it has {} image(s).",
            doc.hdus.len()
        )));
    };
    let mut file = File::open(&doc.path)?;
    let len = file.metadata()?.len();
    let xml = read_header_xml(&mut file, len, &doc.path)?;
    let mut decls = parse(&xml, len, Some(hdu), max_samples)?;
    if hdu >= decls.len() || decls[hdu].hdu.info != known.info {
        return Err(Error::Malformed(
            "The file was changed after it was opened; open it again.".into(),
        ));
    }
    let decl = decls.swap_remove(hdu);

    let wanted: Vec<usize> = match plane {
        None if decl.depth == 3 => vec![0, 1, 2],
        None => vec![0],
        Some(p) if p < decl.depth => vec![p],
        Some(p) => {
            return Err(Error::Malformed(format!(
                "Image {hdu} has no plane {p}; it has {} plane(s).",
                decl.depth
            )));
        }
    };

    let plane_bytes = decl.width * decl.height * decl.sample.size();
    let mut planes = Vec::with_capacity(wanted.len());
    match (&decl.source, &decl.compression, decl.planar) {
        // Plain planar data: read only the wanted planes straight from the file.
        (Source::Attachment { pos, .. }, None, true) => {
            let mut raw = zeroed::<u8>(plane_bytes, decl.samples())?;
            for &p in &wanted {
                file.seek(SeekFrom::Start(pos + (p * plane_bytes) as u64))?;
                file.read_exact(&mut raw).map_err(truncated)?;
                planes.push(convert(&raw, &decl, 0, 1)?);
            }
        }
        _ => {
            let block = load_block(&mut file, &decl)?;
            for &p in &wanted {
                if decl.planar {
                    let start = p * plane_bytes;
                    planes.push(convert(&block[start..start + plane_bytes], &decl, 0, 1)?);
                } else {
                    planes.push(convert(&block, &decl, p, decl.channels)?);
                }
            }
        }
    }

    let cfa = if wanted.len() == 1 { decl.cfa } else { None };
    Ok(Image {
        width: decl.width,
        height: decl.height,
        planes,
        raw: RawScale {
            kind: decl.sample.kind(),
            bzero: 0.0,
            bscale: 1.0,
        },
        cfa,
        nonlinear: false,
    })
}

fn truncated(e: io::Error) -> Error {
    match e.kind() {
        ErrorKind::UnexpectedEof => Error::Malformed(
            "The pixel data is cut off: the file ends inside the data block.".into(),
        ),
        _ => Error::Io(e),
    }
}

/// Reads and decompresses the whole sample block (all planes) of an image.
fn load_block(file: &mut File, decl: &Decl) -> Result<Vec<u8>, Error> {
    let expected = decl.block_bytes;
    let block = match (&decl.source, &decl.compression) {
        (Source::Attachment { pos, .. }, None) => {
            file.seek(SeekFrom::Start(*pos))?;
            let mut buf = zeroed::<u8>(expected, decl.samples())?;
            file.read_exact(&mut buf).map_err(truncated)?;
            return Ok(buf);
        }
        (Source::Attachment { pos, size }, Some(c)) => {
            file.seek(SeekFrom::Start(*pos))?;
            decompress(c, &mut *file, *size, decl.samples())?
        }
        (Source::Text { encoding, text }, compression) => {
            let bytes = decode_text(*encoding, text)?;
            match compression {
                None => {
                    if bytes.len() < expected {
                        return Err(Error::Malformed(format!(
                            "The inline image data is smaller ({} bytes) than its geometry needs ({expected} bytes).",
                            bytes.len()
                        )));
                    }
                    let mut bytes = bytes;
                    bytes.truncate(expected);
                    return Ok(bytes);
                }
                Some(c) => {
                    let len = bytes.len() as u64;
                    decompress(c, io::Cursor::new(bytes), len, decl.samples())?
                }
            }
        }
    };
    Ok(block)
}

/// The error for an image whose buffers cannot be allocated.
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

fn corrupt(e: impl std::fmt::Display) -> Error {
    Error::Malformed(format!("The compressed image data is corrupt: {e}."))
}

/// Maps a decoder error: a damaged stream is the file's fault, anything else a real I/O problem.
fn decode_error(e: io::Error) -> Error {
    match e.kind() {
        ErrorKind::InvalidData
        | ErrorKind::InvalidInput
        | ErrorKind::UnexpectedEof
        | ErrorKind::Other => corrupt(e),
        _ => Error::Io(e),
    }
}

/// Rejects a block that claims to decompress further than its codec can expand it.
fn check_ratio(codec: Codec, compressed: u64, expected: u64) -> Result<(), Error> {
    let ratio = match codec {
        Codec::Zlib => ZLIB_MAX_RATIO,
        Codec::Lz4 | Codec::Lz4Hc => LZ4_MAX_RATIO,
        Codec::Zstd => ZSTD_MAX_RATIO,
    };
    if expected > compressed.saturating_mul(ratio).saturating_add(RATIO_SLACK) {
        return Err(corrupt("the block cannot decompress to the declared size"));
    }
    Ok(())
}

/// Decompresses all subblocks (or the one block) of `c` from `reader`, then undoes the byte shuffling.
fn decompress<R: Read>(
    c: &Compression,
    mut reader: R,
    compressed: u64,
    samples: usize,
) -> Result<Vec<u8>, Error> {
    let total = usize::try_from(c.uncompressed)
        .map_err(|_| corrupt("the declared size does not fit into memory"))?;
    let single = [(compressed, c.uncompressed)];
    let blocks: &[(u64, u64)] = if c.subblocks.is_empty() {
        &single
    } else {
        &c.subblocks
    };
    // Every claim is checked before memory is reserved, so a few bytes of file cannot ask for gigabytes.
    let claimed = blocks
        .iter()
        .try_fold(0u64, |acc, &(csize, _)| acc.checked_add(csize));
    if claimed.is_none_or(|n| n > compressed) {
        return Err(corrupt("the subblocks need more bytes than the data holds"));
    }
    for &(csize, usize_) in blocks {
        check_ratio(c.codec, csize, usize_)?;
    }
    let mut out: Vec<u8> = Vec::new();
    out.try_reserve_exact(total)
        .map_err(|_| too_large_to_open(samples))?;
    if c.subblocks.is_empty() {
        decompress_one(c.codec, &mut reader, compressed, total, &mut out)?;
    } else {
        for &(csize, usize_) in &c.subblocks {
            let usize_ = usize::try_from(usize_)
                .map_err(|_| corrupt("the declared size does not fit into memory"))?;
            // Subblocks are decoded from memory so the reader ends exactly behind each one.
            let mut buf = Vec::new();
            (&mut reader)
                .take(csize)
                .read_to_end(&mut buf)
                .map_err(truncated)?;
            if (buf.len() as u64) < csize {
                return Err(corrupt("a subblock is cut off"));
            }
            decompress_one(c.codec, buf.as_slice(), csize, usize_, &mut out)?;
        }
    }
    if out.len() != total {
        return Err(corrupt(format!(
            "it decompresses to {} bytes, not the declared {total}",
            out.len()
        )));
    }
    Ok(if c.shuffle {
        unshuffle(&out, c.item_size, samples)?
    } else {
        out
    })
}

/// Appends exactly `expected` decompressed bytes of one compressed block to `out`.
fn decompress_one<R: Read>(
    codec: Codec,
    reader: R,
    compressed: u64,
    expected: usize,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    match codec {
        Codec::Zlib => {
            let mut decoder =
                flate2::read::ZlibDecoder::new(BufReader::new(reader.take(compressed)));
            let n = read_limited(&mut decoder, expected, expected, out)?;
            exact(n, expected)
        }
        Codec::Zstd => {
            // A block may hold several concatenated frames (multi-threaded writers).
            let mut source = BufReader::new(reader.take(compressed));
            let mut produced = 0usize;
            // Bytes behind the last frame (padding) are ignored once the declared size is complete.
            while produced < expected && !source.fill_buf().map_err(decode_error)?.is_empty() {
                let mut decoder =
                    ruzstd::decoding::StreamingDecoder::new(source).map_err(corrupt)?;
                produced += read_limited(&mut decoder, expected - produced, expected, out)?;
                source = decoder.into_inner();
            }
            exact(produced, expected)
        }
        Codec::Lz4 | Codec::Lz4Hc => {
            // LZ4 needs the whole block; the ratio was checked before anything was reserved.
            let mut input = Vec::new();
            reader
                .take(compressed)
                .read_to_end(&mut input)
                .map_err(decode_error)?;
            let start = out.len();
            out.resize(start + expected, 0);
            let written =
                lz4_flex::block::decompress_into(&input, &mut out[start..]).map_err(corrupt)?;
            exact(written, expected)
        }
    }
}

fn exact(n: usize, expected: usize) -> Result<(), Error> {
    if n == expected {
        Ok(())
    } else {
        Err(corrupt(format!(
            "it decompresses to only {n} of the declared {expected} bytes"
        )))
    }
}

/// Reads a decoder to its end into `out`, at most `limit` bytes; one more byte means the data overruns the
/// declared size (`declared` is only for the message).
fn read_limited<D: Read>(
    decoder: &mut D,
    limit: usize,
    declared: usize,
    out: &mut Vec<u8>,
) -> Result<usize, Error> {
    let n = decoder
        .take((limit as u64).saturating_add(1))
        .read_to_end(out)
        .map_err(decode_error)?;
    if n > limit {
        return Err(corrupt(format!(
            "it decompresses to more than the declared {declared} bytes"
        )));
    }
    Ok(n)
}

/// Undoes XISF byte shuffling: the file holds all first bytes of the items, then all second bytes, and so on;
/// trailing bytes that do not fill an item are stored as they are.
fn unshuffle(data: &[u8], item: usize, samples: usize) -> Result<Vec<u8>, Error> {
    if item <= 1 {
        return Ok(data.to_vec());
    }
    let items = data.len() / item;
    let mut out = zeroed::<u8>(data.len(), samples)?;
    let (body, tail) = out.split_at_mut(items * item);
    body.par_chunks_mut(item * 8192)
        .enumerate()
        .for_each(|(chunk, dst)| {
            let first = chunk * 8192;
            for (i, px) in dst.chunks_exact_mut(item).enumerate() {
                for (k, b) in px.iter_mut().enumerate() {
                    *b = data[k * items + first + i];
                }
            }
        });
    tail.copy_from_slice(&data[items * item..]);
    Ok(out)
}

fn decode_text(encoding: Encoding, text: &str) -> Result<Vec<u8>, Error> {
    match encoding {
        Encoding::Hex => decode_hex(text),
        Encoding::Base64 => decode_base64(text),
    }
}

fn decode_hex(text: &str) -> Result<Vec<u8>, Error> {
    let bad = || Error::Malformed("The inline image data is not valid hex text.".into());
    let digits: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            b'A'..=b'F' => Ok(b - b'A' + 10),
            _ => Err(bad()),
        })
        .collect::<Result<_, _>>()?;
    if !digits.len().is_multiple_of(2) {
        return Err(bad());
    }
    Ok(digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| p[0] << 4 | p[1])
        .collect())
}

fn decode_base64(text: &str) -> Result<Vec<u8>, Error> {
    let bad = || Error::Malformed("The inline image data is not valid base64 text.".into());
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    let mut padding = 0usize;
    let mut data_chars = 0usize;
    for b in text.bytes().filter(|b| !b.is_ascii_whitespace()) {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            _ => return Err(bad()),
        };
        // Data after padding is invalid.
        if padding > 0 {
            return Err(bad());
        }
        data_chars += 1;
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    // Leftover bits must be zero, a single trailing character is never valid, and padding (optional) must
    // complete the final group of four.
    let rem = data_chars % 4;
    if rem == 1 || acc != 0 || (padding > 0 && rem + padding != 4) {
        return Err(bad());
    }
    Ok(out)
}

/// Converts one channel of `raw` into `f32` values. `stride` is the number of channels interleaved in `raw`
/// (1 for a planar slice) and `offset` the channel within a pixel.
fn convert(raw: &[u8], decl: &Decl, offset: usize, stride: usize) -> Result<Vec<f32>, Error> {
    let size = decl.sample.size();
    let pixels = decl.width * decl.height;
    let needed = (pixels - 1)
        .checked_mul(stride)
        .and_then(|n| n.checked_add(offset + 1))
        .and_then(|n| n.checked_mul(size));
    if needed.is_none_or(|n| raw.len() < n) {
        return Err(Error::Malformed(
            "The pixel data is smaller than the image geometry needs.".into(),
        ));
    }
    let big = decl.big_endian;
    let (w, h) = (decl.width, decl.height);
    let mut out = zeroed::<f32>(w * h, decl.samples())?;
    match decl.sample {
        Sample::U8 => convert_with::<1>(raw, &mut out, w, offset, stride, big, |b| f32::from(b[0])),
        Sample::U16 => convert_with::<2>(raw, &mut out, w, offset, stride, big, |b| {
            f32::from(u16::from_le_bytes(b))
        }),
        Sample::U32 => convert_with::<4>(raw, &mut out, w, offset, stride, big, |b| {
            u32::from_le_bytes(b) as f32
        }),
        Sample::F32 => convert_with::<4>(raw, &mut out, w, offset, stride, big, f32::from_le_bytes),
        Sample::F64 => convert_with::<8>(raw, &mut out, w, offset, stride, big, |b| {
            f64::from_le_bytes(b) as f32
        }),
    }
    Ok(out)
}

/// Decodes samples of `N` bytes. The bytes of a big-endian sample are reversed first so `decode` always sees
/// little-endian order. The caller has checked that `raw` holds every sample that is addressed.
fn convert_with<const N: usize>(
    raw: &[u8],
    out: &mut [f32],
    width: usize,
    offset: usize,
    stride: usize,
    big: bool,
    decode: impl Fn([u8; N]) -> f32 + Sync,
) {
    out.par_chunks_mut(width).enumerate().for_each(|(r, row)| {
        let base = r * width * stride + offset;
        if stride == 1 {
            let src = &raw[base * N..(base + width) * N];
            for (o, chunk) in row.iter_mut().zip(src.as_chunks::<N>().0) {
                let mut b = *chunk;
                if big {
                    b.reverse();
                }
                *o = decode(b);
            }
        } else {
            for (x, o) in row.iter_mut().enumerate() {
                let at = (base + x * stride) * N;
                let mut b = [0u8; N];
                b.copy_from_slice(&raw[at..at + N]);
                if big {
                    b.reverse();
                }
                *o = decode(b);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unshuffle_restores_items_and_keeps_the_tail() {
        // Items AB CD EF plus a tail byte Z, shuffled: A C E B D F Z.
        let shuffled = *b"ACEBDFZ";
        assert_eq!(unshuffle(&shuffled, 2, 0).unwrap(), b"ABCDEFZ");
        assert_eq!(unshuffle(&shuffled, 1, 0).unwrap(), shuffled);
        assert_eq!(unshuffle(&[], 4, 0).unwrap(), Vec::<u8>::new());
        assert_eq!(unshuffle(&[1, 2, 3], 4, 0).unwrap(), [1, 2, 3]);
    }

    /// More than two chunks of the parallel unshuffle plus a tail, compared with a naive reference.
    #[test]
    fn unshuffle_is_right_across_chunk_boundaries() {
        for item in [2usize, 3, 4, 8] {
            let items = 20_000;
            let original: Vec<u8> = (0..items * item + item - 1)
                .map(|i| (i.wrapping_mul(31) ^ (i >> 7)) as u8)
                .collect();
            // Shuffle: all first bytes of the items, then all second bytes, ..., then the tail.
            let mut shuffled = vec![0u8; original.len()];
            for i in 0..items {
                for k in 0..item {
                    shuffled[k * items + i] = original[i * item + k];
                }
            }
            shuffled[items * item..].copy_from_slice(&original[items * item..]);
            assert_eq!(
                unshuffle(&shuffled, item, 0).unwrap(),
                original,
                "item size {item}"
            );
        }
    }

    #[test]
    fn base64_accepts_padding_and_white_space_and_rejects_garbage() {
        assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
        assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
        assert_eq!(decode_base64("TQ==").unwrap(), b"M");
        assert_eq!(decode_base64("TW\nFu\n").unwrap(), b"Man");
        assert_eq!(decode_base64("").unwrap(), b"");
        for bad in ["T", "TWF", "T===", "TQ=a", "TW*u", "TWFu="] {
            assert!(decode_base64(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hex_accepts_both_cases_and_rejects_garbage() {
        assert_eq!(decode_hex("00ff A0").unwrap(), [0, 255, 160]);
        for bad in ["0", "zz", "0g"] {
            assert!(decode_hex(bad).is_err(), "{bad}");
        }
    }

    // ---- caps, allocation failures and real high-ratio streams ---------------------------------------------------

    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// Writes a monolithic file whose header is `xml` (with `{POS}` replaced by the data position) followed by `data`.
    fn write_file(xml: &str, data: &[u8]) -> PathBuf {
        let probe = xml.replace("{POS}", &format!("{:012}", 0));
        let header_len = probe.len().div_ceil(16) * 16;
        let xml = xml.replace("{POS}", &format!("{:012}", 16 + header_len));
        let mut bytes = b"XISF0100".to_vec();
        bytes.extend_from_slice(&(header_len as u32).to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(xml.as_bytes());
        bytes.resize(16 + header_len, 0);
        bytes.extend_from_slice(data);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("show-io-xisf-unit-{}-{n}.xisf", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn attachment_xml(
        geometry: &str,
        sample: &str,
        compression: Option<&str>,
        size: usize,
    ) -> String {
        let compression = compression.map_or(String::new(), |c| format!(" compression=\"{c}\""));
        format!(
            "<xisf version=\"1.0\"><Image geometry=\"{geometry}\" sampleFormat=\"{sample}\"{compression} \
             location=\"attachment:{{POS}}:{size}\"/></xisf>"
        )
    }

    fn compress(codec: Codec, data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        match codec {
            Codec::Zlib => {
                let mut enc =
                    flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                enc.write_all(data).unwrap();
                enc.finish().unwrap()
            }
            Codec::Lz4 | Codec::Lz4Hc => lz4_flex::block::compress(data),
            Codec::Zstd => {
                ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
            }
        }
    }

    /// A real high-ratio stream (zeros) decodes under a lowered cap that equals its sample count, and the same file
    /// is refused one sample below it, before anything is decoded.
    #[test]
    fn a_lowered_cap_accepts_exactly_the_cap_and_refuses_one_less() {
        let samples = 2048 * 2048;
        let zeros = vec![0u8; samples * 4];
        for codec in [Codec::Zlib, Codec::Zstd, Codec::Lz4] {
            let stream = compress(codec, &zeros);
            assert!(
                stream.len() * 200 < zeros.len(),
                "{codec:?} stream is not a high-ratio one"
            );
            let xml = attachment_xml(
                "2048:2048:1",
                "Float32",
                Some(&format!("{}:{}", codec.name(), zeros.len())),
                stream.len(),
            );
            let path = write_file(&xml, &stream);
            let doc = open_with(&path, samples).unwrap();
            let img = read_image_with(&doc, 0, None, samples).unwrap();
            assert_eq!(img.planes[0].len(), samples);
            assert!(img.planes[0].iter().all(|&v| v == 0.0));
            match open_with(&path, samples - 1) {
                Err(Error::Malformed(m)) => assert!(m.contains("too large"), "{m}"),
                other => panic!("{codec:?}: expected Malformed, got {other:?}"),
            }
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn the_default_cap_is_two_to_the_29th_samples() {
        assert_eq!(MAX_SAMPLES, 1 << 29);
        for (geometry, too_large) in [("536870913:1:1", true), ("536870912:1:1", false)] {
            let path = write_file(&attachment_xml(geometry, "UInt8", None, 4), &[0; 4]);
            let result = open(&path);
            let _ = std::fs::remove_file(&path);
            match result {
                Err(Error::Malformed(m)) => assert_eq!(m.contains("too large"), too_large, "{m}"),
                other => panic!("{geometry}: expected Malformed, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_failed_allocation_is_an_unsupported_error_not_an_abort() {
        match zeroed::<f32>(usize::MAX / 8, 7) {
            Err(Error::Unsupported(m)) => {
                assert_eq!(m, "This image is too large to open (7 samples).")
            }
            other => panic!("expected Unsupported, got {:?}", other.map(|v| v.len())),
        }
        assert!(matches!(unshuffle(&[0u8; 8], 2, 3), Ok(v) if v.len() == 8));
        assert_eq!(zeroed::<u8>(4, 4).unwrap(), [0, 0, 0, 0]);
    }

    #[test]
    fn the_ratio_limit_is_exact_per_codec() {
        for (codec, ratio) in [
            (Codec::Zlib, ZLIB_MAX_RATIO),
            (Codec::Lz4, LZ4_MAX_RATIO),
            (Codec::Lz4Hc, LZ4_MAX_RATIO),
            (Codec::Zstd, ZSTD_MAX_RATIO),
        ] {
            let limit = 10 * ratio + RATIO_SLACK;
            assert!(check_ratio(codec, 10, limit).is_ok(), "{codec:?}");
            assert!(check_ratio(codec, 10, limit + 1).is_err(), "{codec:?}");
        }
    }

    #[test]
    fn bytes_behind_the_last_zstd_frame_are_ignored() {
        let raw: Vec<u8> = (0..16).collect();
        let mut stream = compress(Codec::Zstd, &raw);
        stream.extend_from_slice(&[0; 16]);
        let xml = attachment_xml(
            "4:4:1",
            "UInt8",
            Some(&format!("zstd:{}", raw.len())),
            stream.len(),
        );
        let path = write_file(&xml, &stream);
        let doc = open(&path).unwrap();
        let img = read_image(&doc, 0, None).unwrap();
        let _ = std::fs::remove_file(&path);
        let expected: Vec<f32> = (0..16).map(|v| v as f32).collect();
        assert_eq!(img.planes[0], expected);
    }

    #[test]
    fn subblocks_that_need_more_bytes_than_inline_data_holds_are_refused() {
        let xml = "<xisf><Image geometry=\"4:4:1\" sampleFormat=\"UInt8\" compression=\"zlib:16\" \
                   subblocks=\"100,8:100,8\" location=\"inline:hex\">0011223344556677</Image></xisf>";
        let path = write_file(xml, &[]);
        let doc = open(&path).unwrap();
        let result = read_image(&doc, 0, None);
        let _ = std::fs::remove_file(&path);
        match result {
            Err(Error::Malformed(m)) => assert!(m.contains("need more bytes"), "{m}"),
            other => panic!("expected Malformed, got {other:?}"),
        }
    }
}
