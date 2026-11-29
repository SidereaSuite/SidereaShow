//! Tile-compressed FITS images (FITS standard 4.0, section 10): a BINTABLE HDU with `ZIMAGE = T`.
//!
//! `parse` recognises such an HDU from its header cards, validates the table geometry and rebuilds the image header.
//! `decode` reads the tiles on demand: the compressed bytes of a batch of tiles are fetched from the heap with plain
//! seeks, the tiles of the batch are decompressed in parallel and copied into the output planes.
//!
//! Supported algorithms: `RICE_1`, `GZIP_1`, `GZIP_2` and `NOCOMPRESS`, for integer images and for floating-point
//! images that were quantised (with `NO_DITHER`, `SUBTRACTIVE_DITHER_1` or `SUBTRACTIVE_DITHER_2`) or stored losslessly.
//! `HCOMPRESS_1`, `PLIO_1` and unknown algorithms are reported as `Error::Unsupported` when the pixels are read.

use super::read::{find, get_f64, get_int, get_text, sample_layout};
use crate::{CardSource, Error, HeaderCard, ImageInfo, Value};
use flate2::read::GzDecoder;
use rayon::prelude::*;
use std::borrow::Cow;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::sync::OnceLock;

/// Upper bound for the samples a file can hold per byte of table and heap. Deflate reaches 1032:1 on bytes and Rice
/// with the block sizes accepted here (at most 256: 5 bits per all-zero block of 256) stays below it, so a declared
/// image beyond this cannot be backed by the file and is rejected before any allocation.
const MAX_SAMPLES_PER_BYTE: u64 = 1100;
/// Slack for tiny files (a few bytes of heap can still describe a small constant image).
const SAMPLES_SLACK: u64 = 1 << 16;
/// Largest Rice block size accepted (cfitsio writes 16 to 64 in practice, 32 by default). It also keeps the
/// samples-per-byte bound above valid for all-zero blocks.
const MAX_BLOCK_SIZE: i64 = 256;
/// Size of the dither table of the standard.
const N_RANDOM: usize = 10_000;
/// cfitsio's marker for a pixel that was exactly zero in `SUBTRACTIVE_DITHER_2`.
const ZERO_VALUE: i32 = -2_147_483_646;

/// How the pixels of the tiles are compressed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Algo {
    Rice {
        block: usize,
        bytepix: usize,
    },
    Gzip1,
    Gzip2,
    NoCompress,
    /// An algorithm this reader does not implement (`HCOMPRESS_1`, `PLIO_1`, anything unknown).
    Unsupported(String),
}

/// Quantisation of floating-point tiles.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Quantiz {
    NoDither,
    Dither1,
    Dither2,
    Unknown(String),
}

/// Where a tile's pixels sit in the table: a variable-length column (descriptor in the row, bytes in the heap).
#[derive(Debug, Clone, Copy)]
struct VarColumn {
    offset: usize,
    /// 64-bit descriptors (`Q`) instead of 32-bit (`P`).
    wide: bool,
    /// Size of one array element in bytes.
    elem: usize,
}

/// A fixed-size numeric column holding one value per tile.
#[derive(Debug, Clone, Copy)]
struct NumColumn {
    offset: usize,
    kind: char,
}

/// Everything needed to decode the tiles of one compressed image HDU.
#[derive(Debug, Clone)]
pub(crate) struct TileImage {
    hdu: usize,
    algo: Algo,
    zbitpix: i64,
    /// Image size (width, height, planes); axes beyond the third have length 1.
    dims: [usize; 3],
    /// Tile size, already clipped to `dims`.
    tile: [usize; 3],
    /// Floating-point pixels stored as scaled integers.
    quantised: bool,
    quantiz: Quantiz,
    dither0: i64,
    zscale_kw: Option<f64>,
    zzero_kw: Option<f64>,
    blank_kw: Option<i64>,
    row_len: usize,
    n_tiles: usize,
    heap_start: u64,
    heap_len: u64,
    compressed: VarColumn,
    gzip_fallback: Option<VarColumn>,
    raw_fallback: Option<VarColumn>,
    zscale_col: Option<NumColumn>,
    zzero_col: Option<NumColumn>,
    zblank_col: Option<NumColumn>,
}

/// An HDU recognised as a compressed image.
pub(crate) struct Parsed {
    /// The image header rebuilt from the Z keywords, followed by the compression cards.
    pub header: Vec<HeaderCard>,
    pub info: ImageInfo,
    /// Image axes as `ZNAXISn`.
    pub dims: Vec<u64>,
    pub zbitpix: i64,
    pub tiles: TileImage,
}

fn malformed(hdu: usize, what: &str) -> Error {
    Error::Malformed(format!("The compressed image in HDU {hdu} {what}."))
}

/// One column of the table as declared by `TFORMn`.
struct Form {
    /// Letter of the data type, `P` or `Q` for variable-length arrays.
    code: char,
    /// For `P`/`Q`: the element type letter.
    elem: Option<char>,
    repeat: usize,
}

fn parse_form(text: &str) -> Option<Form> {
    let t = text.trim();
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let repeat = if digits == 0 {
        1
    } else {
        t[..digits].parse::<usize>().ok()?
    };
    let mut rest = t[digits..].chars();
    let code = rest.next()?.to_ascii_uppercase();
    let elem = if matches!(code, 'P' | 'Q') {
        Some(rest.next()?.to_ascii_uppercase())
    } else {
        None
    };
    Some(Form { code, elem, repeat })
}

fn type_size(code: char) -> Option<usize> {
    Some(match code {
        'L' | 'B' | 'A' => 1,
        'I' => 2,
        'J' | 'E' => 4,
        'K' | 'D' | 'C' | 'P' => 8,
        'M' | 'Q' => 16,
        _ => return None,
    })
}

/// Width of a column in a table row.
fn form_width(f: &Form) -> Option<usize> {
    if f.code == 'X' {
        return Some(f.repeat.div_ceil(8));
    }
    f.repeat.checked_mul(type_size(f.code)?)
}

fn header_has(cards: &[HeaderCard], key: &str) -> bool {
    cards.iter().any(|c| c.key == key)
}

fn int_at(cards: &[HeaderCard], key: &str) -> Option<i64> {
    get_int(cards, key)
}

/// Keywords that describe the compressed table and are shown as their own group.
fn is_compression_key(key: &str) -> bool {
    // CHECKSUM and DATASUM verify the table; the checksums of the image itself are ZHECKSUM and ZDATASUM.
    const FIXED: [&str; 19] = [
        "ZIMAGE", "ZCMPTYPE", "ZBITPIX", "ZNAXIS", "ZSIMPLE", "ZTENSION", "ZPCOUNT", "ZGCOUNT",
        "ZEXTEND", "ZQUANTIZ", "ZDITHER0", "ZBLANK", "ZSCALE", "ZZERO", "ZMASKCMP", "TFIELDS",
        "THEAP", "CHECKSUM", "DATASUM",
    ];
    const NUMBERED: [&str; 12] = [
        "ZNAXIS", "ZTILE", "ZNAME", "ZVAL", "TTYPE", "TFORM", "TDIM", "TUNIT", "TZERO", "TSCAL",
        "TNULL", "TDISP",
    ];
    FIXED.contains(&key)
        || NUMBERED.iter().any(|stem| {
            key.strip_prefix(stem)
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Keywords of the table structure; the image structure comes from the Z keywords instead.
fn is_structural_key(key: &str) -> bool {
    matches!(key, "XTENSION" | "BITPIX" | "NAXIS" | "PCOUNT" | "GCOUNT")
        || key
            .strip_prefix("NAXIS")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn card(key: &str, value: Value, comment: Option<String>) -> HeaderCard {
    HeaderCard {
        key: key.to_string(),
        value,
        comment,
        source: CardSource::Fits,
    }
}

fn comment_of(cards: &[HeaderCard], key: &str) -> Option<String> {
    cards
        .iter()
        .find(|c| c.key == key)
        .and_then(|c| c.comment.clone())
}

/// Maps the Z keywords back to the structural cards of the original image, keeps all other cards of the table header
/// and appends the compression cards as their own group.
fn rebuild_header(cards: &[HeaderCard], zbitpix: i64, znaxis: &[u64]) -> Vec<HeaderCard> {
    let mut out = Vec::with_capacity(cards.len());
    let is_primary = header_has(cards, "ZSIMPLE");
    if is_primary {
        let value = find(cards, "ZSIMPLE").cloned().unwrap_or(Value::Bool(true));
        out.push(card("SIMPLE", value, comment_of(cards, "ZSIMPLE")));
    } else {
        let ext = get_text(cards, "ZTENSION").unwrap_or("IMAGE").to_string();
        out.push(card(
            "XTENSION",
            Value::Text(ext),
            comment_of(cards, "ZTENSION"),
        ));
    }
    out.push(card(
        "BITPIX",
        Value::Int(zbitpix),
        comment_of(cards, "ZBITPIX"),
    ));
    out.push(card(
        "NAXIS",
        Value::Int(znaxis.len() as i64),
        comment_of(cards, "ZNAXIS"),
    ));
    for (i, &d) in znaxis.iter().enumerate() {
        let key = format!("NAXIS{}", i + 1);
        out.push(card(
            &key,
            Value::Int(d as i64),
            comment_of(cards, &format!("Z{key}")),
        ));
    }
    if !is_primary {
        out.push(card(
            "PCOUNT",
            Value::Int(int_at(cards, "ZPCOUNT").unwrap_or(0)),
            comment_of(cards, "ZPCOUNT"),
        ));
        out.push(card(
            "GCOUNT",
            Value::Int(int_at(cards, "ZGCOUNT").unwrap_or(1)),
            comment_of(cards, "ZGCOUNT"),
        ));
    }
    if let Some(v) = find(cards, "ZEXTEND") {
        out.push(card("EXTEND", v.clone(), comment_of(cards, "ZEXTEND")));
    }
    for c in cards {
        if !is_structural_key(&c.key) && !is_compression_key(&c.key) {
            // The image's own checksums are stored as ZHECKSUM/ZDATASUM.
            let key = match c.key.as_str() {
                "ZHECKSUM" => "CHECKSUM",
                "ZDATASUM" => "DATASUM",
                other => other,
            };
            out.push(HeaderCard {
                key: key.to_string(),
                ..c.clone()
            });
        }
    }
    for c in cards {
        if is_compression_key(&c.key) {
            out.push(HeaderCard {
                source: CardSource::FitsCompression,
                ..c.clone()
            });
        }
    }
    out
}

/// Recognises a compressed image in the header of a BINTABLE HDU. `data_len` is the table plus heap size declared by
/// the header (already checked against the file length). Returns `None` for an ordinary table.
pub(crate) fn parse(
    index: usize,
    cards: &[HeaderCard],
    data_len: u64,
    scale: (f64, f64),
) -> Result<Option<Parsed>, Error> {
    parse_with(index, cards, data_len, scale, crate::MAX_SAMPLES)
}

/// `parse` with the largest accepted image (in samples) as a parameter, so tests need no huge headers.
fn parse_with(
    index: usize,
    cards: &[HeaderCard],
    data_len: u64,
    (bzero, bscale): (f64, f64),
    max_samples: usize,
) -> Result<Option<Parsed>, Error> {
    if !matches!(find(cards, "ZIMAGE"), Some(Value::Bool(true))) {
        return Ok(None);
    }
    let bad = |what: &str| malformed(index, what);
    let zbitpix = int_at(cards, "ZBITPIX").ok_or_else(|| bad("has no valid ZBITPIX card"))?;
    if !matches!(zbitpix, 8 | 16 | 32 | 64 | -32 | -64) {
        return Err(bad("has an invalid ZBITPIX value"));
    }
    let znaxis = int_at(cards, "ZNAXIS").ok_or_else(|| bad("has no valid ZNAXIS card"))?;
    if !(1..=999).contains(&znaxis) {
        return Err(bad("has a ZNAXIS outside 1 to 999"));
    }
    let mut axes = Vec::with_capacity(znaxis as usize);
    for n in 1..=znaxis {
        let v = int_at(cards, &format!("ZNAXIS{n}"))
            .and_then(|v| u64::try_from(v).ok())
            .ok_or_else(|| bad(&format!("has a missing or negative ZNAXIS{n} card")))?;
        axes.push(v);
    }
    let impossible = || bad("declares an impossible image size");
    // Axes beyond the third must have length 1 for the image to be displayable; read_image reports it.
    if axes.contains(&0) {
        // An image without pixels: the plain reader calls this an empty HDU, a compressed one stays an ordinary table.
        return Ok(None);
    }
    let total = axes
        .iter()
        .try_fold(1u64, |acc, &d| acc.checked_mul(d))
        .ok_or_else(impossible)?;
    if total > data_len.saturating_mul(MAX_SAMPLES_PER_BYTE) + SAMPLES_SLACK {
        return Err(impossible());
    }
    if total > max_samples as u64 {
        return Err(bad(&format!(
            "is too large: {total} samples, the limit is {max_samples}"
        )));
    }
    let to_usize = |v: u64| usize::try_from(v).map_err(|_| impossible());
    let dims = [
        to_usize(axes[0])?,
        to_usize(axes.get(1).copied().unwrap_or(1))?,
        to_usize(axes.get(2).copied().unwrap_or(1))?,
    ];

    // Table geometry.
    let naxis = int_at(cards, "NAXIS").unwrap_or(0);
    let row_len = int_at(cards, "NAXIS1").and_then(|v| usize::try_from(v).ok());
    let rows = int_at(cards, "NAXIS2").and_then(|v| usize::try_from(v).ok());
    let (row_len, rows) = match (naxis, row_len, rows) {
        (2, Some(l), Some(r)) => (l, r),
        _ => return Err(bad("has no valid table size")),
    };
    let table_len = (row_len as u64)
        .checked_mul(rows as u64)
        .filter(|&t| t <= data_len)
        .ok_or_else(impossible)?;
    let theap = match int_at(cards, "THEAP") {
        Some(t) => u64::try_from(t).map_err(|_| bad("has a negative THEAP"))?,
        None => table_len,
    };
    if theap > data_len {
        return Err(bad("has a heap that starts beyond the end of its data"));
    }

    // Columns.
    let tfields = int_at(cards, "TFIELDS")
        .filter(|f| (0..=999).contains(f))
        .ok_or_else(|| bad("has no valid TFIELDS card"))?;
    let mut offset = 0usize;
    let mut var: Vec<(String, VarColumn)> = Vec::new();
    let mut num: Vec<(String, NumColumn)> = Vec::new();
    for n in 1..=tfields {
        let form = get_text(cards, &format!("TFORM{n}"))
            .and_then(parse_form)
            .ok_or_else(|| bad(&format!("has an unreadable TFORM{n} card")))?;
        let width = form_width(&form)
            .ok_or_else(|| bad(&format!("has an unknown column type in TFORM{n}")))?;
        let name = get_text(cards, &format!("TTYPE{n}"))
            .unwrap_or("")
            .to_ascii_uppercase();
        if let Some(elem) = form.elem {
            let elem_size = type_size(elem).filter(|_| elem != 'P' && elem != 'Q');
            if let Some(elem) = elem_size {
                var.push((
                    name,
                    VarColumn {
                        offset,
                        wide: form.code == 'Q',
                        elem,
                    },
                ));
            }
        } else if form.repeat == 1 && matches!(form.code, 'B' | 'I' | 'J' | 'K' | 'E' | 'D') {
            num.push((
                name,
                NumColumn {
                    offset,
                    kind: form.code,
                },
            ));
        }
        offset = offset
            .checked_add(width)
            .ok_or_else(|| bad("has an oversized table row"))?;
    }
    if offset > row_len {
        return Err(bad("has table columns wider than the table row"));
    }
    let var_col = |name: &str| var.iter().find(|(n, _)| n == name).map(|(_, c)| *c);
    let num_col = |name: &str| num.iter().find(|(n, _)| n == name).map(|(_, c)| *c);
    let compressed =
        var_col("COMPRESSED_DATA").ok_or_else(|| bad("has no COMPRESSED_DATA column"))?;

    // Tiles.
    let mut tile = [1usize; 3];
    tile[0] = dims[0];
    for (i, t) in tile.iter_mut().enumerate() {
        if let Some(v) = int_at(cards, &format!("ZTILE{}", i + 1)) {
            if v < 1 {
                return Err(bad(&format!("has a ZTILE{} below 1", i + 1)));
            }
            *t = usize::try_from(v).unwrap_or(usize::MAX).min(dims[i]);
        }
    }
    let n_tiles = (0..3)
        .try_fold(1usize, |acc, i| acc.checked_mul(dims[i].div_ceil(tile[i])))
        .ok_or_else(impossible)?;
    if n_tiles > rows {
        return Err(bad(&format!(
            "needs {n_tiles} tiles, but its table has only {rows} rows"
        )));
    }

    // Algorithm and its parameters.
    let name = get_text(cards, "ZCMPTYPE")
        .ok_or_else(|| bad("has no ZCMPTYPE card"))?
        .to_ascii_uppercase();
    let mut block = 32i64;
    let mut bytepix = 4i64;
    for n in 1..=99 {
        let Some(param) = get_text(cards, &format!("ZNAME{n}")) else {
            break;
        };
        let val = int_at(cards, &format!("ZVAL{n}"));
        match (param.to_ascii_uppercase().as_str(), val) {
            ("BLOCKSIZE", Some(v)) => block = v,
            ("BYTEPIX", Some(v)) => bytepix = v,
            _ => {}
        }
    }
    let algo = match name.as_str() {
        "RICE_1" | "RICE_ONE" => {
            if !(1..=MAX_BLOCK_SIZE).contains(&block) || !matches!(bytepix, 1 | 2 | 4) {
                return Err(bad("has invalid Rice parameters (BLOCKSIZE or BYTEPIX)"));
            }
            Algo::Rice {
                block: block as usize,
                bytepix: bytepix as usize,
            }
        }
        "GZIP_1" => Algo::Gzip1,
        "GZIP_2" => Algo::Gzip2,
        "NOCOMPRESS" => Algo::NoCompress,
        other => Algo::Unsupported(other.to_string()),
    };

    // Quantisation of floating-point pixels.
    let quantiz_name = get_text(cards, "ZQUANTIZ").map(str::to_ascii_uppercase);
    let zscale_col = num_col("ZSCALE");
    let zscale_kw = get_f64(cards, "ZSCALE");
    // Scaled integers need a scale; ZQUANTIZ = NONE means the floats are stored as they are.
    let quantised = zbitpix < 0
        && quantiz_name.as_deref() != Some("NONE")
        && (zscale_col.is_some() || zscale_kw.is_some());
    if zbitpix < 0 && !quantised && matches!(algo, Algo::Rice { .. }) {
        return Err(bad(
            "is a floating-point image compressed with Rice, which needs a ZSCALE",
        ));
    }
    let quantiz = match quantiz_name.as_deref() {
        None | Some("NO_DITHER") => Quantiz::NoDither,
        Some("SUBTRACTIVE_DITHER_1") => Quantiz::Dither1,
        Some("SUBTRACTIVE_DITHER_2") => Quantiz::Dither2,
        Some(other) => Quantiz::Unknown(other.to_string()),
    };
    // ZDITHER0 is the 1-based start of the dither sequence (standard 4.0, section 10.2.2). Other writers may leave a
    // placeholder in files that are not dithered, so it is only looked at when it is used.
    let dithered = quantised && matches!(quantiz, Quantiz::Dither1 | Quantiz::Dither2);
    let dither0 = match int_at(cards, "ZDITHER0") {
        _ if !dithered => 1,
        None => 1,
        Some(v) if (1..=N_RANDOM as i64).contains(&v) => v,
        Some(_) => return Err(bad("has a ZDITHER0 outside 1 to 10000")),
    };

    let info = ImageInfo {
        width: dims[0],
        height: dims[1],
        depth: dims[2],
        sample: sample_layout(zbitpix, bzero, bscale).kind,
        compression: Some(match name.as_str() {
            "RICE_ONE" => "RICE_1".to_string(),
            _ => name,
        }),
    };
    Ok(Some(Parsed {
        header: rebuild_header(cards, zbitpix, &axes),
        info,
        dims: axes,
        zbitpix,
        tiles: TileImage {
            hdu: index,
            algo,
            zbitpix,
            dims,
            tile,
            quantised,
            quantiz,
            dither0,
            zscale_kw,
            zzero_kw: get_f64(cards, "ZZERO"),
            blank_kw: int_at(cards, "ZBLANK").or_else(|| int_at(cards, "BLANK")),
            row_len,
            n_tiles,
            heap_start: theap,
            heap_len: data_len - theap,
            compressed,
            gzip_fallback: var_col("GZIP_COMPRESSED_DATA"),
            raw_fallback: var_col("UNCOMPRESSED_DATA"),
            zscale_col,
            zzero_col: num_col("ZZERO"),
            zblank_col: num_col("ZBLANK"),
        },
    }))
}

// ---- decoding ----------------------------------------------------------------------------------------------------

/// The compressed bytes of one tile and where it goes.
struct Job {
    /// Tile number in table row order (0-based).
    index: usize,
    origin: [usize; 3],
    size: [usize; 3],
    payload: Payload,
    scale: f64,
    zero: f64,
    blank: Option<i32>,
}

enum Payload {
    Compressed(Vec<u8>),
    /// `GZIP_COMPRESSED_DATA`: the original samples, gzip-compressed, for tiles that could not be quantised.
    Gzip(Vec<u8>),
    /// `UNCOMPRESSED_DATA`: the original samples.
    Raw(Vec<u8>),
}

/// Decodes the planes `wanted` of the image into physical `f32` values (`bzero + bscale * stored`). With `flip` the
/// rows come out in reverse order (row 0 = last file row), see `docs/formats.md`.
pub(crate) fn decode(
    file: &mut File,
    t: &TileImage,
    data_offset: u64,
    wanted: &[usize],
    flip: bool,
    scale: (f64, f64),
) -> Result<Vec<Vec<f32>>, Error> {
    if let Algo::Unsupported(name) = &t.algo {
        return Err(Error::Unsupported(format!(
            "This FITS file uses {name} compression, which Siderea Show cannot read yet."
        )));
    }
    if matches!(t.algo, Algo::Rice { .. }) && t.zbitpix == 64 {
        return Err(Error::Unsupported(
            "This FITS file uses Rice compression for 64-bit integers, which the FITS standard does not define."
                .into(),
        ));
    }
    if let (true, Quantiz::Unknown(name)) = (t.quantised, &t.quantiz) {
        return Err(Error::Unsupported(format!(
            "This FITS file uses the quantisation method {name}, which Siderea Show cannot read yet."
        )));
    }
    let [w, h, _] = t.dims;
    let plane_len = w
        .checked_mul(h)
        .ok_or_else(|| malformed(t.hdu, "declares an impossible image size"))?;
    let mut planes: Vec<Vec<f32>> = Vec::with_capacity(wanted.len());
    for _ in wanted {
        planes.push(zeroed(plane_len).map_err(|_| image_too_large(t))?);
    }

    // The table rows of all tiles; `parse` checked that they lie inside the table.
    let table_bytes = t.n_tiles * t.row_len;
    let mut table = zeroed::<u8>(table_bytes).map_err(|_| image_too_large(t))?;
    file.seek(SeekFrom::Start(data_offset))?;
    read_exact(file, &mut table, t.hdu)?;

    let tiles_x = t.dims[0].div_ceil(t.tile[0]);
    let tiles_y = t.dims[1].div_ceil(t.tile[1]);
    let needed: Vec<usize> = (0..t.n_tiles)
        .filter(|&i| {
            let tz = i / (tiles_x * tiles_y);
            let z0 = tz * t.tile[2];
            let z1 = (z0 + t.tile[2]).min(t.dims[2]);
            wanted.iter().any(|&p| (z0..z1).contains(&p))
        })
        .collect();

    let batch = (rayon::current_num_threads() * 4).max(8);
    for chunk in needed.chunks(batch) {
        let mut jobs = Vec::with_capacity(chunk.len());
        for &i in chunk {
            let row = &table[i * t.row_len..(i + 1) * t.row_len];
            jobs.push(read_job(file, t, data_offset, row, i)?);
        }
        let decoded: Vec<Vec<f32>> = jobs
            .par_iter()
            .map(|job| decode_tile(t, job, scale))
            .collect::<Result<_, _>>()?;
        for (job, values) in jobs.iter().zip(&decoded) {
            scatter(t, job, values, wanted, &mut planes);
        }
    }

    if flip {
        for plane in &mut planes {
            reverse_rows(plane, w);
        }
    }
    Ok(planes)
}

fn read_exact(file: &mut File, buf: &mut [u8], hdu: usize) -> Result<(), Error> {
    file.read_exact(buf).map_err(|e| match e.kind() {
        ErrorKind::UnexpectedEof => malformed(hdu, "is cut off: the file ends inside its data"),
        _ => Error::Io(e),
    })
}

fn reverse_rows(plane: &mut [f32], width: usize) {
    if width == 0 {
        return;
    }
    let rows = plane.len() / width;
    for r in 0..rows / 2 {
        let (top, bottom) = plane.split_at_mut((rows - 1 - r) * width);
        top[r * width..(r + 1) * width].swap_with_slice(&mut bottom[..width]);
    }
}

/// Copies a decoded tile into the output planes it overlaps.
fn scatter(t: &TileImage, job: &Job, values: &[f32], wanted: &[usize], planes: &mut [Vec<f32>]) {
    let [w, ..] = t.dims;
    let [x0, y0, z0] = job.origin;
    let [tw, th, td] = job.size;
    for dz in 0..td {
        let Some(slot) = wanted.iter().position(|&p| p == z0 + dz) else {
            continue;
        };
        for dy in 0..th {
            let src = &values[(dz * th + dy) * tw..(dz * th + dy + 1) * tw];
            let at = (y0 + dy) * w + x0;
            planes[slot][at..at + tw].copy_from_slice(src);
        }
    }
}

fn num_value(row: &[u8], col: NumColumn) -> Option<f64> {
    let b = row.get(col.offset..)?;
    Some(match col.kind {
        'B' => f64::from(*b.first()?),
        'I' => f64::from(i16::from_be_bytes(b.get(..2)?.try_into().ok()?)),
        'J' => f64::from(i32::from_be_bytes(b.get(..4)?.try_into().ok()?)),
        'K' => i64::from_be_bytes(b.get(..8)?.try_into().ok()?) as f64,
        'E' => f64::from(f32::from_be_bytes(b.get(..4)?.try_into().ok()?)),
        _ => f64::from_be_bytes(b.get(..8)?.try_into().ok()?),
    })
}

/// (byte length, heap offset) of the array a descriptor points at; `Ok(None)` for an empty array and `Err` for a
/// negative 64-bit value. 32-bit (`P`) descriptors are unsigned, like cfitsio reads them.
fn descriptor(row: &[u8], col: VarColumn) -> Result<Option<(u64, u64)>, ()> {
    let b = row.get(col.offset..).ok_or(())?;
    let word = |range: std::ops::Range<usize>| -> Result<[u8; 8], ()> {
        b.get(range)
            .and_then(|s| <[u8; 8]>::try_from(s).ok())
            .ok_or(())
    };
    let (count, off) = if col.wide {
        let (c, o) = (
            i64::from_be_bytes(word(0..8)?),
            i64::from_be_bytes(word(8..16)?),
        );
        (
            u64::try_from(c).map_err(|_| ())?,
            u64::try_from(o).map_err(|_| ())?,
        )
    } else {
        let w = word(0..8)?;
        (
            u64::from(u32::from_be_bytes([w[0], w[1], w[2], w[3]])),
            u64::from(u32::from_be_bytes([w[4], w[5], w[6], w[7]])),
        )
    };
    if count == 0 {
        return Ok(None);
    }
    Ok(Some((count.saturating_mul(col.elem as u64), off)))
}

/// Largest byte length a valid gzip stream of `raw` bytes can have (stored blocks plus header and trailer).
fn gzip_limit(raw: usize) -> usize {
    raw.saturating_add(raw / 512).saturating_add(1024)
}

/// Largest byte length a Rice stream of `n` samples can have: the first sample, every sample directly coded
/// (twice over, normal coding of a block may cost more than that) and the block headers.
fn rice_limit(n: usize, block: usize, bytepix: usize) -> usize {
    n.saturating_mul(2 * bytepix)
        .saturating_add(n.div_ceil(block))
        .saturating_add(bytepix + 16)
}

/// Reads the compressed bytes of tile `index` from the heap.
fn read_job(
    file: &mut File,
    t: &TileImage,
    data_offset: u64,
    row: &[u8],
    index: usize,
) -> Result<Job, Error> {
    let tiles_x = t.dims[0].div_ceil(t.tile[0]);
    let tiles_y = t.dims[1].div_ceil(t.tile[1]);
    let (tx, ty, tz) = (
        index % tiles_x,
        (index / tiles_x) % tiles_y,
        index / (tiles_x * tiles_y),
    );
    let origin = [tx * t.tile[0], ty * t.tile[1], tz * t.tile[2]];
    let size = [
        t.tile[0].min(t.dims[0] - origin[0]),
        t.tile[1].min(t.dims[1] - origin[1]),
        t.tile[2].min(t.dims[2] - origin[2]),
    ];

    // Byte lengths no valid tile of this size exceeds; descriptors beyond them (e.g. many tiles pointing at the same
    // large heap region) are rejected before anything is read.
    let n = size.iter().product::<usize>();
    let raw_len = n.saturating_mul((t.zbitpix.unsigned_abs() / 8) as usize);
    let compressed_limit = match &t.algo {
        Algo::Rice { block, bytepix } => rice_limit(n, *block, *bytepix),
        Algo::Gzip1 | Algo::Gzip2 if t.quantised => gzip_limit(n.saturating_mul(4)),
        Algo::Gzip1 | Algo::Gzip2 => gzip_limit(raw_len),
        _ if t.quantised => n.saturating_mul(4),
        _ => raw_len,
    };

    let mut fetch = |col: VarColumn, limit: usize| -> Result<Option<Vec<u8>>, Error> {
        let desc = descriptor(row, col).map_err(|()| {
            malformed(
                t.hdu,
                &format!("has a negative array descriptor in tile {}", index + 1),
            )
        })?;
        let Some((len, off)) = desc else {
            return Ok(None);
        };
        if off.checked_add(len).is_none_or(|end| end > t.heap_len) {
            return Err(malformed(
                t.hdu,
                &format!(
                    "has tile {} pointing outside the heap of its table",
                    index + 1
                ),
            ));
        }
        if len > limit as u64 {
            return Err(malformed(
                t.hdu,
                &format!(
                    "has tile {} with {len} compressed bytes, larger than any valid tile of {n} pixels",
                    index + 1
                ),
            ));
        }
        file.seek(SeekFrom::Start(data_offset + t.heap_start + off))?;
        let mut bytes = zeroed::<u8>(len as usize).map_err(|_| image_too_large(t))?;
        read_exact(file, &mut bytes, t.hdu)?;
        Ok(Some(bytes))
    };
    let payload = if let Some(b) = fetch(t.compressed, compressed_limit)? {
        Payload::Compressed(b)
    } else if let Some(b) = t
        .gzip_fallback
        .map(|c| fetch(c, gzip_limit(raw_len)))
        .transpose()?
        .flatten()
    {
        Payload::Gzip(b)
    } else if let Some(b) = t
        .raw_fallback
        .map(|c| fetch(c, raw_len))
        .transpose()?
        .flatten()
    {
        Payload::Raw(b)
    } else {
        return Err(malformed(
            t.hdu,
            &format!("has no data for tile {}", index + 1),
        ));
    };

    let scale = t
        .zscale_col
        .and_then(|c| num_value(row, c))
        .or(t.zscale_kw)
        .unwrap_or(1.0);
    let zero = t
        .zzero_col
        .and_then(|c| num_value(row, c))
        .or(t.zzero_kw)
        .unwrap_or(0.0);
    let blank = t
        .zblank_col
        .and_then(|c| num_value(row, c))
        .map(|v| v as i64)
        .or(t.blank_kw)
        .and_then(|v| i32::try_from(v).ok());
    Ok(Job {
        index,
        origin,
        size,
        payload,
        scale,
        zero,
        blank,
    })
}

fn bad_tile(t: &TileImage, job: &Job, what: &str) -> Error {
    malformed(
        t.hdu,
        &format!("has a damaged tile {}: {what}", job.index + 1),
    )
}

/// Why a tile could not be decoded: its data is damaged, or a buffer for it could not be allocated.
#[derive(Debug, PartialEq, Eq)]
enum Fail {
    Damaged(&'static str),
    NoMemory,
}

/// The error for an image whose buffers cannot be allocated.
fn too_large_to_open(samples: usize) -> Error {
    Error::Unsupported(format!(
        "This image is too large to open ({samples} samples)."
    ))
}

fn image_too_large(t: &TileImage) -> Error {
    too_large_to_open(t.dims.iter().fold(1usize, |a, &d| a.saturating_mul(d)))
}

fn tile_error(t: &TileImage, job: &Job, f: Fail) -> Error {
    match f {
        Fail::Damaged(what) => bad_tile(t, job, what),
        Fail::NoMemory => image_too_large(t),
    }
}

/// An empty vector with room for exactly `n` items; reports an allocation failure instead of aborting.
fn reserved<T>(n: usize) -> Result<Vec<T>, Fail> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Fail::NoMemory)?;
    Ok(v)
}

/// A zero-filled vector of `n` items that reports an allocation failure instead of aborting.
fn zeroed<T: Clone + Default>(n: usize) -> Result<Vec<T>, Fail> {
    let mut v = reserved(n)?;
    v.resize(n, T::default());
    Ok(v)
}

fn decode_tile(t: &TileImage, job: &Job, scale: (f64, f64)) -> Result<Vec<f32>, Error> {
    let n = job.size.iter().product::<usize>();
    let elem = (t.zbitpix.unsigned_abs() / 8) as usize;
    let raw_len = n
        .checked_mul(elem)
        .ok_or_else(|| bad_tile(t, job, "the tile is too large"))?;
    decode_payload(t, job, n, raw_len, elem, scale).map_err(|f| tile_error(t, job, f))
}

fn decode_payload(
    t: &TileImage,
    job: &Job,
    n: usize,
    raw_len: usize,
    elem: usize,
    scale: (f64, f64),
) -> Result<Vec<f32>, Fail> {
    match &job.payload {
        Payload::Raw(bytes) => {
            if bytes.len() != raw_len {
                return Err(Fail::Damaged("its uncompressed data has the wrong size"));
            }
            samples_to_f32(bytes, t.zbitpix, scale)
        }
        Payload::Gzip(bytes) => samples_to_f32(&gunzip(bytes, raw_len)?, t.zbitpix, scale),
        Payload::Compressed(bytes) => {
            if t.quantised {
                let q = quantised_ints(t, bytes, n)?;
                unquantise(t, job, &q, scale)
            } else {
                match &t.algo {
                    Algo::Rice { block, bytepix } => {
                        let q = rice_decode(bytes, n, *block, *bytepix)?;
                        let mut out = reserved(q.len())?;
                        out.extend(q.iter().map(|&v| (scale.0 + scale.1 * f64::from(v)) as f32));
                        Ok(out)
                    }
                    algo => {
                        samples_to_f32(&plain_bytes(algo, bytes, raw_len, elem)?, t.zbitpix, scale)
                    }
                }
            }
        }
    }
}

/// The scaled integers of a quantised tile.
fn quantised_ints(t: &TileImage, bytes: &[u8], n: usize) -> Result<Vec<i32>, Fail> {
    match &t.algo {
        Algo::Rice { block, bytepix } => rice_decode(bytes, n, *block, *bytepix),
        algo => {
            let raw = plain_bytes(algo, bytes, n.saturating_mul(4), 4)?;
            let mut out = reserved(n)?;
            out.extend(
                raw.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| i32::from_be_bytes(*b)),
            );
            Ok(out)
        }
    }
}

/// Bytes of a tile compressed with GZIP_1, GZIP_2 or not at all, in the original big-endian layout.
fn plain_bytes<'a>(
    algo: &Algo,
    bytes: &'a [u8],
    len: usize,
    elem: usize,
) -> Result<Cow<'a, [u8]>, Fail> {
    match algo {
        Algo::Gzip1 => gunzip(bytes, len).map(Cow::Owned),
        Algo::Gzip2 => unshuffle(&gunzip(bytes, len)?, elem).map(Cow::Owned),
        _ => {
            if bytes.len() == len {
                Ok(Cow::Borrowed(bytes))
            } else {
                Err(Fail::Damaged("its uncompressed data has the wrong size"))
            }
        }
    }
}

/// Inflates a gzip stream that must hold exactly `len` bytes. A deflate stream expands at most 1032 times, so a
/// longer claim is wrong without inflating anything and no buffer larger than the stream can fill is reserved.
fn gunzip(bytes: &[u8], len: usize) -> Result<Vec<u8>, Fail> {
    const WRONG_SIZE: Fail = Fail::Damaged("the gzip data has the wrong size");
    if len > bytes.len().saturating_mul(1032).saturating_add(64) {
        return Err(WRONG_SIZE);
    }
    let mut out = zeroed::<u8>(len)?;
    let mut decoder = GzDecoder::new(bytes);
    decoder.read_exact(&mut out).map_err(|e| match e.kind() {
        ErrorKind::UnexpectedEof => WRONG_SIZE,
        _ => Fail::Damaged("the gzip data is corrupt"),
    })?;
    // The stream must end exactly here.
    let mut extra = [0u8; 1];
    match decoder.read(&mut extra) {
        Ok(0) => Ok(out),
        Ok(_) => Err(WRONG_SIZE),
        Err(_) => Err(Fail::Damaged("the gzip data is corrupt")),
    }
}

/// Undoes the byte shuffle of GZIP_2: the file stores the most significant bytes of all samples first, then the next
/// byte of all samples, and so on.
fn unshuffle(shuffled: &[u8], elem: usize) -> Result<Vec<u8>, Fail> {
    let n = shuffled.len().checked_div(elem).unwrap_or(0);
    let mut out = zeroed::<u8>(shuffled.len())?;
    for b in 0..elem {
        for i in 0..n {
            out[i * elem + b] = shuffled[b * n + i];
        }
    }
    Ok(out)
}

/// Big-endian samples of the original image type as physical values.
fn samples_to_f32(bytes: &[u8], bitpix: i64, s: (f64, f64)) -> Result<Vec<f32>, Fail> {
    fn map<const N: usize>(
        bytes: &[u8],
        s: (f64, f64),
        f: impl Fn([u8; N]) -> f64,
    ) -> Result<Vec<f32>, Fail> {
        let chunks = bytes.as_chunks::<N>().0;
        let mut out = reserved(chunks.len())?;
        out.extend(chunks.iter().map(|b| (s.0 + s.1 * f(*b)) as f32));
        Ok(out)
    }
    match bitpix {
        8 => map::<1>(bytes, s, |b| f64::from(b[0])),
        16 => map::<2>(bytes, s, |b| f64::from(i16::from_be_bytes(b))),
        32 => map::<4>(bytes, s, |b| f64::from(i32::from_be_bytes(b))),
        64 => map::<8>(bytes, s, |b| i64::from_be_bytes(b) as f64),
        -32 => map::<4>(bytes, s, |b| f64::from(f32::from_be_bytes(b))),
        _ => map::<8>(bytes, s, f64::from_be_bytes),
    }
}

// ---- Rice --------------------------------------------------------------------------------------------------------

/// Most significant bit first reader over a byte slice.
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u64,
    nbits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader {
            data,
            pos: 0,
            acc: 0,
            nbits: 0,
        }
    }

    fn fill(&mut self) {
        while self.nbits <= 56 && self.pos < self.data.len() {
            self.acc = (self.acc << 8) | u64::from(self.data[self.pos]);
            self.pos += 1;
            self.nbits += 8;
        }
    }

    /// Reads `k` (at most 32) bits; `None` when the data ends first.
    fn read(&mut self, k: u32) -> Option<u32> {
        if k == 0 {
            return Some(0);
        }
        if self.nbits < k {
            self.fill();
            if self.nbits < k {
                return None;
            }
        }
        self.nbits -= k;
        Some(((self.acc >> self.nbits) & ((1u64 << k) - 1)) as u32)
    }

    /// Counts the zero bits in front of the next one bit and consumes them together with that bit.
    fn zeros(&mut self) -> Option<u32> {
        let mut zeros = 0u32;
        loop {
            if self.nbits == 0 {
                self.fill();
                if self.nbits == 0 {
                    return None;
                }
            }
            let lead = (self.acc << (64 - self.nbits)).leading_zeros();
            if lead < self.nbits {
                self.nbits -= lead + 1;
                return Some(zeros.saturating_add(lead));
            }
            zeros = zeros.saturating_add(self.nbits);
            self.nbits = 0;
        }
    }
}

/// Rice decoding (`fits_rdecomp` of cfitsio): `n` samples of `bytepix` bytes, differences coded per block.
/// Samples are returned as the signed integers they were encoded from (unsigned for one byte).
fn rice_decode(data: &[u8], n: usize, block: usize, bytepix: usize) -> Result<Vec<i32>, Fail> {
    const ENDS_EARLY: Fail = Fail::Damaged("the Rice data ends early");
    let (fsbits, fsmax, bbits) = match bytepix {
        1 => (3u32, 6u32, 8u32),
        2 => (4, 14, 16),
        _ => (5, 25, 32),
    };
    let mask: u32 = if bytepix == 4 {
        u32::MAX
    } else {
        (1u32 << (8 * bytepix)) - 1
    };
    let first = data.get(..bytepix).ok_or(ENDS_EARLY)?;
    // Every block costs at least `fsbits` bits, which bounds what a stream of this length can hold.
    let capacity = (data.len().saturating_mul(8) / fsbits as usize).saturating_add(1);
    if n > capacity.saturating_mul(block) {
        return Err(ENDS_EARLY);
    }
    let mut last = first.iter().fold(0u32, |acc, &b| (acc << 8) | u32::from(b));
    let to_signed = |v: u32| -> i32 {
        match bytepix {
            1 => v as i32,
            2 => i32::from(v as u16 as i16),
            _ => v as i32,
        }
    };
    let mut bits = BitReader::new(&data[bytepix..]);
    let mut out: Vec<i32> = reserved(n)?;
    let unmap = |d: u32| if d & 1 == 0 { d >> 1 } else { !(d >> 1) };
    while out.len() < n {
        let fs = i64::from(bits.read(fsbits).ok_or(ENDS_EARLY)?) - 1;
        let count = block.min(n - out.len());
        if fs < 0 {
            // Low entropy: every difference in the block is zero.
            out.extend(std::iter::repeat_n(to_signed(last), count));
        } else if fs as u32 >= fsmax {
            for _ in 0..count {
                let d = bits.read(bbits).ok_or(ENDS_EARLY)?;
                last = unmap(d).wrapping_add(last) & mask;
                out.push(to_signed(last));
            }
        } else {
            let fs = fs as u32;
            for _ in 0..count {
                let zeros = bits.zeros().ok_or(ENDS_EARLY)?;
                let low = bits.read(fs).ok_or(ENDS_EARLY)?;
                let d = ((u64::from(zeros) << fs) | u64::from(low)) as u32;
                last = unmap(d).wrapping_add(last) & mask;
                out.push(to_signed(last));
            }
        }
    }
    Ok(out)
}

// ---- quantisation ------------------------------------------------------------------------------------------------

/// The 10000 dither values of the standard: a Park-Miller generator (a = 16807, m = 2^31 - 1, seed 1), stored as
/// single-precision floats like cfitsio's `fits_init_randoms`.
fn randoms() -> &'static [f32; N_RANDOM] {
    static TABLE: OnceLock<Box<[f32; N_RANDOM]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Box::new([0f32; N_RANDOM]);
        let (a, m) = (16807.0f64, 2147483647.0f64);
        let mut seed = 1.0f64;
        for r in table.iter_mut() {
            let temp = a * seed;
            seed = temp - m * (temp / m).floor();
            *r = (seed / m) as f32;
        }
        table
    })
}

/// Turns the integers of a quantised tile back into floating-point physical values (standard 4.0, section 10.2).
fn unquantise(t: &TileImage, job: &Job, q: &[i32], s: (f64, f64)) -> Result<Vec<f32>, Fail> {
    let table = randoms();
    let dither = matches!(t.quantiz, Quantiz::Dither1 | Quantiz::Dither2);
    let zero_marker = t.quantiz == Quantiz::Dither2;
    // The random sequence starts at a position given by the tile number and ZDITHER0.
    let mut seed = (job.index as i64 + t.dither0 - 1).rem_euclid(N_RANDOM as i64) as usize;
    let mut next = (table[seed] * 500.0) as usize;
    let mut out = reserved(q.len())?;
    for &v in q {
        let value = if Some(v) == job.blank {
            f64::NAN
        } else if zero_marker && v == ZERO_VALUE {
            0.0
        } else if dither {
            (f64::from(v) - f64::from(table[next]) + 0.5) * job.scale + job.zero
        } else {
            f64::from(v) * job.scale + job.zero
        };
        out.push((s.0 + s.1 * value) as f32);
        if dither {
            next += 1;
            if next == N_RANDOM {
                seed += 1;
                if seed == N_RANDOM {
                    seed = 0;
                }
                next = (table[seed] * 500.0) as usize;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dither_table_follows_the_park_miller_sequence() {
        let r = randoms();
        let m = 2147483647.0f64;
        // The first states of the generator seeded with 1: 16807, 16807^2, ...
        for (i, seed) in [16807u64, 282475249, 1622650073, 984943658, 1144108930]
            .into_iter()
            .enumerate()
        {
            assert_eq!(r[i], (seed as f64 / m) as f32, "value {i}");
        }
        assert!((r[0] - 7.826_369e-6).abs() < 1e-11);
        assert!((r[1] - 0.131_538_2).abs() < 1e-6);
        assert!((r[2] - 0.755_605).abs() < 1e-6);
        assert!(r.iter().all(|&v| (0.0..=1.0).contains(&v)));
    }

    #[test]
    fn the_10000th_generator_state_is_the_documented_check_value() {
        // Park and Miller's check: after 10000 steps from seed 1 the state is 1043618065 (cfitsio asserts the same).
        let (a, m) = (16807u64, 2147483647u64);
        let seed = (0..N_RANDOM).fold(1u64, |s, _| a * s % m);
        assert_eq!(seed, 1_043_618_065);
        // The table's last value is that state, rounded to f32.
        assert_eq!(randoms()[N_RANDOM - 1], (seed as f64 / m as f64) as f32);
    }

    #[test]
    fn bit_reader_reads_msb_first_and_counts_zeros() {
        let mut r = BitReader::new(&[0b1010_0000, 0b0001_1111]);
        assert_eq!(r.read(3), Some(0b101));
        assert_eq!(r.zeros(), Some(8));
        assert_eq!(r.read(4), Some(0b1111));
        assert_eq!(r.read(1), None);
        assert_eq!(BitReader::new(&[0, 0]).zeros(), None);
    }

    #[test]
    fn unshuffle_restores_big_endian_samples() {
        // Two 4-byte samples 0x01020304 and 0x05060708, shuffled by byte position.
        let shuffled = [1u8, 5, 2, 6, 3, 7, 4, 8];
        assert_eq!(unshuffle(&shuffled, 4), Ok(vec![1, 2, 3, 4, 5, 6, 7, 8]));
    }

    #[test]
    fn rice_stream_that_ends_early_is_rejected() {
        assert!(rice_decode(&[0, 0, 0], 4, 32, 4).is_err());
        assert!(rice_decode(&[0, 0, 0, 7], 4, 32, 4).is_err());
    }

    #[test]
    fn column_forms_are_parsed() {
        let f = parse_form("1PB(2880)").unwrap();
        assert_eq!((f.code, f.elem, f.repeat), ('P', Some('B'), 1));
        let f = parse_form("QJ").unwrap();
        assert_eq!((f.code, f.elem, f.repeat), ('Q', Some('J'), 1));
        assert_eq!(form_width(&parse_form("1D").unwrap()), Some(8));
        assert_eq!(form_width(&parse_form("1PB(9)").unwrap()), Some(8));
        assert_eq!(form_width(&parse_form("1QB").unwrap()), Some(16));
        assert_eq!(form_width(&parse_form("9X").unwrap()), Some(2));
        assert!(parse_form("1P").is_none());
        assert!(parse_form("").is_none());
        assert!(form_width(&parse_form("1Z").unwrap()).is_none());
    }

    #[test]
    fn compression_keys_are_recognised() {
        for k in [
            "ZIMAGE", "ZNAXIS2", "ZTILE1", "ZNAME2", "TTYPE3", "TFORM1", "THEAP",
        ] {
            assert!(is_compression_key(k), "{k}");
        }
        for k in ["ZEROPT", "TELESCOP", "TTYPE", "EXPTIME", "ZNAXISX"] {
            assert!(!is_compression_key(k), "{k}");
        }
        assert!(is_structural_key("NAXIS2"));
        assert!(!is_structural_key("NAXISX"));
    }

    #[test]
    fn a_failed_allocation_is_an_unsupported_error_not_an_abort() {
        assert_eq!(zeroed::<f32>(usize::MAX / 8), Err(Fail::NoMemory));
        assert_eq!(reserved::<u8>(usize::MAX), Err(Fail::NoMemory));
        assert_eq!(zeroed::<u8>(3), Ok(vec![0, 0, 0]));
        match too_large_to_open(7) {
            Error::Unsupported(m) => assert_eq!(m, "This image is too large to open (7 samples)."),
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn gunzip_checks_the_size_before_reserving_and_demands_an_exact_end() {
        use flate2::{Compression, write::GzEncoder};
        use std::io::Write;
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(&[7u8; 100]).unwrap();
        let gz = e.finish().unwrap();
        assert_eq!(gunzip(&gz, 100), Ok(vec![7u8; 100]));
        // Too short, too long and an absurd claim (no buffer of this size may be reserved for 30 bytes of input).
        assert!(matches!(gunzip(&gz, 99), Err(Fail::Damaged(_))));
        assert!(matches!(gunzip(&gz, 101), Err(Fail::Damaged(_))));
        assert!(matches!(gunzip(&gz, usize::MAX / 2), Err(Fail::Damaged(_))));
        assert!(matches!(gunzip(&[1, 2, 3], 4), Err(Fail::Damaged(_))));
    }

    #[test]
    fn rice_decode_does_not_reserve_more_than_the_stream_can_hold() {
        assert!(matches!(
            rice_decode(&[0u8; 12], usize::MAX / 8, 32, 4),
            Err(Fail::Damaged(_))
        ));
    }

    fn header(zbitpix: i64, axes: &[i64], extra: &[(&str, Value)]) -> Vec<HeaderCard> {
        let mut cards = vec![
            ("ZIMAGE", Value::Bool(true)),
            ("ZCMPTYPE", Value::Text("GZIP_1".into())),
            ("ZBITPIX", Value::Int(zbitpix)),
            ("ZNAXIS", Value::Int(axes.len() as i64)),
        ];
        let owned: Vec<(String, Value)> = axes
            .iter()
            .enumerate()
            .map(|(i, &d)| (format!("ZNAXIS{}", i + 1), Value::Int(d)))
            .collect();
        let mut out: Vec<HeaderCard> = cards.drain(..).map(|(k, v)| card(k, v, None)).collect();
        out.extend(owned.into_iter().map(|(k, v)| card(&k, v, None)));
        for (k, v) in [
            ("NAXIS", Value::Int(2)),
            ("NAXIS1", Value::Int(8)),
            ("NAXIS2", Value::Int(axes[1])),
            ("TFIELDS", Value::Int(1)),
            ("TTYPE1", Value::Text("COMPRESSED_DATA".into())),
            ("TFORM1", Value::Text("1PB(10)".into())),
        ] {
            out.push(card(k, v, None));
        }
        out.extend(extra.iter().map(|(k, v)| card(k, v.clone(), None)));
        out
    }

    #[test]
    fn the_sample_cap_is_a_parameter_of_parse_with() {
        let cards = header(8, &[11, 10], &[]);
        let data_len = 1 << 20;
        match parse_with(1, &cards, data_len, (0.0, 1.0), 100) {
            Err(Error::Malformed(m)) => assert!(m.contains("too large"), "{m}"),
            other => panic!("expected Malformed, got {:?}", other.map(|p| p.is_some())),
        }
        assert!(
            parse_with(1, &cards, data_len, (0.0, 1.0), 110)
                .unwrap()
                .is_some()
        );
        let cards = header(8, &[10, 10], &[]);
        assert!(
            parse_with(1, &cards, data_len, (0.0, 1.0), 100)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn the_default_cap_is_the_shared_one() {
        assert_eq!(crate::MAX_SAMPLES, 1 << 29);
    }
}
