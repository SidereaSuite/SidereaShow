//! Test-only encoders for tile-compressed FITS: Rice, gzip, quantisation with dithering and a writer for the
//! BINTABLE container. Written from the FITS standard (section 10) independently of the reader.
#![allow(dead_code)]

use crate::common::{bool_card, int_card, raw_card, str_card};
use flate2::{Compression, write::GzEncoder};
use std::io::Write;

pub mod cfitsio_fixtures;

// ---- Rice --------------------------------------------------------------------------------------------------------

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    nbits: u32,
}

impl BitWriter {
    fn new() -> Self {
        BitWriter {
            out: Vec::new(),
            acc: 0,
            nbits: 0,
        }
    }

    /// Writes the low `k` (at most 32) bits of `value`.
    fn write(&mut self, value: u64, k: u32) {
        if k == 0 {
            return;
        }
        self.acc = (self.acc << k) | (value & ((1u64 << k) - 1));
        self.nbits += k;
        while self.nbits >= 8 {
            self.nbits -= 8;
            self.out.push((self.acc >> self.nbits) as u8);
        }
        self.acc &= (1u64 << self.nbits) - 1;
    }

    /// `zeros` zero bits and a terminating one bit.
    fn write_unary(&mut self, zeros: u64) {
        for _ in 0..zeros / 32 {
            self.write(0, 32);
        }
        self.write(0, (zeros % 32) as u32);
        self.write(1, 1);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            let pad = 8 - self.nbits;
            self.write(0, pad);
        }
        self.out
    }
}

/// Rice encoder after cfitsio's `fits_rcomp` family: `bytepix` selects the sample width (1, 2 or 4 bytes).
pub fn rice_encode(values: &[i32], block: usize, bytepix: usize) -> Vec<u8> {
    let (fsbits, fsmax, bbits) = match bytepix {
        1 => (3u32, 6u32, 8u32),
        2 => (4, 14, 16),
        _ => (5, 25, 32),
    };
    let mut w = BitWriter::new();
    let first = values[0] as u32;
    for i in (0..bytepix).rev() {
        w.write(u64::from((first >> (8 * i)) & 0xff), 8);
    }
    let mut last = values[0];
    for chunk in values.chunks(block) {
        let mut mapped = Vec::with_capacity(chunk.len());
        for &v in chunk {
            // The difference wraps at the sample width, like the signed C types of the reference encoder.
            let diff = match bytepix {
                1 => i32::from((v as u8).wrapping_sub(last as u8) as i8),
                2 => i32::from((v as i16).wrapping_sub(last as i16)),
                _ => v.wrapping_sub(last),
            };
            let d = diff as u32;
            mapped.push(if diff < 0 { !(d << 1) } else { d << 1 });
            last = v;
        }
        let sum: u64 = mapped.iter().map(|&m| u64::from(m)).sum();
        let n = chunk.len() as u64;
        let dpsum = sum.saturating_sub(n / 2 + 1) / n;
        let mut psum = (dpsum >> 1) as u32;
        let mut fs = 0u32;
        while psum > 0 {
            psum >>= 1;
            fs += 1;
        }
        if fs >= fsmax {
            w.write(u64::from(fsmax + 1), fsbits);
            for &m in &mapped {
                w.write(u64::from(m), bbits);
            }
        } else if fs == 0 && sum == 0 {
            w.write(0, fsbits);
        } else {
            w.write(u64::from(fs + 1), fsbits);
            for &m in &mapped {
                w.write_unary(u64::from(m >> fs));
                w.write(u64::from(m), fs);
            }
        }
    }
    w.finish()
}

// ---- gzip --------------------------------------------------------------------------------------------------------

pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::default());
    e.write_all(bytes).unwrap();
    e.finish().unwrap()
}

/// GZIP_2 byte shuffle: all most significant bytes first, then the next byte of every sample, and so on.
pub fn shuffle(bytes: &[u8], elem: usize) -> Vec<u8> {
    let n = bytes.len() / elem;
    let mut out = vec![0u8; bytes.len()];
    for i in 0..n {
        for b in 0..elem {
            out[b * n + i] = bytes[i * elem + b];
        }
    }
    out
}

// ---- quantisation ------------------------------------------------------------------------------------------------

pub const N_RANDOM: usize = 10_000;
pub const NULL_VALUE: i32 = -2_147_483_647;
pub const ZERO_VALUE: i32 = -2_147_483_646;

/// The standard's dither table: Park-Miller with a = 16807, m = 2^31 - 1, seed 1.
pub fn randoms() -> Vec<f32> {
    let mut state = 1u64;
    (0..N_RANDOM)
        .map(|_| {
            state = 16807 * state % 2_147_483_647;
            (state as f64 / 2_147_483_647.0) as f32
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Dither {
    None,
    One,
    Two,
}

/// Quantises one tile of floats to integers: `i = round((f - zero) / scale + r - 0.5)`, NaN becomes `NULL_VALUE` and,
/// with `Dither::Two`, exact zeros become `ZERO_VALUE`.
pub fn quantise(
    values: &[f32],
    scale: f64,
    zero: f64,
    dither: Dither,
    tile_index: usize,
    dither0: i64,
) -> Vec<i32> {
    let r = randoms();
    let mut seed = (tile_index as i64 + dither0 - 1).rem_euclid(N_RANDOM as i64) as usize;
    let mut next = (r[seed] * 500.0) as usize;
    let mut out = Vec::new();
    for &f in values {
        let rv = if dither == Dither::None {
            0.5
        } else {
            f64::from(r[next])
        };
        out.push(if f.is_nan() {
            NULL_VALUE
        } else if dither == Dither::Two && f == 0.0 {
            ZERO_VALUE
        } else {
            ((f64::from(f) - zero) / scale + rv - 0.5).round() as i32
        });
        if dither != Dither::None {
            next += 1;
            if next == N_RANDOM {
                seed = (seed + 1) % N_RANDOM;
                next = (r[seed] * 500.0) as usize;
            }
        }
    }
    out
}

// ---- tiling ------------------------------------------------------------------------------------------------------

pub struct Rect {
    pub origin: [usize; 3],
    pub size: [usize; 3],
}

/// Tiles in table row order: x fastest, then y, then z. `tile` is clipped to `dims` like the reader does.
pub fn tiles_of(dims: [usize; 3], tile: [usize; 3]) -> Vec<Rect> {
    let t = [
        tile[0].min(dims[0]),
        tile[1].min(dims[1]),
        tile[2].min(dims[2]),
    ];
    let mut out = Vec::new();
    for z in (0..dims[2]).step_by(t[2]) {
        for y in (0..dims[1]).step_by(t[1]) {
            for x in (0..dims[0]).step_by(t[0]) {
                out.push(Rect {
                    origin: [x, y, z],
                    size: [
                        t[0].min(dims[0] - x),
                        t[1].min(dims[1] - y),
                        t[2].min(dims[2] - z),
                    ],
                });
            }
        }
    }
    out
}

/// The samples of one tile in tile order (x fastest) out of an image in file order.
pub fn extract<T: Copy>(image: &[T], dims: [usize; 3], r: &Rect) -> Vec<T> {
    let mut out = Vec::new();
    for z in 0..r.size[2] {
        for y in 0..r.size[1] {
            let at = ((r.origin[2] + z) * dims[1] + r.origin[1] + y) * dims[0] + r.origin[0];
            out.extend_from_slice(&image[at..at + r.size[0]]);
        }
    }
    out
}

// ---- container ---------------------------------------------------------------------------------------------------

#[derive(Default, Clone)]
pub struct TileData {
    pub comp: Vec<u8>,
    pub gzip: Option<Vec<u8>>,
    pub raw: Option<Vec<u8>>,
    pub scale: f64,
    pub zero: f64,
    pub blank: i32,
}

/// A compressed image HDU (after an empty primary HDU) assembled from already compressed tiles.
pub struct Fz {
    pub zbitpix: i64,
    pub dims: Vec<usize>,
    /// `None` leaves out the ZTILEn cards (row-by-row default).
    pub tile: Option<Vec<usize>>,
    pub cmptype: String,
    /// More table header cards: ZNAMEn/ZVALn, ZQUANTIZ, ZDITHER0, BZERO, EXTNAME, ...
    pub extra: Vec<Vec<u8>>,
    pub tiles: Vec<TileData>,
    /// 64-bit descriptors (`1QB`) instead of 32-bit (`1PB`).
    pub wide: bool,
    /// Per-tile ZSCALE, ZZERO and ZBLANK columns.
    pub scale_columns: bool,
    /// With `scale_columns`: also a ZBLANK column (a fixed ZBLANK keyword is the alternative).
    pub blank_column: bool,
    pub gzip_column: bool,
    pub raw_column: bool,
    /// (tile, count, offset) descriptors of COMPRESSED_DATA that replace the real ones.
    pub corrupt: Vec<(usize, i64, i64)>,
    /// Cards inserted right before `END` (e.g. `THEAP`).
    pub late_cards: Vec<Vec<u8>>,
    /// Name the COMPRESSED_DATA column something else (corruption test).
    pub no_data_column: bool,
}

impl Fz {
    pub fn new(zbitpix: i64, dims: &[usize], cmptype: &str) -> Self {
        Fz {
            zbitpix,
            dims: dims.to_vec(),
            tile: None,
            cmptype: cmptype.to_string(),
            extra: Vec::new(),
            tiles: Vec::new(),
            wide: false,
            scale_columns: false,
            blank_column: true,
            gzip_column: false,
            raw_column: false,
            corrupt: Vec::new(),
            late_cards: Vec::new(),
            no_data_column: false,
        }
    }

    pub fn build(&self) -> Vec<u8> {
        let desc = if self.wide { 16 } else { 8 };
        let code = if self.wide { 'Q' } else { 'P' };
        let mut columns: Vec<(&str, String, usize)> = vec![(
            if self.no_data_column {
                "NOT_THE_DATA"
            } else {
                "COMPRESSED_DATA"
            },
            format!("1{code}B(1000)"),
            desc,
        )];
        if self.gzip_column {
            columns.push(("GZIP_COMPRESSED_DATA", format!("1{code}B(1000)"), desc));
        }
        if self.raw_column {
            columns.push(("UNCOMPRESSED_DATA", format!("1{code}B(1000)"), desc));
        }
        if self.scale_columns {
            columns.push(("ZSCALE", "1D".into(), 8));
            columns.push(("ZZERO", "1D".into(), 8));
            if self.blank_column {
                columns.push(("ZBLANK", "1J".into(), 4));
            }
        }
        let row_len: usize = columns.iter().map(|c| c.2).sum();

        let mut heap: Vec<u8> = Vec::new();
        let mut table: Vec<u8> = Vec::new();
        let wide = self.wide;
        let push_desc = |table: &mut Vec<u8>, count: i64, offset: i64| {
            if wide {
                table.extend(count.to_be_bytes());
                table.extend(offset.to_be_bytes());
            } else {
                table.extend((count as i32).to_be_bytes());
                table.extend((offset as i32).to_be_bytes());
            }
        };
        for (i, t) in self.tiles.iter().enumerate() {
            let mut arrays: Vec<&[u8]> = vec![&t.comp];
            if self.gzip_column {
                arrays.push(t.gzip.as_deref().unwrap_or(&[]));
            }
            if self.raw_column {
                arrays.push(t.raw.as_deref().unwrap_or(&[]));
            }
            for (k, a) in arrays.iter().enumerate() {
                if let Some(&(_, c, o)) = self.corrupt.iter().find(|c| c.0 == i && k == 0) {
                    // A hand-made descriptor: written as given, it may be nonsense.
                    push_desc(&mut table, c, o);
                    continue;
                }
                let offset = if a.is_empty() { 0 } else { heap.len() };
                push_desc(&mut table, a.len() as i64, offset as i64);
                heap.extend_from_slice(a);
            }
            if self.scale_columns {
                table.extend(t.scale.to_be_bytes());
                table.extend(t.zero.to_be_bytes());
                if self.blank_column {
                    table.extend(t.blank.to_be_bytes());
                }
            }
        }

        let mut header = raw_card("XTENSION= 'BINTABLE'");
        header.extend(int_card("BITPIX", 8));
        header.extend(int_card("NAXIS", 2));
        header.extend(int_card("NAXIS1", row_len as i64));
        header.extend(int_card("NAXIS2", self.tiles.len() as i64));
        header.extend(int_card("PCOUNT", heap.len() as i64));
        header.extend(int_card("GCOUNT", 1));
        header.extend(int_card("TFIELDS", columns.len() as i64));
        for (n, (name, form, _)) in columns.iter().enumerate() {
            header.extend(str_card(&format!("TTYPE{}", n + 1), name));
            header.extend(str_card(&format!("TFORM{}", n + 1), form));
        }
        header.extend(bool_card("ZIMAGE", true));
        header.extend(str_card("ZCMPTYPE", &self.cmptype));
        header.extend(int_card("ZBITPIX", self.zbitpix));
        header.extend(int_card("ZNAXIS", self.dims.len() as i64));
        for (n, d) in self.dims.iter().enumerate() {
            header.extend(int_card(&format!("ZNAXIS{}", n + 1), *d as i64));
        }
        if let Some(tile) = &self.tile {
            for (n, d) in tile.iter().enumerate() {
                header.extend(int_card(&format!("ZTILE{}", n + 1), *d as i64));
            }
        }
        for c in self.extra.iter().chain(&self.late_cards) {
            header.extend(c);
        }
        header.extend(raw_card("END"));
        pad(&mut header, b' ');

        let mut data = table;
        data.extend(heap);
        pad(&mut data, 0);

        // Empty primary HDU, as written by fpack.
        let mut primary = bool_card("SIMPLE", true);
        primary.extend(int_card("BITPIX", 8));
        primary.extend(int_card("NAXIS", 0));
        primary.extend(bool_card("EXTEND", true));
        primary.extend(raw_card("END"));
        pad(&mut primary, b' ');
        [primary, header, data].concat()
    }
}

fn pad(bytes: &mut Vec<u8>, fill: u8) {
    let rem = bytes.len() % 2880;
    if rem != 0 {
        bytes.resize(bytes.len() + 2880 - rem, fill);
    }
}
