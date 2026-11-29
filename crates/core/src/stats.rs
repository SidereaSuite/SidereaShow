//! Per-channel statistics on normalised values.
//!
//! Every statistic works on `n = (v - lo) / (hi - lo)` clamped to 0..1, where `(lo, hi)` is
//! [`Image::display_range`]. Non-finite values (NaN, ±inf) are skipped. The rules are documented in
//! `docs/stretch.md`.

use rayon::prelude::*;

use crate::image::Image;

/// Number of pixels per channel above which median and MAD use a stride sample.
pub const SAMPLE_THRESHOLD: usize = 4_000_000;
/// Minimum number of values in the stride sample.
pub const SAMPLE_MIN: usize = 1_000_000;

/// Statistics of one channel, all in normalised units (0..1 of the display range).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChannelStats {
    pub min: f32,
    pub max: f32,
    pub median: f32,
    /// Raw median absolute deviation (not scaled by 1.4826).
    pub mad: f32,
}

/// Maps physical values to the normalised 0..1 range of an image's display range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Normaliser {
    lo: f32,
    /// `1 / (hi - lo)`, or 0 for an empty range.
    scale: f32,
}

impl Normaliser {
    pub fn new(image: &Image) -> Self {
        let (lo, hi) = image.display_range();
        let span = hi - lo;
        Self {
            lo,
            scale: if span > 0.0 && span.is_finite() {
                1.0 / span
            } else {
                0.0
            },
        }
    }

    /// Normalised value clamped to 0..1, or NaN for a non-finite input.
    #[inline]
    pub fn norm(&self, v: f32) -> f32 {
        if v.is_finite() {
            ((v - self.lo) * self.scale).clamp(0.0, 1.0)
        } else {
            f32::NAN
        }
    }
}

/// Stride of the sample for a channel of `len` pixels: 1 up to [`SAMPLE_THRESHOLD`], otherwise an odd stride
/// that still yields at least [`SAMPLE_MIN`] values. Odd, so a stride never locks onto the columns of one
/// Bayer colour in a row-major raw image.
pub fn sample_stride(len: usize) -> usize {
    if len <= SAMPLE_THRESHOLD {
        return 1;
    }
    let k = (len / SAMPLE_MIN).max(1);
    if k.is_multiple_of(2) { k - 1 } else { k }
}

/// Min, max, median and MAD per plane (1 or 3 entries). Min and max cover every pixel; median and MAD use the
/// stride sample on large channels.
pub fn channel_stats(image: &Image) -> Vec<ChannelStats> {
    channel_stats_with(image, &Normaliser::new(image))
}

/// [`channel_stats`] with a [`Normaliser`] the caller already holds, which skips the scan for the display range.
pub fn channel_stats_with(image: &Image, norm: &Normaliser) -> Vec<ChannelStats> {
    image
        .planes
        .par_iter()
        .map(|plane| plane_stats(plane, image.width, norm))
        .collect()
}

/// Like [`sample_stride`], but never a divisor of `width`. A stride sharing a factor with the width samples only
/// every (width / gcd)-th column and turns the sample into vertical stripes. The stride only shrinks, so the sample
/// keeps its minimum size.
pub fn sample_stride_for_width(len: usize, width: usize) -> usize {
    fn gcd(a: usize, b: usize) -> usize {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let mut k = sample_stride(len);
    while k > 1 && gcd(k, width) != 1 {
        k -= 2;
    }
    k
}

fn plane_stats(plane: &[f32], width: usize, norm: &Normaliser) -> ChannelStats {
    let (min, max) = plane
        .par_chunks(1 << 16)
        .map(|chunk| {
            chunk
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                    let n = norm.norm(v);
                    // NaN compares false and leaves both bounds unchanged.
                    (if n < lo { n } else { lo }, if n > hi { n } else { hi })
                })
        })
        .reduce(
            || (f32::INFINITY, f32::NEG_INFINITY),
            |a, b| (a.0.min(b.0), a.1.max(b.1)),
        );
    if min > max {
        // No finite value at all.
        return ChannelStats::default();
    }
    let stride = sample_stride_for_width(plane.len(), width);
    let mut sample: Vec<f32> = (0..plane.len().div_ceil(stride))
        .into_par_iter()
        .map(|j| norm.norm(plane[j * stride]))
        .filter(|n| !n.is_nan())
        .collect();
    let (median, mad) = median_and_mad(&mut sample);
    ChannelStats {
        min,
        max,
        median,
        mad,
    }
}

/// Median of a non-empty slice; reorders it. For an even length the mean of the two middle values.
fn median_of(values: &mut [f32]) -> f32 {
    let n = values.len();
    let mid = n / 2;
    let (lower, upper, _) = values.select_nth_unstable_by(mid, f32::total_cmp);
    let hi = *upper;
    if n % 2 == 1 {
        return hi;
    }
    let lo = lower.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    (lo + hi) / 2.0
}

/// Median and raw MAD of `values` (reordered and overwritten); `(0, 0)` when empty.
fn median_and_mad(values: &mut [f32]) -> (f32, f32) {
    if values.is_empty() {
        return (0.0, 0.0);
    }
    let median = median_of(values);
    values.iter_mut().for_each(|v| *v = (*v - median).abs());
    (median, median_of(values))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{RawScale, SampleKind};

    fn image(kind: SampleKind, planes: Vec<Vec<f32>>, width: usize) -> Image {
        Image {
            width,
            height: planes[0].len() / width,
            planes,
            raw: RawScale {
                kind,
                bzero: 0.0,
                bscale: 1.0,
            },
            cfa: None,
            nonlinear: false,
        }
    }

    fn mono_f32(values: Vec<f32>) -> Image {
        let w = values.len();
        image(SampleKind::F32, vec![values], w)
    }

    fn approx(a: f32, b: f32, tol: f32) {
        assert!((a - b).abs() <= tol, "{a} != {b} (tol {tol})");
    }

    /// Median 0.3; deviations 0.04, 0.02, 0, 0.02, 0.04 sort to 0, 0.02, 0.02, 0.04, 0.04 -> MAD 0.02.
    #[test]
    fn median_and_mad_of_a_known_distribution() {
        let s = channel_stats(&mono_f32(vec![0.34, 0.26, 0.30, 0.32, 0.28]));
        assert_eq!(s.len(), 1);
        approx(s[0].min, 0.26, 1e-6);
        approx(s[0].max, 0.34, 1e-6);
        approx(s[0].median, 0.30, 1e-6);
        approx(s[0].mad, 0.02, 1e-6);
    }

    /// Even count: the median is the mean of the two middle values (0.2, 0.4 -> 0.3);
    /// deviations 0.2, 0.1, 0.1, 0.2 -> MAD = (0.1 + 0.2) / 2 = 0.15.
    #[test]
    fn even_count_uses_the_mean_of_the_two_middle_values() {
        let s = channel_stats(&mono_f32(vec![0.1, 0.2, 0.4, 0.5]));
        approx(s[0].median, 0.3, 1e-6);
        approx(s[0].mad, 0.15, 1e-6);
    }

    /// Review focus 1: 16 bit data is normalised by the nominal 0..65535 range, not by the data range.
    #[test]
    fn values_are_normalised_by_the_display_range() {
        let img = image(
            SampleKind::U16,
            vec![vec![0.0, 1000.0, 2000.0, 3000.0, 65535.0]],
            5,
        );
        let s = channel_stats(&img);
        approx(s[0].min, 0.0, 0.0);
        approx(s[0].max, 1.0, 1e-6);
        approx(s[0].median, 2000.0 / 65535.0, 1e-7);
    }

    /// Review focus 2: stacked float data above 1 is divided by its maximum.
    #[test]
    fn float_data_above_one_is_normalised_by_its_maximum() {
        let s = channel_stats(&mono_f32(vec![0.0, 6000.0, 12000.0, 24000.0, 48000.0]));
        approx(s[0].max, 1.0, 1e-6);
        approx(s[0].median, 0.25, 1e-6);
    }

    #[test]
    fn non_finite_values_are_skipped() {
        let s = channel_stats(&mono_f32(vec![
            f32::NAN,
            0.1,
            f32::INFINITY,
            0.2,
            f32::NEG_INFINITY,
            0.3,
        ]));
        approx(s[0].min, 0.1, 1e-6);
        approx(s[0].max, 0.3, 1e-6);
        approx(s[0].median, 0.2, 1e-6);
        approx(s[0].mad, 0.1, 1e-6);
    }

    #[test]
    fn a_channel_without_finite_values_gives_zeros() {
        let s = channel_stats(&mono_f32(vec![f32::NAN, f32::NAN]));
        assert_eq!(s[0], ChannelStats::default());
        assert_eq!(s[0].min, 0.0);
        assert_eq!(s[0].median, 0.0);
    }

    #[test]
    fn colour_channels_are_independent() {
        let img = image(
            SampleKind::F32,
            vec![
                vec![0.1, 0.2, 0.3],
                vec![0.4, 0.5, 0.6],
                vec![0.7, 0.8, 0.9],
            ],
            3,
        );
        let s = channel_stats(&img);
        assert_eq!(s.len(), 3);
        approx(s[0].median, 0.2, 1e-6);
        approx(s[1].median, 0.5, 1e-6);
        approx(s[2].median, 0.8, 1e-6);
        approx(s[2].mad, 0.1, 1e-6);
    }

    #[test]
    fn stride_is_one_up_to_the_threshold_and_odd_with_enough_samples_above() {
        assert_eq!(sample_stride(1), 1);
        assert_eq!(sample_stride(SAMPLE_THRESHOLD), 1);
        for n in [
            SAMPLE_THRESHOLD + 1,
            4_410_000,
            8_000_000,
            26_091_648,
            60_000_000,
        ] {
            let k = sample_stride(n);
            assert!(k > 1 && k % 2 == 1, "stride {k} for {n}");
            assert!(
                n.div_ceil(k) >= SAMPLE_MIN,
                "{} samples for {n}",
                n.div_ceil(k)
            );
        }
    }

    /// Deterministic noise in [lo, lo + span).
    fn noise(n: usize, lo: f32, span: f32) -> Vec<f32> {
        let mut state: u32 = 0x1234_5678;
        (0..n)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                lo + span * ((state >> 8) as f32 / (1u32 << 24) as f32)
            })
            .collect()
    }

    /// Exact median and MAD of the whole plane, computed by sorting.
    fn exact(values: &[f32]) -> (f32, f32) {
        let med = |v: &mut Vec<f32>| {
            v.sort_by(f32::total_cmp);
            let n = v.len();
            if n % 2 == 1 {
                v[n / 2]
            } else {
                (v[n / 2 - 1] + v[n / 2]) / 2.0
            }
        };
        let mut v = values.to_vec();
        let m = med(&mut v);
        let mut d: Vec<f32> = values.iter().map(|x| (x - m).abs()).collect();
        (m, med(&mut d))
    }

    #[test]
    fn sampled_statistics_agree_with_the_full_computation() {
        // 2100 x 2100 = 4.41 M pixels: above the threshold, so the stride sample is used.
        let values = noise(2100 * 2100, 0.1, 0.1);
        let (m, d) = exact(&values);
        let img = image(SampleKind::F32, vec![values], 2100);
        let s = channel_stats(&img);
        approx(s[0].median, m, 5e-4);
        approx(s[0].mad, d, 5e-4);
        approx(s[0].min, 0.1, 1e-4);
        approx(s[0].max, 0.2, 1e-4);
    }

    /// Min and max always come from every pixel, also for a single spike the stride sample would miss.
    #[test]
    fn min_and_max_are_exact_on_large_images() {
        let mut values = noise(2100 * 2100, 0.1, 0.1);
        let k = sample_stride(values.len());
        // An index that is not a multiple of the stride cannot be in the sample.
        values[k * 7 + 1] = 0.0;
        values[k * 9 + 2] = 1.0;
        let s = channel_stats(&image(SampleKind::F32, vec![values], 2100));
        assert_eq!(s[0].min, 0.0);
        assert_eq!(s[0].max, 1.0);
    }

    /// Every fourth column is bright. An even stride would hit only those columns and report the bright value.
    #[test]
    fn the_sample_does_not_alias_with_an_even_column_pattern() {
        let (w, h) = (2400, 1800);
        let values: Vec<f32> = (0..w * h)
            .map(|i| if (i % w) % 4 == 0 { 0.9 } else { 0.2 })
            .collect();
        let s = channel_stats(&image(SampleKind::F32, vec![values], w));
        approx(s[0].median, 0.2, 1e-6);
        approx(s[0].mad, 0.0, 1e-6);
    }

    #[test]
    fn stride_never_shares_a_factor_with_the_width() {
        fn gcd(a: usize, b: usize) -> usize {
            if b == 0 { a } else { gcd(b, a % b) }
        }
        for (w, h) in [
            (2400, 1800),
            (6000, 4000),
            (6248, 4176),
            (2500, 1700),
            (9000, 7000),
        ] {
            let k = sample_stride_for_width(w * h, w);
            assert_eq!(gcd(k, w), 1, "stride {k} for width {w}");
            assert!(k % 2 == 1);
            assert!((w * h).div_ceil(k) >= SAMPLE_MIN);
        }
        assert_eq!(sample_stride_for_width(1000, 10), 1);
    }

    /// Every third column is bright and the stride (3) divides the width: without the width rule the sample
    /// would hit only the bright columns.
    #[test]
    fn the_sample_covers_all_columns_when_the_stride_divides_the_width() {
        let (w, h) = (2400, 1800);
        let values: Vec<f32> = (0..w * h)
            .map(|i| if (i % w) % 3 == 0 { 0.9 } else { 0.2 })
            .collect();
        let s = channel_stats(&image(SampleKind::F32, vec![values], w));
        approx(s[0].median, 0.2, 1e-6);
        approx(s[0].mad, 0.0, 1e-6);
    }

    /// Review focus 1: FITS BITPIX 16 with BZERO 32768 (signed storage, physical 0..65535).
    #[test]
    fn bzero_offset_data_is_normalised_by_the_physical_range() {
        let mut img = image(SampleKind::I16, vec![vec![1000.0, 2000.0, 3000.0]], 3);
        img.raw.bzero = 32768.0;
        let s = channel_stats(&img);
        approx(s[0].median, 2000.0 / 65535.0, 1e-7);
        approx(s[0].min, 1000.0 / 65535.0, 1e-7);
        approx(s[0].max, 3000.0 / 65535.0, 1e-7);
    }

    #[test]
    fn stats_with_a_held_normaliser_equal_the_plain_call() {
        let img = mono_f32(vec![0.1, 0.4, 0.2, 48.0]);
        assert_eq!(
            channel_stats_with(&img, &Normaliser::new(&img)),
            channel_stats(&img)
        );
    }
}
