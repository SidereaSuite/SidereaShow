//! FITS HDU structure and pixel decoding.
//!
//! `open` walks the HDU headers (seeking over the data) and validates every declared data size against the file
//! length. `read_image` locates its HDU again the same way, reads one plane at a time with a single sized read and
//! converts it to `f32` physical values. Row 0 of the result is the top of the displayed image, see `docs/formats.md`.

use super::compressed;
use super::header::{BLOCK, read_header};
use crate::{
    BayerPattern, Document, Error, Format, Hdu, HduKind, HeaderCard, Image, ImageInfo, RawScale,
    SampleKind, Value,
};
use rayon::prelude::*;
use show_core::AllocError;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

/// A header-only `open` stays cheap; files with more HDUs than this are rejected.
const MAX_HDUS: usize = 10_000;

/// Highest NAXIS the standard allows.
const MAX_NAXIS: i64 = 999;

/// Where one HDU lives in the file and how its data is laid out.
struct Layout {
    hdu: Hdu,
    data_offset: u64,
    /// Bytes of data as declared by the header (without block padding).
    data_len: u64,
    bitpix: i64,
    dims: Vec<u64>,
    sample: RawScale,
    /// BZERO and BSCALE as written in the file; `sample` may describe the same values with an unsigned kind.
    file_scale: (f64, f64),
    /// Tile layout when the HDU is a compressed image stored in a binary table (`dims` and `bitpix` then describe the
    /// image, not the table).
    tiles: Option<compressed::TileImage>,
}

pub(crate) fn open(path: &Path) -> Result<Document, Error> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let hdus = scan(&mut file, len, None)?
        .into_iter()
        .map(|l| l.hdu)
        .collect();
    Ok(Document {
        path: path.to_path_buf(),
        format: Format::Fits,
        hdus,
    })
}

fn describe(index: usize) -> String {
    if index == 0 {
        "the primary HDU".to_string()
    } else {
        format!("HDU {index}")
    }
}

/// `describe` for the start of a sentence.
fn sentence(index: usize) -> String {
    let d = describe(index);
    let mut c = d.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => d,
    }
}

pub(super) fn find<'a>(cards: &'a [HeaderCard], key: &str) -> Option<&'a Value> {
    cards.iter().find(|c| c.key == key).map(|c| &c.value)
}

pub(super) fn get_int(cards: &[HeaderCard], key: &str) -> Option<i64> {
    match find(cards, key)? {
        Value::Int(i) => Some(*i),
        Value::Float(f) if f.fract() == 0.0 && f.abs() < 9.0e18 => Some(*f as i64),
        _ => None,
    }
}

pub(super) fn get_f64(cards: &[HeaderCard], key: &str) -> Option<f64> {
    match find(cards, key)? {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

pub(super) fn get_text<'a>(cards: &'a [HeaderCard], key: &str) -> Option<&'a str> {
    match find(cards, key)? {
        Value::Text(t) => Some(t.trim()),
        _ => None,
    }
}

fn get_bool(cards: &[HeaderCard], key: &str) -> bool {
    matches!(find(cards, key), Some(Value::Bool(true)))
}

/// Stored sample format plus the BZERO/BSCALE reference. The two unsigned conventions (BITPIX 16 with BZERO 32768,
/// BITPIX 32 with BZERO 2^31) are reported as `U16`/`U32` with BZERO 0: the stored value is then the unsigned sample.
pub(super) fn sample_layout(bitpix: i64, bzero: f64, bscale: f64) -> RawScale {
    let (kind, bzero) = match bitpix {
        8 => (SampleKind::U8, bzero),
        16 if bzero == 32768.0 && bscale == 1.0 => (SampleKind::U16, 0.0),
        16 => (SampleKind::I16, bzero),
        32 if bzero == 2147483648.0 && bscale == 1.0 => (SampleKind::U32, 0.0),
        32 => (SampleKind::I32, bzero),
        64 => (SampleKind::I64, bzero),
        -32 => (SampleKind::F32, bzero),
        _ => (SampleKind::F64, bzero),
    };
    RawScale {
        kind,
        bzero,
        bscale,
    }
}

/// Walks all HDUs (or up to and including `upto`) without reading pixel data.
fn scan(file: &mut File, file_len: u64, upto: Option<usize>) -> Result<Vec<Layout>, Error> {
    let mut out: Vec<Layout> = Vec::new();
    let mut pos = 0u64;
    loop {
        let index = out.len();
        if index >= MAX_HDUS {
            return Err(Error::Malformed(format!(
                "The file has more than {MAX_HDUS} HDUs, which is not supported."
            )));
        }
        file.seek(SeekFrom::Start(pos))?;
        let mut peek = Vec::with_capacity(10);
        file.by_ref().take(10).read_to_end(&mut peek)?;
        if index == 0 {
            if !peek.starts_with(b"SIMPLE  =") {
                return Err(Error::Malformed(
                    "This is not a FITS file: it does not start with a SIMPLE card.".into(),
                ));
            }
        } else if !peek.starts_with(b"XTENSION=") {
            // Padding or other trailing bytes after the last HDU.
            break;
        }
        file.seek(SeekFrom::Start(pos))?;
        let header = read_header(file, &describe(index), file_len - pos)?;
        let layout = layout_of(index, header.cards, pos + header.len, file_len)?;
        let padded = layout.data_len.div_ceil(BLOCK as u64) * BLOCK as u64;
        pos = layout.data_offset + padded;
        out.push(layout);
        if upto == Some(index) || pos >= file_len {
            break;
        }
    }
    Ok(out)
}

fn layout_of(
    index: usize,
    cards: Vec<HeaderCard>,
    data_offset: u64,
    file_len: u64,
) -> Result<Layout, Error> {
    let impossible = || {
        Error::Malformed(format!(
            "{} declares an impossible image size: the NAXIS values multiply beyond what a file can hold.",
            sentence(index)
        ))
    };
    let bitpix = get_int(&cards, "BITPIX").ok_or_else(|| {
        Error::Malformed(format!("{} has no valid BITPIX card.", sentence(index)))
    })?;
    if !matches!(bitpix, 8 | 16 | 32 | 64 | -32 | -64) {
        return Err(Error::Malformed(format!(
            "{} has an invalid BITPIX value of {bitpix}; FITS allows 8, 16, 32, 64, -32 and -64.",
            sentence(index)
        )));
    }
    let naxis = get_int(&cards, "NAXIS")
        .ok_or_else(|| Error::Malformed(format!("{} has no valid NAXIS card.", sentence(index))))?;
    if !(0..=MAX_NAXIS).contains(&naxis) {
        return Err(Error::Malformed(format!(
            "{} has a NAXIS of {naxis}; it must be between 0 and {MAX_NAXIS}.",
            sentence(index)
        )));
    }
    let mut dims = Vec::with_capacity(naxis as usize);
    for n in 1..=naxis {
        let key = format!("NAXIS{n}");
        let v = get_int(&cards, &key).ok_or_else(|| {
            Error::Malformed(format!("{} is missing the {key} card.", sentence(index)))
        })?;
        let v = u64::try_from(v).map_err(|_| {
            Error::Malformed(format!("{} has a negative {key} of {v}.", sentence(index)))
        })?;
        dims.push(v);
    }
    let xtension = if index == 0 {
        None
    } else {
        Some(
            get_text(&cards, "XTENSION")
                .unwrap_or("")
                .to_ascii_uppercase(),
        )
    };
    let raw_pcount = get_int(&cards, "PCOUNT").unwrap_or(0);
    let raw_gcount = get_int(&cards, "GCOUNT").unwrap_or(1);
    let groups = index == 0 && get_bool(&cards, "GROUPS") && dims.first() == Some(&0);
    // Plain images (primary HDU, IMAGE extension) are exactly NAXISn x |BITPIX|/8 bytes. PCOUNT and GCOUNT must not
    // influence that size: a GCOUNT of 0 would otherwise hide a huge NAXIS from the length check.
    let image_like = !groups && matches!(xtension.as_deref(), None | Some("IMAGE"));
    if xtension.as_deref() == Some("IMAGE") && (raw_pcount != 0 || raw_gcount != 1) {
        return Err(Error::Malformed(format!(
            "{} has a PCOUNT of {raw_pcount} and a GCOUNT of {raw_gcount}; an image extension needs PCOUNT 0 and GCOUNT 1.",
            sentence(index)
        )));
    }
    let axes = if groups { &dims[1..] } else { &dims[..] };
    let pixels = if axes.is_empty() {
        0
    } else {
        axes.iter()
            .try_fold(1u64, |acc, &d| acc.checked_mul(d))
            .ok_or_else(impossible)?
    };
    let bytes = bitpix.unsigned_abs() / 8;
    let data_len = if image_like {
        pixels.checked_mul(bytes).ok_or_else(impossible)?
    } else {
        // Tables and random groups: (rows x row length + heap) x GCOUNT.
        let pcount = u64::try_from(raw_pcount).map_err(|_| impossible())?;
        let gcount = u64::try_from(raw_gcount).map_err(|_| impossible())?;
        pixels
            .checked_add(pcount)
            .and_then(|n| n.checked_mul(gcount))
            .and_then(|n| n.checked_mul(bytes))
            .ok_or_else(impossible)?
    };
    let available = file_len.saturating_sub(data_offset);
    if data_len > available {
        return Err(Error::Malformed(format!(
            "{} declares {data_len} bytes of data, but only {available} bytes remain in the file. \
             The file is truncated or its header is wrong.",
            sentence(index)
        )));
    }

    let bzero = get_f64(&cards, "BZERO")
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    let bscale = get_f64(&cards, "BSCALE")
        .filter(|v| v.is_finite() && *v != 0.0)
        .unwrap_or(1.0);
    let name = if index == 0 {
        "PRIMARY".to_string()
    } else {
        match get_text(&cards, "EXTNAME") {
            Some(n) if !n.is_empty() => n.to_string(),
            _ => format!("HDU {index}"),
        }
    };

    if xtension.as_deref() == Some("BINTABLE")
        && let Some(c) = compressed::parse(index, &cards, data_len, (bzero, bscale))?
    {
        return Ok(Layout {
            hdu: Hdu {
                index,
                name,
                kind: HduKind::Image,
                header: c.header,
                info: Some(c.info),
            },
            data_offset,
            data_len,
            bitpix: c.zbitpix,
            dims: c.dims,
            sample: sample_layout(c.zbitpix, bzero, bscale),
            file_scale: (bzero, bscale),
            tiles: Some(c.tiles),
        });
    }

    let kind = match xtension.as_deref() {
        _ if groups => HduKind::Empty,
        None | Some("IMAGE") => {
            if dims.is_empty() || dims.contains(&0) {
                HduKind::Empty
            } else {
                HduKind::Image
            }
        }
        Some("BINTABLE" | "TABLE") => HduKind::Table {
            rows: dims.get(1).copied().unwrap_or(0),
        },
        Some(_) => HduKind::Empty,
    };

    let sample = sample_layout(bitpix, bzero, bscale);

    let info = if kind == HduKind::Image {
        let to_usize = |v: u64| usize::try_from(v).map_err(|_| impossible());
        Some(ImageInfo {
            width: to_usize(dims[0])?,
            height: to_usize(dims.get(1).copied().unwrap_or(1))?,
            depth: to_usize(dims.get(2).copied().unwrap_or(1))?,
            sample: sample.kind,
            compression: None,
        })
    } else {
        None
    };
    Ok(Layout {
        hdu: Hdu {
            index,
            name,
            kind,
            header: cards,
            info,
        },
        data_offset,
        data_len,
        bitpix,
        dims,
        sample,
        file_scale: (bzero, bscale),
        tiles: None,
    })
}

pub(crate) fn read_image(doc: &Document, hdu: usize, plane: Option<usize>) -> Result<Image, Error> {
    if doc.hdus.get(hdu).is_none() {
        return Err(Error::Malformed(format!(
            "The file has no HDU {hdu}; it contains {} HDUs.",
            doc.hdus.len()
        )));
    }
    let mut file = File::open(&doc.path)?;
    let file_len = file.metadata()?.len();
    let mut layouts = scan(&mut file, file_len, Some(hdu))?;
    let layout = match layouts.pop() {
        Some(l) if l.hdu.index == hdu => l,
        _ => {
            return Err(Error::Malformed(format!(
                "The file has no HDU {hdu}; it has changed since it was opened."
            )));
        }
    };
    let opened = &doc.hdus[hdu];
    if layout.hdu.kind != opened.kind || layout.hdu.info != opened.info {
        return Err(Error::Malformed(format!(
            "HDU {hdu} has changed since the file was opened."
        )));
    }
    match layout.hdu.kind {
        HduKind::Image => {}
        HduKind::Table { .. } => {
            return Err(Error::Unsupported(format!(
                "HDU {hdu} is a table, not an image."
            )));
        }
        HduKind::Empty => {
            return Err(Error::Unsupported(format!(
                "HDU {hdu} contains no image data."
            )));
        }
    }
    if layout.dims.iter().skip(3).any(|&d| d != 1) {
        return Err(Error::Unsupported(format!(
            "HDU {hdu} has more than three axes with a length above 1; only images and cubes are supported."
        )));
    }
    let info = layout
        .hdu
        .info
        .as_ref()
        .ok_or_else(|| Error::Malformed(format!("HDU {hdu} has no image geometry.")))?;
    let (width, height, depth) = (info.width, info.height, info.depth);
    let wanted: Vec<usize> = match plane {
        None if depth == 3 => vec![0, 1, 2],
        None => vec![0],
        Some(p) if p < depth => vec![p],
        Some(p) => {
            return Err(Error::Malformed(format!(
                "Plane {p} does not exist: HDU {hdu} has {depth} plane{}.",
                if depth == 1 { "" } else { "s" }
            )));
        }
    };

    let flip = !get_text(&layout.hdu.header, "ROWORDER")
        .is_some_and(|v| v.eq_ignore_ascii_case("TOP-DOWN"));
    let planes = if let Some(tiles) = &layout.tiles {
        compressed::decode(
            &mut file,
            tiles,
            layout.data_offset,
            &wanted,
            flip,
            layout.file_scale,
        )?
    } else {
        read_plain(
            &mut file,
            &layout,
            hdu,
            (width, height, depth),
            &wanted,
            flip,
        )?
    };

    // One channel of a colour image is not a CFA mosaic.
    let cfa = if wanted.len() == 1 && depth != 3 {
        bayer_pattern(&layout.hdu.header, height, flip)
    } else {
        None
    };
    Ok(Image {
        width,
        height,
        planes,
        raw: layout.sample,
        cfa,
        nonlinear: false,
    })
}

/// Reads the wanted planes of an uncompressed image HDU.
fn read_plain(
    file: &mut File,
    layout: &Layout,
    hdu: usize,
    (width, height, depth): (usize, usize, usize),
    wanted: &[usize],
    flip: bool,
) -> Result<Vec<Vec<f32>>, Error> {
    // Allocation guard: all planes together must fit into the data length that `scan` checked against the file.
    let bytes = (layout.bitpix.unsigned_abs() / 8) as usize;
    let impossible = || Error::Malformed(format!("HDU {hdu} declares an impossible image size."));
    let plane_bytes = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(bytes))
        .ok_or_else(impossible)?;
    let total_bytes = plane_bytes.checked_mul(depth).ok_or_else(impossible)?;
    if total_bytes as u64 > layout.data_len {
        return Err(impossible());
    }
    check_samples(width, height, wanted.len())?;

    // The file length covers the declared data (a sparse file or a network mount can claim any length), so memory is not
    // guaranteed: a buffer that cannot be allocated is an error, not an abort.
    let too_large = || too_large(width, height);
    let mut raw = show_core::alloc::zeroed::<u8>(plane_bytes).map_err(|_| too_large())?;
    let mut planes = Vec::with_capacity(wanted.len());
    for p in wanted {
        // `p < depth`, so the offset stays inside the data checked above.
        let offset = layout.data_offset + (*p * plane_bytes) as u64;
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut raw).map_err(|e| match e.kind() {
            ErrorKind::UnexpectedEof => Error::Malformed(format!(
                "HDU {hdu} is cut off: the file ends inside the pixel data."
            )),
            _ => Error::Io(e),
        })?;
        planes.push(
            convert(&raw, width, height, flip, layout.bitpix, layout.file_scale)
                .map_err(|_| too_large())?,
        );
    }
    Ok(planes)
}

fn too_large(width: usize, height: usize) -> Error {
    Error::Malformed(format!(
        "The image is too large to open ({width} x {height} pixels)."
    ))
}

/// Rejects an image whose planes to read hold more than [`crate::MAX_SAMPLES`] samples, the limit of every reader.
fn check_samples(width: usize, height: usize, planes: usize) -> Result<(), Error> {
    match width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(planes))
    {
        Some(samples) if samples <= crate::MAX_SAMPLES => Ok(()),
        _ => Err(too_large(width, height)),
    }
}

/// Pattern of the first stored row: `BAYERPAT` shifted by `XBAYROFF`/`YBAYROFF`. The XISF reader uses this too.
pub(crate) fn bayer_from_cards(cards: &[HeaderCard]) -> Option<BayerPattern> {
    let pattern = match get_text(cards, "BAYERPAT")?.to_ascii_uppercase().as_str() {
        "RGGB" => BayerPattern::Rggb,
        "BGGR" => BayerPattern::Bggr,
        "GRBG" => BayerPattern::Grbg,
        "GBRG" => BayerPattern::Gbrg,
        _ => return None,
    };
    let offset = |key: &str| get_int(cards, key).unwrap_or(0).rem_euclid(2) as usize;
    Some(pattern.shift(offset("XBAYROFF"), offset("YBAYROFF")))
}

/// Pattern relative to the displayed top-left pixel: header pattern, shifted by XBAYROFF/YBAYROFF, then by the
/// row flip (the last file row becomes displayed row 0).
fn bayer_pattern(cards: &[HeaderCard], height: usize, flip: bool) -> Option<BayerPattern> {
    let at_file_origin = bayer_from_cards(cards)?;
    Some(if flip {
        at_file_origin.shift(0, height.saturating_sub(1))
    } else {
        at_file_origin
    })
}

fn convert(
    raw: &[u8],
    width: usize,
    height: usize,
    flip: bool,
    bitpix: i64,
    s: (f64, f64),
) -> Result<Vec<f32>, AllocError> {
    match bitpix {
        8 => convert_with::<1>(raw, width, height, flip, s, |b| f64::from(b[0])),
        16 => convert_with::<2>(raw, width, height, flip, s, |b| {
            f64::from(i16::from_be_bytes(b))
        }),
        32 => convert_with::<4>(raw, width, height, flip, s, |b| {
            f64::from(i32::from_be_bytes(b))
        }),
        64 => convert_with::<8>(raw, width, height, flip, s, |b| {
            i64::from_be_bytes(b) as f64
        }),
        -32 => convert_with::<4>(raw, width, height, flip, s, |b| {
            f64::from(f32::from_be_bytes(b))
        }),
        _ => convert_with::<8>(raw, width, height, flip, s, f64::from_be_bytes),
    }
}

/// Decodes `raw` (big-endian samples of `N` bytes, file row order) into physical `f32` values, optionally
/// reversing the row order, in parallel over rows.
fn convert_with<const N: usize>(
    raw: &[u8],
    width: usize,
    height: usize,
    flip: bool,
    s: (f64, f64),
    decode: impl Fn([u8; N]) -> f64 + Sync,
) -> Result<Vec<f32>, AllocError> {
    let mut out = show_core::alloc::zeroed::<f32>(width * height)?;
    if width == 0 {
        return Ok(out);
    }
    out.par_chunks_mut(width).enumerate().for_each(|(r, row)| {
        let file_row = if flip { height - 1 - r } else { r };
        let src = &raw[file_row * width * N..(file_row + 1) * width * N];
        for (o, chunk) in row.iter_mut().zip(src.as_chunks::<N>().0) {
            *o = (s.0 + s.1 * decode(*chunk)) as f32;
        }
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boundary of the shared limit: 2^29 samples are read, one more is refused, and an overflowing product does not wrap.
    #[test]
    fn the_sample_limit_is_two_to_the_29th_counting_every_plane() {
        assert!(check_samples(1 << 15, 1 << 14, 1).is_ok());
        assert!(check_samples(1 << 14, 1 << 14, 2).is_ok());
        assert!(check_samples((1 << 15) + 1, 1 << 14, 1).is_err());
        assert!(check_samples(1 << 14, 1 << 14, 3).is_err());
        assert!(check_samples(usize::MAX, 2, 1).is_err());
        assert!(check_samples(2, 2, usize::MAX).is_err());
    }
}
