//! Tile-compressed FITS (`.fz`) tests. Every file is built in the test with the encoders of `fz_encode`; the read
//! results are compared with the same image stored uncompressed. If `fpack`/`funpack` are installed they provide an
//! independent cross-check, real samples are optional (`SIDEREA_SHOW_SAMPLES`).

mod common;
mod fz_encode;

use common::*;
use fz_encode::*;
use show_io::{
    CardSource, Document, Error, HduKind, Image, SampleKind, Value, open, read_image,
    supported_extension,
};
use std::path::{Path, PathBuf};
use std::process::Command;

// ---- helpers -----------------------------------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    /// Uniform in `-n..=n`.
    fn noise(&mut self, n: i64) -> i64 {
        (self.next() % (2 * n as u64 + 1)) as i64 - n
    }
}

/// A smooth pattern with noise in `lo..=hi`, in file order (x fastest, then y, then planes).
fn gen_ints(dims: [usize; 3], lo: i64, hi: i64, noise: i64, seed: u64) -> Vec<i64> {
    let mut rng = Rng(seed);
    let mut out = Vec::new();
    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let base = ((x * 13 + y * 29 + z * 101) % 997) as i64;
                let v = lo + base * (hi - lo) / 996 + rng.noise(noise);
                out.push(v.clamp(lo, hi));
            }
        }
    }
    out
}

fn gen_floats(dims: [usize; 3], seed: u64) -> Vec<f32> {
    let mut rng = Rng(seed);
    gen_ints(dims, 0, 4000, 0, seed)
        .iter()
        .map(|&v| v as f32 * 0.37 + rng.noise(50) as f32 * 0.01 - 20.0)
        .collect()
}

fn be_ints(samples: &[i64], bitpix: i64) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|&v| match bitpix {
            8 => (v as u8).to_be_bytes().to_vec(),
            16 => (v as i16).to_be_bytes().to_vec(),
            32 => (v as i32).to_be_bytes().to_vec(),
            _ => v.to_be_bytes().to_vec(),
        })
        .collect()
}

fn axes(dims: [usize; 3]) -> Vec<usize> {
    if dims[2] == 1 {
        vec![dims[0], dims[1]]
    } else {
        dims.to_vec()
    }
}

#[derive(Clone, Copy, Debug)]
enum Algo {
    Rice { block: usize, bytepix: usize },
    Gzip1,
    Gzip2,
    NoCompress,
}

impl Algo {
    fn name(self) -> &'static str {
        match self {
            Algo::Rice { .. } => "RICE_1",
            Algo::Gzip1 => "GZIP_1",
            Algo::Gzip2 => "GZIP_2",
            Algo::NoCompress => "NOCOMPRESS",
        }
    }

    /// Header cards that carry the algorithm's parameters.
    fn params(self) -> Vec<Vec<u8>> {
        match self {
            Algo::Rice { block, bytepix } => vec![
                str_card("ZNAME1", "BLOCKSIZE"),
                int_card("ZVAL1", block as i64),
                str_card("ZNAME2", "BYTEPIX"),
                int_card("ZVAL2", bytepix as i64),
            ],
            _ => Vec::new(),
        }
    }

    /// Compresses already big-endian samples of `elem` bytes (Rice takes the integers instead).
    fn compress_bytes(self, be: &[u8], elem: usize) -> Vec<u8> {
        match self {
            Algo::Gzip1 => gzip(be),
            Algo::Gzip2 => gzip(&shuffle(be, elem)),
            Algo::NoCompress => be.to_vec(),
            Algo::Rice { .. } => panic!("Rice works on integers"),
        }
    }
}

fn tile_or_row(dims: [usize; 3], tile: Option<[usize; 3]>) -> [usize; 3] {
    tile.unwrap_or([dims[0], 1, 1])
}

fn set_tile(fz: &mut Fz, tile: Option<[usize; 3]>, dims: [usize; 3]) {
    fz.tile = tile.map(|t| t[..axes(dims).len()].to_vec());
}

/// An integer image compressed tile by tile.
fn int_fz(
    zbitpix: i64,
    dims: [usize; 3],
    tile: Option<[usize; 3]>,
    algo: Algo,
    extra: &[Vec<u8>],
    samples: &[i64],
) -> Fz {
    let mut fz = Fz::new(zbitpix, &axes(dims), algo.name());
    set_tile(&mut fz, tile, dims);
    fz.extra = algo.params();
    fz.extra.extend(extra.iter().cloned());
    for rect in tiles_of(dims, tile_or_row(dims, tile)) {
        let tile_samples = extract(samples, dims, &rect);
        let comp = match algo {
            Algo::Rice { block, bytepix } => {
                let ints: Vec<i32> = tile_samples.iter().map(|&v| v as i32).collect();
                rice_encode(&ints, block, bytepix)
            }
            other => other.compress_bytes(
                &be_ints(&tile_samples, zbitpix),
                (zbitpix.unsigned_abs() / 8) as usize,
            ),
        };
        fz.tiles.push(TileData {
            comp,
            ..TileData::default()
        });
    }
    fz
}

/// A floating-point image stored without quantisation (raw big-endian samples, compressed with gzip or not at all).
fn float_fz(
    zbitpix: i64,
    dims: [usize; 3],
    tile: Option<[usize; 3]>,
    algo: Algo,
    samples: &[f32],
) -> Fz {
    let mut fz = Fz::new(zbitpix, &axes(dims), algo.name());
    set_tile(&mut fz, tile, dims);
    fz.extra.push(str_card("ZQUANTIZ", "NONE"));
    for rect in tiles_of(dims, tile_or_row(dims, tile)) {
        let be: Vec<u8> = extract(samples, dims, &rect)
            .iter()
            .flat_map(|&v| {
                if zbitpix == -32 {
                    v.to_be_bytes().to_vec()
                } else {
                    f64::from(v).to_be_bytes().to_vec()
                }
            })
            .collect();
        fz.tiles.push(TileData {
            comp: algo.compress_bytes(&be, (zbitpix.unsigned_abs() / 8) as usize),
            ..TileData::default()
        });
    }
    fz
}

struct Quant {
    mode: Dither,
    dither0: i64,
    /// Per-tile scale columns; otherwise ZSCALE/ZZERO keywords.
    columns: bool,
    scale: f64,
}

/// A floating-point image stored as dithered scaled integers.
fn quantised_fz(
    dims: [usize; 3],
    tile: Option<[usize; 3]>,
    algo: Algo,
    q: &Quant,
    samples: &[f32],
) -> Fz {
    let mut fz = Fz::new(-32, &axes(dims), algo.name());
    set_tile(&mut fz, tile, dims);
    fz.extra = algo.params();
    fz.extra.push(str_card(
        "ZQUANTIZ",
        match q.mode {
            Dither::None => "NO_DITHER",
            Dither::One => "SUBTRACTIVE_DITHER_1",
            Dither::Two => "SUBTRACTIVE_DITHER_2",
        },
    ));
    if q.mode != Dither::None {
        fz.extra.push(int_card("ZDITHER0", q.dither0));
    }
    fz.scale_columns = q.columns;
    if !q.columns {
        fz.extra.push(float_card("ZSCALE", q.scale));
        fz.extra.push(float_card("ZZERO", -20.0));
        fz.extra.push(int_card("ZBLANK", i64::from(NULL_VALUE)));
    }
    for (index, rect) in tiles_of(dims, tile_or_row(dims, tile))
        .into_iter()
        .enumerate()
    {
        let values = extract(samples, dims, &rect);
        let zero = if q.columns {
            values
                .iter()
                .copied()
                .filter(|v| !v.is_nan())
                .fold(f32::MAX, f32::min) as f64
        } else {
            -20.0
        };
        let ints = quantise(&values, q.scale, zero, q.mode, index, q.dither0);
        let be: Vec<u8> = ints.iter().flat_map(|v| v.to_be_bytes()).collect();
        let comp = match algo {
            Algo::Rice { block, bytepix } => rice_encode(&ints, block, bytepix),
            other => other.compress_bytes(&be, 4),
        };
        fz.tiles.push(TileData {
            comp,
            scale: q.scale,
            zero,
            blank: NULL_VALUE,
            ..TileData::default()
        });
    }
    fz
}

fn open_fz(bytes: &[u8]) -> (TempDir, Document) {
    let dir = TempDir::new();
    let path = dir.write("t.fits.fz", bytes);
    let doc = open(&path).expect("open");
    (dir, doc)
}

/// Opens a compressed file (image in HDU 1) and reads its first image.
fn read_fz(bytes: &[u8]) -> Image {
    let (_dir, doc) = open_fz(bytes);
    assert_eq!(doc.hdus.len(), 2);
    assert_eq!(doc.hdus[1].kind, HduKind::Image, "the table is an image");
    read_image(&doc, 1, None).expect("read_image")
}

fn read_plain(bitpix: i64, dims: [usize; 3], extra: &[Vec<u8>], data: &[u8]) -> Image {
    let dir = TempDir::new();
    let path = dir.write("p.fits", &primary(bitpix, &axes(dims), extra, data));
    let doc = open(&path).expect("open plain");
    read_image(&doc, 0, None).expect("read plain")
}

/// The compressed file must decode to exactly what the uncompressed image gives.
fn assert_integer_roundtrip(
    zbitpix: i64,
    dims: [usize; 3],
    tile: Option<[usize; 3]>,
    algo: Algo,
    extra: &[Vec<u8>],
    samples: &[i64],
) {
    let fz = int_fz(zbitpix, dims, tile, algo, extra, samples);
    let got = read_fz(&fz.build());
    let want = read_plain(zbitpix, dims, extra, &be_ints(samples, zbitpix));
    assert_eq!(
        got, want,
        "{algo:?} bitpix {zbitpix} dims {dims:?} tile {tile:?}"
    );
}

fn error_of(bytes: &[u8]) -> Error {
    let dir = TempDir::new();
    let path = dir.write("bad.fits.fz", bytes);
    let doc = match open(&path) {
        Err(e) => return e,
        Ok(doc) => doc,
    };
    match read_image(&doc, 1, None) {
        Err(e) => e,
        Ok(_) => panic!("expected an error, the file read fine"),
    }
}

// ---- integer images: round trip against the uncompressed reference -----------------------------------------------

#[test]
fn rice_round_trips_every_sample_width_and_tile_shape_bit_exactly() {
    let dims = [37, 11, 1];
    for (zbitpix, bytepix, lo, hi) in [
        (8i64, 1usize, 0i64, 255i64),
        (16, 2, -32768, 32767),
        (32, 4, -2_000_000_000, 2_000_000_000),
    ] {
        let samples = gen_ints(dims, lo, hi, (hi - lo) / 200, 7);
        for block in [32, 16] {
            for tile in [
                None,
                Some([8, 4, 1]),
                Some([5, 3, 1]),
                Some([37, 11, 1]),
                Some([100, 100, 1]),
            ] {
                assert_integer_roundtrip(
                    zbitpix,
                    dims,
                    tile,
                    Algo::Rice { block, bytepix },
                    &[],
                    &samples,
                );
            }
        }
    }
}

#[test]
fn rice_handles_flat_and_extreme_blocks() {
    let dims = [64, 6, 1];
    let flat = vec![1234i64; 64 * 6];
    assert_integer_roundtrip(
        16,
        dims,
        None,
        Algo::Rice {
            block: 32,
            bytepix: 2,
        },
        &[],
        &flat,
    );
    // Alternating extremes force the direct-coded (high entropy) blocks.
    for (zbitpix, bytepix, lo, hi) in [
        (8i64, 1usize, 0i64, 255i64),
        (16, 2, -32768, 32767),
        (32, 4, i64::from(i32::MIN), i64::from(i32::MAX)),
    ] {
        let extremes: Vec<i64> = (0..64 * 6)
            .map(|i| if i % 3 == 0 { lo } else { hi })
            .collect();
        assert_integer_roundtrip(
            zbitpix,
            dims,
            None,
            Algo::Rice { block: 32, bytepix },
            &[],
            &extremes,
        );
    }
    // Full-range noise.
    let mut rng = Rng(99);
    let noise: Vec<i64> = (0..64 * 6)
        .map(|_| i64::from(rng.next() as u32 as i32))
        .collect();
    assert_integer_roundtrip(
        32,
        dims,
        None,
        Algo::Rice {
            block: 32,
            bytepix: 4,
        },
        &[],
        &noise,
    );
}

#[test]
fn gzip_and_nocompress_round_trip_every_integer_type() {
    let dims = [29, 13, 1];
    for (zbitpix, lo, hi) in [
        (8i64, 0i64, 255i64),
        (16, -32768, 32767),
        (32, i64::from(i32::MIN), i64::from(i32::MAX)),
        (64, -4_000_000_000_000, 4_000_000_000_000),
    ] {
        let samples = gen_ints(dims, lo, hi, (hi - lo) / 100, 3);
        for algo in [Algo::Gzip1, Algo::Gzip2, Algo::NoCompress] {
            for tile in [None, Some([10, 5, 1]), Some([29, 13, 1])] {
                assert_integer_roundtrip(zbitpix, dims, tile, algo, &[], &samples);
            }
        }
    }
}

#[test]
fn unsigned_16_bit_camera_data_reads_back_as_adu() {
    let dims = [32, 8, 1];
    // Stored as signed values, BZERO 32768 turns them into 0..65535.
    let samples = gen_ints(dims, -32768, 32767, 500, 21);
    let extra = [int_card("BZERO", 32768), int_card("BSCALE", 1)];
    for algo in [
        Algo::Rice {
            block: 32,
            bytepix: 2,
        },
        Algo::Gzip2,
    ] {
        let fz = int_fz(16, dims, None, algo, &extra, &samples);
        let img = read_fz(&fz.build());
        assert_eq!(img.raw.kind, SampleKind::U16);
        assert_eq!(img.raw.bzero, 0.0);
        // File row 0 is the bottom row: displayed row 0 is the last stored row.
        let last_row = &samples[7 * 32..8 * 32];
        let shown: Vec<f32> = last_row.iter().map(|&v| (v + 32768) as f32).collect();
        assert_eq!(img.planes[0][..32], shown[..], "{algo:?}");
        assert!(img.planes[0].iter().all(|&v| (0.0..=65535.0).contains(&v)));
    }
}

#[test]
fn colour_cubes_decode_all_planes_or_one_and_tiles_may_span_planes() {
    let dims = [9, 7, 3];
    let samples = gen_ints(dims, 0, 65535, 300, 5);
    let extra = [int_card("BZERO", 0)];
    for tile in [None, Some([9, 7, 3]), Some([4, 3, 2]), Some([9, 7, 1])] {
        assert_integer_roundtrip(
            16,
            dims,
            tile,
            Algo::Rice {
                block: 32,
                bytepix: 2,
            },
            &extra,
            &samples.iter().map(|&v| v - 32768).collect::<Vec<_>>(),
        );
    }
    // A single plane of the cube.
    let fz = int_fz(32, dims, Some([4, 3, 2]), Algo::Gzip1, &[], &samples);
    let (_dir, doc) = open_fz(&fz.build());
    let info = doc.hdus[1].info.as_ref().unwrap();
    assert_eq!((info.width, info.height, info.depth), (9, 7, 3));
    let all = read_image(&doc, 1, None).unwrap();
    assert_eq!(all.planes.len(), 3);
    for (p, expected) in all.planes.iter().enumerate() {
        let one = read_image(&doc, 1, Some(p)).unwrap();
        assert_eq!(one.planes.len(), 1);
        assert_eq!(&one.planes[0], expected, "plane {p}");
    }
    assert!(matches!(
        read_image(&doc, 1, Some(3)),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn row_order_and_bayer_pattern_follow_the_plain_reader() {
    let dims = [16, 6, 1];
    let samples = gen_ints(dims, 0, 4000, 30, 4);
    for extra in [
        vec![str_card("BAYERPAT", "RGGB")],
        vec![str_card("BAYERPAT", "GRBG"), int_card("XBAYROFF", 1)],
        vec![str_card("ROWORDER", "TOP-DOWN")],
    ] {
        assert_integer_roundtrip(16, dims, Some([5, 4, 1]), Algo::Gzip1, &extra, &samples);
    }
    let fz = int_fz(
        16,
        dims,
        None,
        Algo::Gzip1,
        &[str_card("BAYERPAT", "RGGB")],
        &samples,
    );
    assert!(read_fz(&fz.build()).cfa.is_some());
}

#[test]
fn descriptors_with_64_bit_counts_work() {
    let dims = [20, 5, 1];
    let samples = gen_ints(dims, -1000, 1000, 20, 8);
    let mut fz = int_fz(
        16,
        dims,
        None,
        Algo::Rice {
            block: 32,
            bytepix: 2,
        },
        &[],
        &samples,
    );
    fz.wide = true;
    let got = read_fz(&fz.build());
    assert_eq!(got, read_plain(16, dims, &[], &be_ints(&samples, 16)));
}

#[test]
fn tiles_without_compressed_data_use_the_fallback_columns() {
    let dims = [12, 3, 1];
    let samples = gen_ints(dims, -500, 500, 10, 12);
    let mut fz = int_fz(16, dims, None, Algo::Gzip1, &[], &samples);
    fz.gzip_column = true;
    fz.raw_column = true;
    // Row 0 keeps its COMPRESSED_DATA, row 1 uses gzip data, row 2 raw data.
    let rows = tiles_of(dims, [12, 1, 1]);
    let be = |i: usize| be_ints(&extract(&samples, dims, &rows[i]), 16);
    fz.tiles[1].gzip = Some(gzip(&be(1)));
    fz.tiles[1].comp.clear();
    fz.tiles[2].raw = Some(be(2));
    fz.tiles[2].comp.clear();
    let got = read_fz(&fz.build());
    assert_eq!(got, read_plain(16, dims, &[], &be_ints(&samples, 16)));
}

// ---- floating-point images ---------------------------------------------------------------------------------------

#[test]
fn lossless_float_images_keep_every_bit_including_nan() {
    let dims = [21, 9, 1];
    let mut samples = gen_floats(dims, 2);
    samples[5] = f32::NAN;
    samples[100] = f32::INFINITY;
    for (zbitpix, algo) in [
        (-32i64, Algo::Gzip1),
        (-32, Algo::Gzip2),
        (-32, Algo::NoCompress),
        (-64, Algo::Gzip1),
        (-64, Algo::Gzip2),
    ] {
        let img = read_fz(&float_fz(zbitpix, dims, Some([7, 4, 1]), algo, &samples).build());
        assert_eq!(
            img.raw.kind,
            if zbitpix == -32 {
                SampleKind::F32
            } else {
                SampleKind::F64
            }
        );
        let want: Vec<f32> = {
            let rows = samples.chunks(21).collect::<Vec<_>>();
            rows.iter().rev().flat_map(|r| r.iter().copied()).collect()
        };
        for (i, (g, w)) in img.planes[0].iter().zip(&want).enumerate() {
            assert_eq!(g.to_bits(), w.to_bits(), "{algo:?} {zbitpix} pixel {i}");
        }
    }
}

/// Expected displayed pixels: file rows reversed.
fn displayed(samples: &[f32], width: usize) -> Vec<f32> {
    samples
        .chunks(width)
        .rev()
        .flat_map(|r| r.iter().copied())
        .collect()
}

fn assert_quantised_within(img: &Image, samples: &[f32], width: usize, tolerance: f32, what: &str) {
    let want = displayed(samples, width);
    assert_eq!(img.planes[0].len(), want.len());
    for (i, (g, w)) in img.planes[0].iter().zip(&want).enumerate() {
        if w.is_nan() {
            assert!(g.is_nan(), "{what}: pixel {i} should be NaN, is {g}");
        } else {
            assert!(
                (g - w).abs() <= tolerance,
                "{what}: pixel {i}: {g} vs {w} (tolerance {tolerance})"
            );
        }
    }
}

#[test]
fn quantised_floats_come_back_within_half_a_quantisation_step() {
    let dims = [40, 13, 1];
    let scale = 0.25;
    let mut samples = gen_floats(dims, 6);
    samples[9] = f32::NAN;
    samples[300] = 0.0;
    for mode in [Dither::None, Dither::One, Dither::Two] {
        for algo in [
            Algo::Rice {
                block: 32,
                bytepix: 4,
            },
            Algo::Gzip1,
            Algo::Gzip2,
            Algo::NoCompress,
        ] {
            for (tile, columns) in [
                (None, true),
                (Some([16, 5, 1]), true),
                (Some([40, 13, 1]), false),
            ] {
                let q = Quant {
                    mode,
                    dither0: 3,
                    columns,
                    scale,
                };
                let fz = quantised_fz(dims, tile, algo, &q, &samples);
                let img = read_fz(&fz.build());
                assert_eq!(img.raw.kind, SampleKind::F32);
                assert_quantised_within(
                    &img,
                    &samples,
                    40,
                    scale as f32 * 0.5 + 1e-3,
                    &format!("{algo:?} {tile:?} columns {columns}"),
                );
            }
        }
    }
}

#[test]
fn dither_sequence_depends_on_tile_number_and_zdither0() {
    // Many small tiles: a wrong start of the random sequence changes the result by up to a whole step.
    let dims = [24, 30, 1];
    let samples = gen_floats(dims, 10);
    for dither0 in [1, 2, 9999, 10000] {
        let q = Quant {
            mode: Dither::One,
            dither0,
            columns: true,
            scale: 0.5,
        };
        let fz = quantised_fz(
            dims,
            Some([6, 5, 1]),
            Algo::Rice {
                block: 32,
                bytepix: 4,
            },
            &q,
            &samples,
        );
        let img = read_fz(&fz.build());
        assert_quantised_within(
            &img,
            &samples,
            24,
            0.25 + 1e-3,
            &format!("ZDITHER0 {dither0}"),
        );
    }
}

#[test]
fn dither_sequence_wraps_around_the_table_inside_a_large_tile() {
    // 12000 pixels in one tile run past the end of the 10000-value table (also with the start near its end).
    let dims = [120, 100, 1];
    let samples = gen_floats(dims, 11);
    for dither0 in [1, 9990] {
        let q = Quant {
            mode: Dither::One,
            dither0,
            columns: true,
            scale: 0.5,
        };
        let fz = quantised_fz(dims, Some([120, 100, 1]), Algo::Gzip1, &q, &samples);
        let img = read_fz(&fz.build());
        assert_quantised_within(&img, &samples, 120, 0.25 + 1e-3, &format!("wrap {dither0}"));
    }
}

#[test]
fn subtractive_dither_2_keeps_zero_pixels_exactly_zero() {
    let dims = [30, 4, 1];
    let mut samples = gen_floats(dims, 13);
    for i in (0..samples.len()).step_by(7) {
        samples[i] = 0.0;
    }
    let q = Quant {
        mode: Dither::Two,
        dither0: 5,
        columns: true,
        scale: 0.3,
    };
    let img = read_fz(&quantised_fz(dims, None, Algo::Gzip1, &q, &samples).build());
    let want = displayed(&samples, 30);
    for (i, (g, w)) in img.planes[0].iter().zip(&want).enumerate() {
        if *w == 0.0 {
            assert_eq!(g.to_bits(), 0f32.to_bits(), "pixel {i} must stay exactly 0");
        }
    }
}

#[test]
fn bzero_and_bscale_of_a_quantised_image_apply_to_the_result() {
    let dims = [10, 4, 1];
    let samples = gen_floats(dims, 14);
    let q = Quant {
        mode: Dither::None,
        dither0: 1,
        columns: true,
        scale: 0.1,
    };
    let mut fz = quantised_fz(dims, None, Algo::Gzip1, &q, &samples);
    fz.extra.push(float_card("BZERO", 100.0));
    fz.extra.push(float_card("BSCALE", 2.0));
    let img = read_fz(&fz.build());
    let want: Vec<f32> = displayed(&samples, 10)
        .iter()
        .map(|v| 100.0 + 2.0 * v)
        .collect();
    for (g, w) in img.planes[0].iter().zip(&want) {
        assert!((g - w).abs() <= 0.1 + 1e-3, "{g} vs {w}");
    }
}

// ---- header ------------------------------------------------------------------------------------------------------

#[test]
fn the_image_header_is_rebuilt_and_the_compression_cards_form_their_own_group() {
    let dims = [37, 11, 1];
    let samples = gen_ints(dims, -100, 100, 5, 1);
    let extra = [
        str_card("EXTNAME", "SCI"),
        float_card("EXPTIME", 300.5),
        int_card("BZERO", 32768),
        raw_card("HISTORY made by a test"),
    ];
    let fz = int_fz(
        16,
        dims,
        Some([37, 4, 1]),
        Algo::Rice {
            block: 32,
            bytepix: 2,
        },
        &extra,
        &samples,
    );
    let (_dir, doc) = open_fz(&fz.build());
    assert_eq!(doc.hdus[0].kind, HduKind::Empty);
    let hdu = &doc.hdus[1];
    assert_eq!(hdu.kind, HduKind::Image);
    assert_eq!(hdu.name, "SCI");
    let info = hdu.info.as_ref().unwrap();
    assert_eq!((info.width, info.height, info.depth), (37, 11, 1));
    assert_eq!(info.sample, SampleKind::U16);
    assert_eq!(info.compression.as_deref(), Some("RICE_1"));

    let image: Vec<_> = hdu
        .header
        .iter()
        .take_while(|c| c.source == CardSource::Fits)
        .collect();
    let keys: Vec<&str> = image.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "XTENSION", "BITPIX", "NAXIS", "NAXIS1", "NAXIS2", "PCOUNT", "GCOUNT", "EXTNAME",
            "EXPTIME", "BZERO", "HISTORY"
        ]
    );
    assert_eq!(image[0].value, Value::Text("IMAGE".into()));
    assert_eq!(image[1].value, Value::Int(16));
    assert_eq!(image[2].value, Value::Int(2));
    assert_eq!(image[3].value, Value::Int(37));
    assert_eq!(image[4].value, Value::Int(11));
    assert_eq!(image[5].value, Value::Int(0));
    assert_eq!(image[6].value, Value::Int(1));
    assert_eq!(image[8].value, Value::Float(300.5));

    // Everything after the image cards is the compression group; nothing of it is mixed into the image cards.
    let rest = &hdu.header[image.len()..];
    assert!(!rest.is_empty());
    assert!(rest.iter().all(|c| c.source == CardSource::FitsCompression));
    let group: Vec<&str> = rest.iter().map(|c| c.key.as_str()).collect();
    for key in [
        "TFIELDS", "TTYPE1", "TFORM1", "ZIMAGE", "ZCMPTYPE", "ZBITPIX", "ZNAXIS", "ZNAXIS1",
        "ZNAXIS2", "ZTILE1", "ZTILE2", "ZNAME1", "ZVAL1", "ZNAME2", "ZVAL2",
    ] {
        assert!(group.contains(&key), "{key} missing from {group:?}");
    }
    let cmp = rest.iter().find(|c| c.key == "ZCMPTYPE").unwrap();
    assert_eq!(cmp.value, Value::Text("RICE_1".into()));
    assert!(
        hdu.header
            .iter()
            .filter(|c| c.source == CardSource::Fits)
            .all(|c| !c.key.starts_with('Z') && !c.key.starts_with("TFORM"))
    );
}

#[test]
fn a_compressed_primary_image_gets_simple_instead_of_xtension() {
    let dims = [8, 2, 1];
    let samples = gen_ints(dims, 0, 100, 3, 1);
    let fz = int_fz(
        16,
        dims,
        None,
        Algo::Gzip1,
        &[bool_card("ZSIMPLE", true), bool_card("ZEXTEND", true)],
        &samples,
    );
    let (_dir, doc) = open_fz(&fz.build());
    let h = &doc.hdus[1].header;
    assert_eq!(h[0].key, "SIMPLE");
    assert_eq!(h[0].value, Value::Bool(true));
    assert!(h.iter().take(8).all(|c| c.key != "PCOUNT"));
    assert!(h.iter().any(|c| c.key == "EXTEND"));
}

#[test]
fn ordinary_tables_stay_tables() {
    let bytes = concat(&[
        primary(8, &[], &[], &[]),
        table_ext("BINTABLE", 16, 4, &[int_card("TFIELDS", 0)]),
    ]);
    let dir = TempDir::new();
    let doc = open(&dir.write("t.fits", &bytes)).unwrap();
    assert_eq!(doc.hdus[1].kind, HduKind::Table { rows: 4 });
    assert!(doc.hdus[1].info.is_none());
}

#[test]
fn the_fz_extension_is_supported() {
    assert!(supported_extension(Path::new("a/b/m31.fits.fz")));
    assert!(supported_extension(Path::new("m31.FZ")));
}

// ---- unsupported algorithms --------------------------------------------------------------------------------------

#[test]
fn hcompress_and_plio_are_reported_by_name_without_crashing() {
    let dims = [8, 4, 1];
    for name in ["HCOMPRESS_1", "PLIO_1"] {
        let mut fz = Fz::new(16, &axes(dims), name);
        fz.tiles = (0..4)
            .map(|_| TileData {
                comp: vec![1, 2, 3, 4],
                ..TileData::default()
            })
            .collect();
        let (_dir, doc) = open_fz(&fz.build());
        // Opening works and shows the header.
        assert_eq!(doc.hdus[1].kind, HduKind::Image);
        assert_eq!(
            doc.hdus[1].info.as_ref().unwrap().compression.as_deref(),
            Some(name)
        );
        match read_image(&doc, 1, None) {
            Err(Error::Unsupported(m)) => assert_eq!(
                m,
                format!(
                    "This FITS file uses {name} compression, which Siderea Show cannot read yet."
                )
            ),
            other => panic!("expected Unsupported for {name}, got {other:?}"),
        }
    }
}

#[test]
fn an_unknown_quantisation_method_is_unsupported() {
    let dims = [8, 2, 1];
    let q = Quant {
        mode: Dither::One,
        dither0: 1,
        columns: true,
        scale: 1.0,
    };
    let mut fz = quantised_fz(dims, None, Algo::Gzip1, &q, &gen_floats(dims, 1));
    fz.extra.retain(|c| !c.starts_with(b"ZQUANTIZ"));
    fz.extra.push(str_card("ZQUANTIZ", "SOMETHING_NEW"));
    let (_dir, doc) = open_fz(&fz.build());
    assert!(matches!(
        read_image(&doc, 1, None),
        Err(Error::Unsupported(m)) if m.contains("SOMETHING_NEW")
    ));
}

// ---- corrupt and hostile files -----------------------------------------------------------------------------------

fn rice_fz() -> Fz {
    let dims = [32, 6, 1];
    let samples = gen_ints(dims, 0, 3000, 40, 17);
    int_fz(
        16,
        dims,
        None,
        Algo::Rice {
            block: 32,
            bytepix: 2,
        },
        &[],
        &samples,
    )
}

fn malformed_message(bytes: &[u8]) -> String {
    match error_of(bytes) {
        Error::Malformed(m) => m,
        other => panic!("expected Malformed, got {other:?}"),
    }
}

#[test]
fn a_descriptor_pointing_outside_the_heap_is_an_error() {
    for (count, offset) in [
        (10, 1_000_000),
        (i64::from(i32::MAX), 0),
        (4, i64::from(i32::MAX)),
    ] {
        let mut fz = rice_fz();
        fz.corrupt = vec![(2, count, offset)];
        let m = malformed_message(&fz.build());
        assert!(
            m.contains("outside the heap") && m.contains("tile 3"),
            "{m}"
        );
    }
    // 64-bit descriptors reach further.
    let mut fz = rice_fz();
    fz.wide = true;
    fz.corrupt = vec![(0, i64::MAX / 2, 8)];
    assert!(malformed_message(&fz.build()).contains("outside the heap"));
    let mut fz = rice_fz();
    fz.wide = true;
    fz.corrupt = vec![(0, 5, i64::MAX)];
    assert!(malformed_message(&fz.build()).contains("outside the heap"));
}

#[test]
fn a_negative_descriptor_is_an_error_not_a_panic() {
    for (count, offset) in [(-5, 0), (5, -1), (-1, -1)] {
        let mut fz = rice_fz();
        fz.corrupt = vec![(1, count, offset)];
        assert!(matches!(error_of(&fz.build()), Error::Malformed(_)));
    }
}

#[test]
fn rice_data_that_ends_early_is_an_error() {
    let mut fz = rice_fz();
    let cut = fz.tiles[3].comp.len() / 2;
    fz.tiles[3].comp.truncate(cut);
    let m = malformed_message(&fz.build());
    assert!(m.contains("tile 4") && m.contains("Rice"), "{m}");
}

#[test]
fn corrupt_or_wrongly_sized_gzip_data_is_an_error() {
    let dims = [16, 4, 1];
    let samples = gen_ints(dims, 0, 100, 3, 3);
    let mut fz = int_fz(16, dims, None, Algo::Gzip1, &[], &samples);
    fz.tiles[1].comp[12] ^= 0xff;
    let m = malformed_message(&fz.build());
    assert!(m.contains("tile 2") && m.contains("gzip"), "{m}");

    let mut fz = int_fz(16, dims, None, Algo::Gzip1, &[], &samples);
    fz.tiles[0].comp = gzip(&[0u8; 10]);
    assert!(malformed_message(&fz.build()).contains("wrong size"));

    let mut fz = int_fz(16, dims, None, Algo::NoCompress, &[], &samples);
    fz.tiles[0].comp.pop();
    assert!(malformed_message(&fz.build()).contains("wrong size"));
}

#[test]
fn inconsistent_table_geometry_is_rejected_when_opening() {
    // More tiles than table rows.
    let mut fz = rice_fz();
    fz.tiles.truncate(3);
    let dir = TempDir::new();
    let path = dir.write("a.fz", &fz.build());
    assert!(matches!(open(&path), Err(Error::Malformed(m)) if m.contains("needs 6 tiles")));

    // No COMPRESSED_DATA column.
    let mut fz = rice_fz();
    fz.no_data_column = true;
    let path = dir.write("b.fz", &fz.build());
    assert!(matches!(open(&path), Err(Error::Malformed(m)) if m.contains("COMPRESSED_DATA")));

    // The heap starts beyond the data.
    let mut fz = rice_fz();
    fz.late_cards = vec![int_card("THEAP", 100_000_000)];
    let path = dir.write("c.fz", &fz.build());
    assert!(matches!(open(&path), Err(Error::Malformed(m)) if m.contains("heap")));

    // Rice parameters out of range.
    for (block, bytepix) in [(0, 2), (32, 3), (1 << 30, 2)] {
        let mut fz = rice_fz();
        fz.extra = Algo::Rice { block, bytepix }.params();
        let path = dir.write("d.fz", &fz.build());
        assert!(
            matches!(open(&path), Err(Error::Malformed(m)) if m.contains("Rice parameters")),
            "block {block} bytepix {bytepix}"
        );
    }
}

#[test]
fn a_header_that_declares_a_huge_image_is_rejected_before_allocating() {
    for dims in [
        vec![2_000_000_000, 2_000_000_000],
        vec![i32::MAX as usize, i32::MAX as usize, 999],
        vec![4_000_000_000, 3],
    ] {
        let mut fz = Fz::new(-32, &dims, "GZIP_1");
        fz.tile = Some(vec![dims[0], dims[1]]);
        fz.tiles = vec![TileData {
            comp: vec![0; 16],
            ..TileData::default()
        }];
        let dir = TempDir::new();
        let path = dir.write("huge.fz", &fz.build());
        assert!(
            matches!(open(&path), Err(Error::Malformed(m)) if m.contains("impossible image size")),
            "{dims:?}"
        );
    }
}

#[test]
fn a_cut_off_file_is_an_error() {
    let bytes = rice_fz().build();
    let dir = TempDir::new();
    for len in [bytes.len() - 2880, 2880 * 2 + 100, 3000] {
        let path = dir.write("cut.fz", &bytes[..len]);
        assert!(matches!(open(&path), Err(Error::Malformed(_))), "len {len}");
    }
}

#[test]
fn flipping_bytes_never_panics() {
    let dims = [32, 6, 1];
    let samples = gen_ints(dims, 0, 3000, 40, 17);
    let q = Quant {
        mode: Dither::Two,
        dither0: 7,
        columns: true,
        scale: 0.5,
    };
    let files = [
        rice_fz().build(),
        int_fz(16, dims, Some([10, 4, 1]), Algo::Gzip2, &[], &samples).build(),
        quantised_fz(
            dims,
            Some([10, 4, 1]),
            Algo::Rice {
                block: 16,
                bytepix: 4,
            },
            &q,
            &gen_floats(dims, 1),
        )
        .build(),
    ];
    let dir = TempDir::new();
    for (n, original) in files.iter().enumerate() {
        let path = dir.path().join(format!("fuzz{n}.fz"));
        for pos in (0..original.len()).step_by(7) {
            for pattern in [0xffu8, 0x80, 0x01] {
                let mut bytes = original.clone();
                bytes[pos] ^= pattern;
                std::fs::write(&path, &bytes).unwrap();
                if let Ok(doc) = open(&path) {
                    for hdu in 0..doc.hdus.len() {
                        let _ = read_image(&doc, hdu, None);
                    }
                }
            }
        }
    }
}

// ---- cross-check with cfitsio's fpack / funpack (skipped when not installed) --------------------------------------

fn tool_available(name: &str) -> bool {
    Command::new(name)
        .arg("-V")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run(tool: &str, args: &[&str]) {
    let out = Command::new(tool).args(args).output().expect("run tool");
    assert!(
        out.status.success(),
        "{tool} {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Compresses `plain` with fpack and expands it again with funpack; returns (our read of the .fz, our read of the
/// funpack result). Both must be identical.
fn through_cfitsio(dir: &TempDir, plain: &[u8], flags: &[&str]) -> (Image, Image) {
    let input = dir.write("in.fits", plain);
    let fz = dir.path().join("in.fits.fz");
    let back = dir.path().join("back.fits");
    let _ = std::fs::remove_file(&fz);
    let _ = std::fs::remove_file(&back);
    let mut args: Vec<&str> = flags.to_vec();
    let fz_s = fz.to_str().unwrap().to_string();
    args.extend(["-O", &fz_s, input.to_str().unwrap()]);
    run("fpack", &args);
    run(
        "funpack",
        &["-O", back.to_str().unwrap(), fz.to_str().unwrap()],
    );
    let doc = open(&fz).expect("open fz");
    let hdu = doc
        .hdus
        .iter()
        .position(|h| h.kind == HduKind::Image)
        .expect("an image HDU");
    let ours = read_image(&doc, hdu, None).expect("read fz");
    let doc_back = open(&back).expect("open funpack output");
    let reference = read_image(&doc_back, 0, None).expect("read funpack output");
    (ours, reference)
}

#[test]
fn files_made_by_fpack_read_like_what_funpack_makes_of_them() {
    if !tool_available("fpack") || !tool_available("funpack") {
        eprintln!("skipped: fpack/funpack are not installed");
        return;
    }
    let dir = TempDir::new();
    let dims = [157, 61, 1];
    let ints16 = gen_ints(dims, -32768, 32767, 900, 31);
    let u16_file = primary(
        16,
        &axes(dims),
        &[int_card("BZERO", 32768), int_card("BSCALE", 1)],
        &be_ints(&ints16, 16),
    );
    for flags in [
        &["-r"][..],
        &["-g"],
        &["-g2"],
        &["-r", "-t", "50,7"],
        &["-g2", "-t", "157,61"],
        &["-w"],
        &["-d"],
    ] {
        let (ours, reference) = through_cfitsio(&dir, &u16_file, flags);
        assert_eq!(ours.raw.kind, SampleKind::U16, "{flags:?}");
        assert_eq!(ours.planes, reference.planes, "u16 {flags:?}");
    }

    let ints32 = gen_ints(dims, -1_000_000_000, 1_000_000_000, 70_000, 32);
    let i32_file = primary(32, &axes(dims), &[], &be_ints(&ints32, 32));
    let u8_file = primary(
        8,
        &axes(dims),
        &[],
        &be_ints(&gen_ints(dims, 0, 255, 8, 33), 8),
    );
    for flags in [&["-r"][..], &["-g"], &["-g2", "-t", "40,9"]] {
        let (ours, reference) = through_cfitsio(&dir, &i32_file, flags);
        assert_eq!(ours.planes, reference.planes, "i32 {flags:?}");
        let (ours, reference) = through_cfitsio(&dir, &u8_file, flags);
        assert_eq!(ours.planes, reference.planes, "u8 {flags:?}");
    }

    // RGB cube.
    let cube = [23, 17, 3];
    let rgb = primary(
        16,
        &axes(cube),
        &[],
        &be_ints(&gen_ints(cube, -2000, 2000, 50, 34), 16),
    );
    for flags in [&["-r"][..], &["-g"], &["-r", "-t", "23,5"]] {
        let (ours, reference) = through_cfitsio(&dir, &rgb, flags);
        assert_eq!(ours.planes.len(), 3);
        assert_eq!(ours.planes, reference.planes, "rgb {flags:?}");
    }
}

const QUANTISING_FLAGS: [&[&str]; 11] = [
    &["-q", "4"],
    &["-q", "8", "-t", "157,61"],
    &["-qz", "4"],
    &["-q", "4", "-g2"],
    &["-q", "4", "-g"],
    &["-q", "16", "-t", "20,11"],
    &["-q", "-4"],
    &["-q1234", "4"],
    &["-q0", "4"],
    &["-q", "0", "-g"],
    &["-q", "0", "-g2"],
];

/// -q: dithered with a seed taken from the clock (or given); -qz: dither 2; -q0: no dither; -q 0 -g: lossless.
#[test]
fn quantised_floats_made_by_fpack_match_funpack_exactly() {
    if !tool_available("fpack") || !tool_available("funpack") {
        eprintln!("skipped: fpack/funpack are not installed");
        return;
    }
    let dir = TempDir::new();
    let dims = [157, 61, 1];
    let mut floats = gen_floats(dims, 41);
    floats[400] = 0.0;
    floats[401] = 0.0;
    let file = primary(-32, &axes(dims), &[], &bef32(&floats));
    for flags in QUANTISING_FLAGS {
        let (ours, reference) = through_cfitsio(&dir, &file, flags);
        assert_eq!(ours.planes[0].len(), reference.planes[0].len());
        for (i, (a, b)) in ours.planes[0].iter().zip(&reference.planes[0]).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "{flags:?}: pixel {i}: ours {a} vs funpack {b}"
            );
        }
    }
}

/// funpack of cfitsio 3.47 zeroes whole 2-D tiles that contain NaN, so NaN images are checked against the original.
#[test]
fn nan_pixels_survive_fpack_quantisation() {
    if !tool_available("fpack") || !tool_available("funpack") {
        eprintln!("skipped: fpack/funpack are not installed");
        return;
    }
    let dir = TempDir::new();
    let dims = [157, 61, 1];
    let mut floats = gen_floats(dims, 42);
    for i in [17, 500, 4000, 9000] {
        floats[i] = f32::NAN;
    }
    let file = primary(-32, &axes(dims), &[], &bef32(&floats));
    let want = displayed(&floats, 157);
    for flags in QUANTISING_FLAGS {
        let (ours, _) = through_cfitsio(&dir, &file, flags);
        for (i, (g, w)) in ours.planes[0].iter().zip(&want).enumerate() {
            if w.is_nan() {
                assert!(g.is_nan(), "{flags:?}: pixel {i} should be NaN, is {g}");
            } else {
                assert!((g - w).abs() <= 2.0, "{flags:?}: pixel {i}: {g} vs {w}");
            }
        }
    }
}

#[test]
fn fpack_hcompress_and_plio_are_unsupported() {
    if !tool_available("fpack") {
        eprintln!("skipped: fpack is not installed");
        return;
    }
    let dir = TempDir::new();
    let dims = [64, 32, 1];
    let file = primary(
        16,
        &axes(dims),
        &[],
        &be_ints(&gen_ints(dims, 0, 3000, 20, 51), 16),
    );
    for (flag, name) in [("-h", "HCOMPRESS_1"), ("-p", "PLIO_1")] {
        let input = dir.write("in.fits", &file);
        let fz = dir.path().join("h.fits.fz");
        let _ = std::fs::remove_file(&fz);
        run(
            "fpack",
            &[flag, "-O", fz.to_str().unwrap(), input.to_str().unwrap()],
        );
        let doc = open(&fz).unwrap();
        let hdu = doc
            .hdus
            .iter()
            .position(|h| h.kind == HduKind::Image)
            .unwrap();
        assert_eq!(
            doc.hdus[hdu].info.as_ref().unwrap().compression.as_deref(),
            Some(name)
        );
        assert!(
            matches!(read_image(&doc, hdu, None), Err(Error::Unsupported(m)) if m.contains(name)),
            "{name}"
        );
    }
}

// ---- real samples ------------------------------------------------------------------------------------------------

fn find_fz(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() && depth < 2 {
            find_fz(&p, out, depth + 1);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("fz")) {
            out.push(p);
        }
    }
}

#[test]
fn real_fz_samples_open_and_decode() {
    let Some(folder) = std::env::var_os("SIDEREA_SHOW_SAMPLES") else {
        eprintln!("skipped: SIDEREA_SHOW_SAMPLES is not set");
        return;
    };
    let mut files = Vec::new();
    find_fz(Path::new(&folder), &mut files, 0);
    if files.is_empty() {
        eprintln!("skipped: no .fz files under SIDEREA_SHOW_SAMPLES");
        return;
    }
    for path in files {
        let doc = open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let hdu = doc
            .hdus
            .iter()
            .position(|h| h.kind == HduKind::Image)
            .unwrap_or_else(|| panic!("{}: no image HDU", path.display()));
        let info = doc.hdus[hdu].info.as_ref().unwrap();
        match read_image(&doc, hdu, None) {
            Ok(img) => {
                assert_eq!((img.width, img.height), (info.width, info.height));
                assert!(img.planes[0].iter().any(|v| v.is_finite()));
            }
            Err(Error::Unsupported(m)) => eprintln!("{}: {m}", path.display()),
            Err(e) => panic!("{}: {e}", path.display()),
        }
    }
}

// ---- timing ------------------------------------------------------------------------------------------------------

#[test]
#[ignore = "timing test, run in release mode"]
fn a_26_megapixel_rice_file_made_by_fpack_decodes_quickly() {
    if !tool_available("fpack") {
        eprintln!("skipped: fpack is not installed");
        return;
    }
    let (w, h) = (6248usize, 4176usize);
    let mut rng = Rng(5);
    let samples: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let v = (1000 + (i % w) / 8 + (i / w) / 16) as i64 + rng.noise(40);
            (v as i16).to_be_bytes()
        })
        .collect();
    let dir = TempDir::new();
    let plain = primary(
        16,
        &[w, h],
        &[int_card("BZERO", 32768), int_card("BSCALE", 1)],
        &samples,
    );
    let input = dir.write("big.fits", &plain);
    let fz = dir.path().join("big.fits.fz");
    run(
        "fpack",
        &["-O", fz.to_str().unwrap(), input.to_str().unwrap()],
    );
    let doc = open(&fz).unwrap();
    let start = std::time::Instant::now();
    let img = read_image(&doc, 1, None).unwrap();
    let elapsed = start.elapsed();
    println!(
        "26 MP Rice read: {:?} ({} bytes compressed)",
        elapsed,
        std::fs::metadata(&fz).unwrap().len()
    );
    assert_eq!(img.planes[0].len(), w * h);
    assert!(
        elapsed < std::time::Duration::from_millis(500),
        "26 MP Rice read took {elapsed:?}"
    );
}

// ---- fix round 1 -------------------------------------------------------------------------------------------------

fn open_error(fz: &Fz) -> Error {
    let dir = TempDir::new();
    let path = dir.write("e.fits.fz", &fz.build());
    match open(&path) {
        Err(e) => e,
        Ok(_) => panic!("expected open to fail"),
    }
}

#[test]
fn a_hostile_zdither0_is_rejected_when_opening_instead_of_overflowing() {
    let dims = [8, 3, 1];
    let samples = gen_floats(dims, 3);
    for value in [i64::MIN, i64::MAX, 0, -1, 10_001] {
        let q = Quant {
            mode: Dither::One,
            dither0: 1,
            columns: true,
            scale: 0.5,
        };
        let mut fz = quantised_fz(dims, None, Algo::Gzip1, &q, &samples);
        fz.extra.retain(|c| !c.starts_with(b"ZDITHER0"));
        fz.extra.push(int_card("ZDITHER0", value));
        match open_error(&fz) {
            Error::Malformed(m) => assert!(m.contains("ZDITHER0"), "{value}: {m}"),
            other => panic!("{value}: expected Malformed, got {other:?}"),
        }
    }
    // The legal range ends stay valid.
    for value in [1, 10_000] {
        let q = Quant {
            mode: Dither::One,
            dither0: value,
            columns: true,
            scale: 0.5,
        };
        let fz = quantised_fz(dims, None, Algo::Gzip1, &q, &samples);
        assert_quantised_within(&read_fz(&fz.build()), &samples, 8, 0.25 + 1e-3, "edge");
    }
}

#[test]
fn a_declared_image_above_the_absolute_sample_cap_is_rejected_when_opening() {
    // 2^30 samples behind a 1.1 MB heap pass the compression-ratio check, but not the absolute cap (2^29 samples).
    let mut fz = Fz::new(8, &[32768, 32768], "GZIP_1");
    fz.tile = Some(vec![32768, 32768]);
    fz.tiles = vec![TileData {
        comp: vec![0u8; 1_100_000],
        ..TileData::default()
    }];
    match open_error(&fz) {
        Error::Malformed(m) => assert!(m.contains("too large"), "{m}"),
        other => panic!("expected Malformed, got {other:?}"),
    }
}

#[test]
fn descriptors_longer_than_any_valid_tile_are_rejected_before_reading() {
    let dims = [8, 1, 1];
    let samples = gen_ints(dims, 0, 200, 3, 9);
    for algo in [
        Algo::Rice {
            block: 32,
            bytepix: 2,
        },
        Algo::Gzip1,
        Algo::Gzip2,
        Algo::NoCompress,
    ] {
        let mut fz = int_fz(16, dims, Some([1, 1, 1]), algo, &[], &samples);
        // A big blob in the heap, and the first one-pixel tile claims all of it (as every other tile could).
        fz.tiles[7].comp = vec![0u8; 50_000];
        fz.corrupt = vec![(0, 50_000, 0)];
        let m = malformed_message(&fz.build());
        assert!(
            m.contains("tile 1") && m.contains("larger than"),
            "{algo:?}: {m}"
        );
    }
}

#[test]
fn p_descriptors_are_unsigned_and_q_descriptors_reject_negative_values() {
    // A 32-bit count above 2^31 is a huge unsigned number (outside the heap), not an empty array.
    let mut fz = rice_fz();
    fz.corrupt = vec![(0, i64::from(i32::MIN), 0)];
    let m = malformed_message(&fz.build());
    assert!(m.contains("outside the heap"), "{m}");
    for (count, offset) in [(-5, 0), (5, -1)] {
        let mut fz = rice_fz();
        fz.wide = true;
        fz.corrupt = vec![(1, count, offset)];
        let m = malformed_message(&fz.build());
        assert!(m.contains("negative") && m.contains("tile 2"), "{m}");
    }
}

#[test]
fn quantisation_is_decided_by_zscale_not_by_zquantiz_alone() {
    let dims = [21, 9, 1];
    let samples = gen_floats(dims, 2);
    // Lossless 64-bit floats with a stray ZQUANTIZ = NO_DITHER but no ZSCALE: raw samples.
    let mut fz = float_fz(-64, dims, Some([7, 4, 1]), Algo::Gzip1, &samples);
    fz.extra.retain(|c| !c.starts_with(b"ZQUANTIZ"));
    fz.extra.push(str_card("ZQUANTIZ", "NO_DITHER"));
    let img = read_fz(&fz.build());
    assert_eq!(img.planes[0], displayed(&samples, 21));
    // Rice can only hold integers: a float image without scale information cannot be decoded.
    let ints = gen_ints(dims, 0, 100, 2, 4);
    let fz = int_fz(
        -32,
        dims,
        None,
        Algo::Rice {
            block: 32,
            bytepix: 4,
        },
        &[],
        &ints,
    );
    match open_error(&fz) {
        Error::Malformed(m) => assert!(m.contains("ZSCALE"), "{m}"),
        other => panic!("expected Malformed, got {other:?}"),
    }
}

#[test]
fn rice_compressed_64_bit_integers_are_unsupported() {
    let dims = [8, 2, 1];
    let samples = gen_ints(dims, 0, 100, 2, 4);
    let fz = int_fz(
        64,
        dims,
        None,
        Algo::Rice {
            block: 32,
            bytepix: 4,
        },
        &[],
        &samples,
    );
    let (_dir, doc) = open_fz(&fz.build());
    assert!(matches!(
        read_image(&doc, 1, None),
        Err(Error::Unsupported(m)) if m.contains("64-bit")
    ));
}

#[test]
fn rice_block_sizes_up_to_256_are_accepted_and_larger_ones_are_not() {
    let dims = [40, 3, 1];
    let samples = gen_ints(dims, 0, 500, 3, 4);
    assert_integer_roundtrip(
        16,
        dims,
        None,
        Algo::Rice {
            block: 256,
            bytepix: 2,
        },
        &[],
        &samples,
    );
    let fz = int_fz(
        16,
        dims,
        None,
        Algo::Rice {
            block: 257,
            bytepix: 2,
        },
        &[],
        &samples,
    );
    match open_error(&fz) {
        Error::Malformed(m) => assert!(m.contains("Rice parameters"), "{m}"),
        other => panic!("expected Malformed, got {other:?}"),
    }
}

#[test]
fn image_checksums_replace_the_table_checksums_in_the_image_group() {
    let dims = [8, 2, 1];
    let samples = gen_ints(dims, 0, 100, 3, 1);
    let fz = int_fz(
        16,
        dims,
        None,
        Algo::Gzip1,
        &[
            str_card("CHECKSUM", "TABLESUM"),
            str_card("DATASUM", "TABLEDATA"),
            str_card("ZHECKSUM", "IMAGESUM"),
            str_card("ZDATASUM", "IMAGEDATA"),
        ],
        &samples,
    );
    let (_dir, doc) = open_fz(&fz.build());
    let h = &doc.hdus[1].header;
    let text = |key: &str, source: CardSource| {
        h.iter()
            .find(|c| c.key == key && c.source == source)
            .map(|c| c.value.clone())
    };
    assert_eq!(
        text("CHECKSUM", CardSource::Fits),
        Some(Value::Text("IMAGESUM".into()))
    );
    assert_eq!(
        text("DATASUM", CardSource::Fits),
        Some(Value::Text("IMAGEDATA".into()))
    );
    assert_eq!(
        text("CHECKSUM", CardSource::FitsCompression),
        Some(Value::Text("TABLESUM".into()))
    );
    assert_eq!(
        text("DATASUM", CardSource::FitsCompression),
        Some(Value::Text("TABLEDATA".into()))
    );
    assert!(h.iter().all(|c| c.key != "ZHECKSUM" && c.key != "ZDATASUM"));
}

#[test]
fn the_reported_sample_kind_matches_the_pixels_even_with_a_zero_bscale() {
    // BSCALE 0 is invalid and treated as 1 by the plain reader; the info shown before reading must agree.
    let dims = [8, 2, 1];
    let samples = gen_ints(dims, -32768, 32767, 3, 1);
    let extra = [int_card("BZERO", 32768), int_card("BSCALE", 0)];
    let fz = int_fz(16, dims, None, Algo::Gzip1, &extra, &samples);
    let (_dir, doc) = open_fz(&fz.build());
    let img = read_image(&doc, 1, None).unwrap();
    assert_eq!(doc.hdus[1].info.as_ref().unwrap().sample, img.raw.kind);
    assert_eq!(img.raw.kind, SampleKind::U16);
}

// ---- fixtures made by cfitsio ------------------------------------------------------------------------------------

/// Payloads, scales and dither seeds written by fpack (`fz_encode/cfitsio_fixtures.rs`) must decode to exactly what
/// funpack made of them. These run everywhere, also where fpack is not installed.
#[test]
fn files_compressed_by_cfitsio_decode_to_what_funpack_makes_of_them() {
    use fz_encode::cfitsio_fixtures::{FIXTURES, HEIGHT, WIDTH};
    for f in FIXTURES {
        let mut fz = Fz::new(f.zbitpix, &[WIDTH, HEIGHT], f.cmptype);
        fz.tile = Some(f.tile.to_vec());
        for (name, value) in f.names {
            let n = fz.extra.len() / 2 + 1;
            fz.extra.push(str_card(&format!("ZNAME{n}"), name));
            fz.extra.push(int_card(&format!("ZVAL{n}"), *value));
        }
        if let Some(q) = f.quantiz {
            fz.extra.push(str_card("ZQUANTIZ", q));
        }
        if let Some(d) = f.dither0 {
            fz.extra.push(int_card("ZDITHER0", d));
        }
        if let Some(b) = f.zblank {
            fz.extra.push(int_card("ZBLANK", b));
        }
        if let Some(b) = f.bzero {
            fz.extra.push(int_card("BZERO", b));
            fz.extra.push(int_card("BSCALE", 1));
        }
        fz.scale_columns = f.scale_columns;
        fz.blank_column = false;
        fz.tiles = f
            .tiles
            .iter()
            .map(|t| TileData {
                comp: t.comp.to_vec(),
                scale: t.scale,
                zero: t.zero,
                blank: t.blank,
                ..TileData::default()
            })
            .collect();
        let img = read_fz(&fz.build());
        let rows: Vec<&[i64]> = f.expected.chunks(WIDTH).collect();
        let want: Vec<i64> = rows.iter().rev().flat_map(|r| r.iter().copied()).collect();
        assert_eq!(img.planes[0].len(), want.len(), "{}", f.name);
        for (i, (g, w)) in img.planes[0].iter().zip(&want).enumerate() {
            if f.zbitpix < 0 {
                let w = f32::from_bits(*w as u32);
                assert!(
                    g.to_bits() == w.to_bits() || (g.is_nan() && w.is_nan()),
                    "{}: pixel {i}: {g} vs funpack {w}",
                    f.name
                );
            } else {
                assert_eq!(*g, *w as f32, "{}: pixel {i}", f.name);
            }
        }
    }
}

// ---- fix round 2 -------------------------------------------------------------------------------------------------

#[test]
fn zdither0_is_only_checked_when_the_image_is_dithered() {
    let dims = [8, 3, 1];
    // A placeholder ZDITHER0 = 0 from another writer must not stop lossless or non-dithered files from opening.
    let ints = gen_ints(dims, 0, 100, 3, 2);
    let fz = int_fz(
        16,
        dims,
        None,
        Algo::Gzip1,
        &[int_card("ZDITHER0", 0)],
        &ints,
    );
    assert_eq!(
        read_fz(&fz.build()),
        read_plain(16, dims, &[], &be_ints(&ints, 16))
    );
    let samples = gen_floats(dims, 3);
    let q = Quant {
        mode: Dither::None,
        dither0: 1,
        columns: true,
        scale: 0.5,
    };
    let mut fz = quantised_fz(dims, None, Algo::Gzip1, &q, &samples);
    fz.extra.push(int_card("ZDITHER0", -7));
    assert_quantised_within(&read_fz(&fz.build()), &samples, 8, 0.25 + 1e-3, "no dither");
    let mut fz = float_fz(-32, dims, None, Algo::Gzip1, &samples);
    fz.extra.push(int_card("ZDITHER0", 99_999));
    assert_eq!(read_fz(&fz.build()).planes[0], displayed(&samples, 8));
}
