//! Bilinear debayer of raw colour-camera frames. The rules are documented in `docs/formats.md`.

use rayon::prelude::*;

use crate::alloc::{MAX_SAMPLES, reserved};
use crate::image::{BayerPattern, Image};

/// Why a mosaic is not debayered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DebayerError {
    #[error("The image is not a single-plane mosaic.")]
    NotAMosaic,
    #[error("The image is too large to show in colour.")]
    TooLarge,
    #[error("There is not enough memory to show the image in colour.")]
    OutOfMemory,
}

/// Whether the colour image of a mosaic of `width` x `height` is within the sample limit: three planes of the mosaic's size.
pub fn colour_fits(width: usize, height: usize) -> bool {
    width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(3))
        .is_some_and(|n| n <= MAX_SAMPLES)
}

/// Debayers `img` with the pattern stored in `img.cfa`. `None` when the image has no pattern or is not a single-plane mosaic.
///
/// Hidden from the docs: only tests call it, the app goes through the other paths of this crate.
#[doc(hidden)]
pub fn debayer(img: &Image) -> Option<Result<Image, DebayerError>> {
    let pattern = img.cfa?;
    (img.planes.len() == 1).then(|| debayer_bilinear(img, pattern))
}

/// Bilinear debayer of a single-plane mosaic with `pattern` (relative to displayed row 0 / column 0): the result
/// has three planes R, G, B of the same size, `cfa: None` and the same `raw` and `nonlinear`.
///
/// Fails with [`DebayerError::NotAMosaic`] for an image that is not a single-plane mosaic of matching size (for example RGB
/// already), with [`DebayerError::TooLarge`] when the three planes together would hold more than [`MAX_SAMPLES`] samples (the limit
/// of a decoded image: the colour image is three times the mosaic) and with [`DebayerError::OutOfMemory`] when they cannot be
/// allocated. The caller shows the mosaic then.
///
/// Missing green comes from the four orthogonal neighbours; missing red or blue at a green site from the two
/// neighbours in the row or column, at a blue or red site from the four diagonals. Neighbours beyond the border
/// are mirrored (index -1 becomes 1), which keeps the parity and so the filter colour of the neighbour.
pub fn debayer_bilinear(img: &Image, pattern: BayerPattern) -> Result<Image, DebayerError> {
    let (w, h) = (img.width, img.height);
    if !colour_fits(w, h) {
        return Err(DebayerError::TooLarge);
    }
    let Some(mosaic) = img
        .planes
        .first()
        .filter(|p| img.planes.len() == 1 && w > 0 && h > 0 && w * h == p.len())
    else {
        return Err(DebayerError::NotAMosaic);
    };
    // All three are reserved before any is filled, so a frame that does not fit fails at once, not after gigabytes were written.
    let mut planes = Vec::with_capacity(3);
    for _ in 0..3 {
        planes.push(reserved::<f32>(w * h).map_err(|_| DebayerError::OutOfMemory)?);
    }
    for plane in &mut planes {
        plane.resize(w * h, 0.0);
    }
    let [red, green, blue] = planes.as_mut_slice() else {
        return Err(DebayerError::NotAMosaic);
    };
    red.par_chunks_mut(w)
        .zip(green.par_chunks_mut(w))
        .zip(blue.par_chunks_mut(w))
        .enumerate()
        .for_each(|(y, ((r, g), b))| {
            let row = |y: usize| &mosaic[y * w..(y + 1) * w];
            let (up, cur, down) = (row(mirror(y, -1, h)), row(y), row(mirror(y, 1, h)));
            for x in 0..w {
                let (xl, xr) = (mirror(x, -1, w), mirror(x, 1, w));
                let v = cur[x];
                let colour = site_colour(pattern, x, y);
                let out = if colour == GREEN {
                    // The row neighbours carry one of red and blue, the column neighbours the other.
                    let horizontal = (cur[xl] + cur[xr]) * 0.5;
                    let vertical = (up[x] + down[x]) * 0.5;
                    if site_colour(pattern, x + 1, y) == RED {
                        [horizontal, v, vertical]
                    } else {
                        [vertical, v, horizontal]
                    }
                } else {
                    let green = (cur[xl] + cur[xr] + up[x] + down[x]) * 0.25;
                    let diagonal = (up[xl] + up[xr] + down[xl] + down[xr]) * 0.25;
                    if colour == RED {
                        [v, green, diagonal]
                    } else {
                        [diagonal, green, v]
                    }
                };
                (r[x], g[x], b[x]) = (out[0], out[1], out[2]);
            }
        });
    Ok(Image {
        width: w,
        height: h,
        planes,
        raw: img.raw,
        cfa: None,
        nonlinear: img.nonlinear,
    })
}

const RED: usize = 0;
const GREEN: usize = 1;

/// Plane index (R = 0, G = 1, B = 2) of the filter at (x, y) of a mosaic with `pattern` at its origin.
fn site_colour(pattern: BayerPattern, x: usize, y: usize) -> usize {
    // Row-major 2x2 cell of the pattern.
    let cell: [usize; 4] = match pattern {
        BayerPattern::Rggb => [0, 1, 1, 2],
        BayerPattern::Bggr => [2, 1, 1, 0],
        BayerPattern::Grbg => [1, 0, 2, 1],
        BayerPattern::Gbrg => [1, 2, 0, 1],
    };
    cell[(y & 1) * 2 + (x & 1)]
}

/// The neighbour of `i` at distance `step` (-1 or 1) in `0..n`, mirrored at the border (without repeating the edge
/// sample). A single sample has no neighbour but itself.
fn mirror(i: usize, step: isize, n: usize) -> usize {
    if n < 2 {
        return 0;
    }
    match i.checked_add_signed(step) {
        Some(j) if j < n => j,
        // Off the low edge (-1) goes to 1, off the high edge (n) to n - 2.
        _ if i == 0 => 1,
        _ => n - 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{RawScale, SampleKind};

    const PATTERNS: [(BayerPattern, &str); 4] = [
        (BayerPattern::Rggb, "RGGB"),
        (BayerPattern::Bggr, "BGGR"),
        (BayerPattern::Grbg, "GRBG"),
        (BayerPattern::Gbrg, "GBRG"),
    ];

    /// Plane index (R = 0, G = 1, B = 2) of the filter at (x, y), from the pattern's letters (read left to right,
    /// top to bottom), independent of the implementation's table.
    fn site(letters: &str, x: usize, y: usize) -> usize {
        match letters.as_bytes()[(y % 2) * 2 + x % 2] {
            b'R' => 0,
            b'G' => 1,
            _ => 2,
        }
    }

    fn mono(width: usize, height: usize, pattern: Option<BayerPattern>, data: Vec<f32>) -> Image {
        Image {
            width,
            height,
            planes: vec![data],
            raw: RawScale {
                kind: SampleKind::U16,
                bzero: 0.0,
                bscale: 1.0,
            },
            cfa: pattern,
            nonlinear: false,
        }
    }

    /// A mosaic of a flat colour: each site holds the value of its filter's channel.
    fn flat_mosaic(
        pattern: BayerPattern,
        letters: &str,
        w: usize,
        h: usize,
        rgb: [f32; 3],
    ) -> Image {
        let data = (0..w * h)
            .map(|i| rgb[site(letters, i % w, i / w)])
            .collect();
        mono(w, h, Some(pattern), data)
    }

    #[test]
    fn flat_colour_is_reproduced_exactly_for_every_pattern() {
        let rgb = [0.8, 0.5, 0.2];
        for (pattern, letters) in PATTERNS {
            for (w, h) in [(8, 6), (7, 5)] {
                let out = debayer_ok(&flat_mosaic(pattern, letters, w, h, rgb), pattern);
                assert_eq!(out.planes.len(), 3, "{letters}");
                for (ch, plane) in out.planes.iter().enumerate() {
                    assert_eq!(plane.len(), w * h);
                    for (i, v) in plane.iter().enumerate() {
                        assert_eq!(
                            *v,
                            rgb[ch],
                            "{letters} {w}x{h} channel {ch} at ({}, {})",
                            i % w,
                            i / w
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn linear_ramp_is_interpolated_exactly_in_the_interior() {
        let ramp = |x: usize, y: usize| 0.1 + 0.01 * x as f32 + 0.02 * y as f32;
        let (w, h) = (10, 8);
        for (pattern, _) in PATTERNS {
            let data = (0..w * h).map(|i| ramp(i % w, i / w)).collect();
            let out = debayer_ok(&mono(w, h, Some(pattern), data), pattern);
            assert_eq!(out.planes.len(), 3);
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    for (ch, plane) in out.planes.iter().enumerate() {
                        let got = plane[y * w + x];
                        assert!(
                            (got - ramp(x, y)).abs() < 1e-5,
                            "{pattern:?} channel {ch} at ({x}, {y}): {got} vs {}",
                            ramp(x, y)
                        );
                    }
                }
            }
        }
    }

    /// An offset bug (pattern off by one row and/or column) must not go unnoticed.
    #[test]
    fn a_pattern_shifted_by_one_gives_clearly_wrong_colours() {
        let rgb = [0.8, 0.5, 0.2];
        let (w, h) = (12, 10);
        for (pattern, letters) in PATTERNS {
            let mosaic = flat_mosaic(pattern, letters, w, h, rgb);
            for (dx, dy) in [(1, 0), (0, 1), (1, 1)] {
                let out = debayer_ok(&mosaic, pattern.shift(dx, dy));
                assert_eq!(out.planes.len(), 3);
                let mut err = 0.0;
                for y in 1..h - 1 {
                    for x in 1..w - 1 {
                        for (ch, plane) in out.planes.iter().enumerate() {
                            err += (plane[y * w + x] - rgb[ch]).abs();
                        }
                    }
                }
                let mean = err / (3 * (w - 2) * (h - 2)) as f32;
                assert!(mean > 0.1, "{letters} shifted by ({dx}, {dy}): {mean}");
            }
        }
    }

    #[test]
    fn edge_and_tiny_images_stay_finite_and_keep_their_metadata() {
        for (pattern, _) in PATTERNS {
            for (w, h) in [(1, 1), (1, 5), (5, 1), (2, 2), (3, 3), (2, 7)] {
                let data = (0..w * h).map(|i| (i * 7 % 13) as f32).collect();
                let mut img = mono(w, h, Some(pattern), data);
                img.nonlinear = true;
                let out = debayer_ok(&img, pattern);
                assert_eq!((out.width, out.height), (w, h));
                assert_eq!(out.planes.len(), 3);
                assert_eq!(out.cfa, None);
                assert_eq!(out.raw, img.raw);
                assert!(out.nonlinear);
                assert!(out.planes.iter().flatten().all(|v| v.is_finite()));
            }
        }
    }

    #[test]
    fn debayer_uses_the_pattern_of_the_image() {
        let rgb = [0.8, 0.5, 0.2];
        let img = flat_mosaic(BayerPattern::Gbrg, "GBRG", 6, 6, rgb);
        let out = debayer(&img).expect("pattern present").expect("debayers");
        assert_eq!(out.planes.len(), 3);
        assert_eq!(out.planes[0][3 * 6 + 3], 0.8);
        assert_eq!(out.planes[2][3 * 6 + 3], 0.2);
        let mut without = img.clone();
        without.cfa = None;
        assert!(debayer(&without).is_none());
    }

    #[test]
    fn rgb_input_is_not_a_mosaic_and_is_not_copied() {
        let mut img = mono(2, 1, Some(BayerPattern::Rggb), vec![1.0, 2.0]);
        img.planes = vec![vec![1.0, 2.0], vec![3.0, 4.0], vec![5.0, 6.0]];
        assert!(debayer(&img).is_none());
        assert_eq!(
            debayer_bilinear(&img, BayerPattern::Rggb),
            Err(DebayerError::NotAMosaic)
        );
    }

    /// The colour image is three planes of the mosaic's size, so a mosaic the readers still admit (2^29 samples) would need three
    /// times the limit. It is refused before anything is allocated (the plane here is tiny, only the claimed size is large).
    #[test]
    fn a_mosaic_whose_colour_image_would_exceed_the_sample_limit_is_refused() {
        let side = 1 << 15; // 2^30 samples
        let mut img = mono(side, side, Some(BayerPattern::Rggb), vec![0.0; 4]);
        assert_eq!(
            debayer_bilinear(&img, BayerPattern::Rggb),
            Err(DebayerError::TooLarge)
        );
        // Exactly three planes of the limit is still allowed to start (the plane length then decides).
        let third = MAX_SAMPLES / 3;
        img.width = third;
        img.height = 1;
        assert_eq!(
            debayer_bilinear(&img, BayerPattern::Rggb),
            Err(DebayerError::NotAMosaic)
        );
        img.width = third + 1;
        assert_eq!(
            debayer_bilinear(&img, BayerPattern::Rggb),
            Err(DebayerError::TooLarge)
        );
        // A product that overflows `usize` is refused, not wrapped.
        img.width = usize::MAX;
        img.height = 2;
        assert_eq!(
            debayer_bilinear(&img, BayerPattern::Rggb),
            Err(DebayerError::TooLarge)
        );
    }

    fn debayer_ok(img: &Image, pattern: BayerPattern) -> Image {
        debayer_bilinear(img, pattern).expect("debayers")
    }

    /// 26 MP must take well under 150 ms: `cargo test --release -p show-core -- --ignored debayer`.
    #[test]
    #[ignore = "timing, run in release"]
    fn debayer_of_26_megapixels_takes_under_150_ms() {
        let (w, h) = (6248, 4176);
        let img = mono(
            w,
            h,
            Some(BayerPattern::Gbrg),
            (0..w * h).map(|i| (i % 4096) as f32).collect(),
        );
        // One warm-up run starts the thread pool; the best of three is the figure.
        debayer_ok(&img, BayerPattern::Gbrg);
        let best = (0..3)
            .map(|_| {
                let t = std::time::Instant::now();
                std::hint::black_box(debayer_ok(&img, BayerPattern::Gbrg));
                t.elapsed()
            })
            .min()
            .unwrap_or_default();
        println!("debayer 26 MP: {best:?}");
        assert!(best.as_millis() < 150, "took {best:?}");
    }
}
