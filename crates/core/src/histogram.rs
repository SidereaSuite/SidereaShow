//! Histograms of normalised values: [`HISTOGRAM_BINS`] bins per channel plus luminance.
//!
//! Counts cover every pixel (a parallel pass, no sampling). Non-finite values are skipped. Rules in `docs/stretch.md`.

use rayon::prelude::*;

use crate::image::Image;
use crate::stats::Normaliser;
use crate::stretch::{StretchParams, apply};

/// Number of bins per channel.
pub const HISTOGRAM_BINS: usize = 4096;
/// Pixels per parallel work item.
const CHUNK: usize = 1 << 16;

/// `bins[c]` holds the counts of channel `c`; the last entry is the luminance. A mono image has two entries (the
/// channel and an identical copy as luminance), a colour image four (R, G, B, luminance = mean of R, G, B per pixel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Histogram {
    pub bins: Vec<Vec<u32>>,
}

/// Histogram of the normalised values.
pub fn histogram(image: &Image) -> Histogram {
    histogram_with(image, &Normaliser::new(image))
}

/// [`histogram`] with a [`Normaliser`] the caller already holds, which skips the scan for the display range.
pub fn histogram_with(image: &Image, norm: &Normaliser) -> Histogram {
    build(image, |v, _| norm.norm(v))
}

/// Histogram of the values after the stretch (what the display shows); luminance is the mean of the stretched
/// channels.
///
/// Hidden from the docs: only tests call it, the app goes through the other paths of this crate.
#[doc(hidden)]
pub fn histogram_display(image: &Image, params: &StretchParams) -> Histogram {
    histogram_display_with(image, &Normaliser::new(image), params)
}

/// [`histogram_display`] with a [`Normaliser`] the caller already holds, so a stretch change does not rescan the
/// image for its display range.
pub fn histogram_display_with(
    image: &Image,
    norm: &Normaliser,
    params: &StretchParams,
) -> Histogram {
    build(image, |v, ch| {
        let n = norm.norm(v);
        if n.is_nan() { n } else { apply(n, ch, params) }
    })
}

#[inline]
fn bin_of(x: f32) -> usize {
    ((x * HISTOGRAM_BINS as f32) as usize).min(HISTOGRAM_BINS - 1)
}

/// Bins `map(value, channel)` of every pixel; `map` returns NaN to skip a value.
fn build(image: &Image, map: impl Fn(f32, usize) -> f32 + Sync) -> Histogram {
    let planes = &image.planes;
    let channels = planes.len();
    // The shortest plane bounds the pixel loop, so a malformed image cannot index out of range.
    let len = planes.iter().map(Vec::len).min().unwrap_or(0);
    let colour = channels == 3;
    let entries = if colour { 4 } else { channels + 1 };
    let empty = || vec![vec![0u32; HISTOGRAM_BINS]; entries];

    let mut bins = (0..len.div_ceil(CHUNK))
        .into_par_iter()
        .map(|c| {
            let mut local = empty();
            for i in c * CHUNK..((c + 1) * CHUNK).min(len) {
                let mut sum = 0.0;
                let mut all = true;
                for (ch, plane) in planes.iter().enumerate() {
                    let x = map(plane[i], ch);
                    if x.is_nan() {
                        all = false;
                    } else {
                        local[ch][bin_of(x)] += 1;
                        sum += x;
                    }
                }
                if colour && all {
                    local[3][bin_of(sum / 3.0)] += 1;
                }
            }
            local
        })
        .reduce(empty, |mut a, b| {
            for (x, y) in a.iter_mut().zip(&b) {
                x.iter_mut().zip(y).for_each(|(p, q)| *p += q);
            }
            a
        });
    if !colour && channels > 0 {
        bins[channels] = bins[0].clone();
    }
    Histogram { bins }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{RawScale, SampleKind};
    use crate::stretch::{StretchMode, StretchParams};

    fn image(planes: Vec<Vec<f32>>) -> Image {
        let w = planes[0].len();
        Image {
            width: w,
            height: 1,
            planes,
            raw: RawScale {
                kind: SampleKind::F32,
                bzero: 0.0,
                bscale: 1.0,
            },
            cfa: None,
            nonlinear: false,
        }
    }

    fn total(bins: &[u32]) -> u32 {
        bins.iter().sum()
    }

    #[test]
    fn mono_has_one_channel_plus_a_luminance_copy() {
        let h = histogram(&image(vec![vec![0.0, 0.5, 1.0]]));
        assert_eq!(h.bins.len(), 2);
        assert!(h.bins.iter().all(|b| b.len() == HISTOGRAM_BINS));
        assert_eq!(h.bins[0], h.bins[1]);
        assert_eq!(total(&h.bins[0]), 3);
    }

    #[test]
    fn values_land_in_the_expected_bins() {
        let h = histogram(&image(vec![vec![0.0, 0.5, 1.0, 0.5]]));
        assert_eq!(h.bins[0][0], 1);
        assert_eq!(h.bins[0][2048], 2);
        // The maximum belongs to the last bin, not past it.
        assert_eq!(h.bins[0][HISTOGRAM_BINS - 1], 1);
    }

    #[test]
    fn colour_has_three_channels_plus_luminance_as_the_mean() {
        // One pixel: R = 0, G = 0.5, B = 1 -> luminance 0.5.
        let h = histogram(&image(vec![vec![0.0], vec![0.5], vec![1.0]]));
        assert_eq!(h.bins.len(), 4);
        assert_eq!(h.bins[0][0], 1);
        assert_eq!(h.bins[1][2048], 1);
        assert_eq!(h.bins[2][HISTOGRAM_BINS - 1], 1);
        assert_eq!(h.bins[3][2048], 1);
        assert_eq!(total(&h.bins[3]), 1);
    }

    #[test]
    fn non_finite_values_are_skipped() {
        let h = histogram(&image(vec![vec![f32::NAN, 0.25, f32::INFINITY, 0.75]]));
        assert_eq!(total(&h.bins[0]), 2);
        assert_eq!(h.bins[0][1024], 1);
        assert_eq!(h.bins[0][3072], 1);
    }

    #[test]
    fn a_non_finite_channel_value_leaves_the_pixel_out_of_the_luminance_only() {
        let h = histogram(&image(vec![vec![f32::NAN], vec![0.5], vec![0.5]]));
        assert_eq!(total(&h.bins[0]), 0);
        assert_eq!(total(&h.bins[1]), 1);
        assert_eq!(total(&h.bins[3]), 0);
    }

    #[test]
    fn counts_are_exact_for_a_large_image() {
        let n = 1 << 20;
        let h = histogram(&image(vec![vec![0.25; n]]));
        assert_eq!(h.bins[0][1024], n as u32);
    }

    fn params(mode: StretchMode, mid: f32) -> StretchParams {
        StretchParams {
            mode,
            black: [0.0; 3],
            mid: [mid; 3],
            white: [1.0; 3],
            linked: true,
        }
    }

    #[test]
    fn display_histogram_with_identity_stretch_equals_the_plain_histogram() {
        let img = image(vec![vec![0.1, 0.3, 0.5, 0.7, 0.9]]);
        assert_eq!(
            histogram_display(&img, &params(StretchMode::Linear, 0.5)),
            histogram(&img)
        );
    }

    #[test]
    fn display_histogram_bins_the_stretched_values() {
        // mtf(0.25, 0.25) = (-0.75 * 0.25) / (-0.5 * 0.25 - 0.25) = 0.5 -> bin 2048.
        let img = image(vec![vec![0.25]]);
        let h = histogram_display(&img, &params(StretchMode::Manual, 0.25));
        assert_eq!(h.bins[0][2048], 1);
        assert_eq!(h.bins[1][2048], 1);
        assert_eq!(total(&h.bins[0]), 1);
    }

    #[test]
    fn display_luminance_is_the_mean_of_the_stretched_channels() {
        // Stretched with mid 0.25: 0.25 -> 0.5, 0 -> 0, 1 -> 1; the mean of (0.5, 0, 1) is 0.5.
        let img = image(vec![vec![0.25], vec![0.0], vec![1.0]]);
        let h = histogram_display(&img, &params(StretchMode::Manual, 0.25));
        assert_eq!(h.bins[0][2048], 1);
        assert_eq!(h.bins[3][2048], 1);
    }

    #[test]
    fn planes_of_unequal_length_do_not_panic() {
        let mut img = image(vec![vec![0.5, 0.5, 0.5], vec![0.5], vec![0.5, 0.5]]);
        img.width = 3;
        let h = histogram(&img);
        assert_eq!(total(&h.bins[0]), 1);
        assert_eq!(total(&h.bins[3]), 1);
    }

    #[test]
    fn display_histogram_with_a_held_normaliser_equals_the_plain_call() {
        let img = image(vec![vec![0.1, 0.3, 0.5, 48.0]]);
        let p = params(StretchMode::Manual, 0.25);
        assert_eq!(
            histogram_display_with(&img, &Normaliser::new(&img), &p),
            histogram_display(&img, &p)
        );
        assert_eq!(
            histogram_with(&img, &Normaliser::new(&img)),
            histogram(&img)
        );
    }
}
