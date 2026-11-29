//! Stretch of normalised values (0..1 of the display range) to display values (0..1).
//!
//! Modes, constants and the default rule are documented in `docs/stretch.md`.

use crate::image::Image;
use crate::stats::ChannelStats;

/// Target background of the automatic screen transfer function: the stretched median lands near this value.
pub const STF_TARGET_BACKGROUND: f32 = 0.25;
/// Shadows clipping in units of the scaled MAD below the median (the usual STF value, negative).
pub const STF_SHADOWS_CLIP: f32 = -2.8;
/// Scale that turns a MAD into a standard deviation estimate for normally distributed data.
pub const MAD_TO_SIGMA: f32 = 1.4826;
/// MAD below this counts as "no spread": the shadows clip cannot be derived from it.
const MAD_EPSILON: f32 = 1e-7;
/// Strength constant `a` of the logarithmic stretch `ln(1 + a·x) / ln(1 + a)`.
pub const LOG_STRENGTH: f32 = 1000.0;
/// Asinh strengths below this are treated as 0 (identity).
const ASINH_EPSILON: f32 = 1e-6;
/// Float images within 0..1 whose mean channel median exceeds this are treated as already stretched: linear
/// astro data never has such a bright background.
pub const NONLINEAR_MEDIAN: f32 = 0.2;
/// Number of entries of a [`StretchLut`].
pub const LUT_SIZE: usize = 65536;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StretchMode {
    AutoStf,
    Linear,
    Asinh { strength: f32 },
    Log,
    Manual,
}

/// Stretch parameters. `black`, `mid` and `white` are the shadows clip, the midtones balance and the highlights
/// clip per channel (R, G, B; a mono image uses entry 0). When `linked`, all three entries are equal and
/// [`apply`] reads entry 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StretchParams {
    pub mode: StretchMode,
    pub black: [f32; 3],
    pub mid: [f32; 3],
    pub white: [f32; 3],
    pub linked: bool,
}

impl StretchParams {
    /// Identity stretch: black 0, midtones 0.5, white 1.
    pub fn linear() -> Self {
        Self {
            mode: StretchMode::Linear,
            black: [0.0; 3],
            mid: [0.5; 3],
            white: [1.0; 3],
            linked: true,
        }
    }
}

impl StretchParams {
    /// Linear stretch from the data range: black = min, white = max of the statistics (linked: lowest min and
    /// highest max over all channels). Mono statistics fill all three entries; without statistics the plain
    /// identity [`StretchParams::linear`].
    pub fn linear_from_stats(stats: &[ChannelStats], linked: bool) -> Self {
        let mut p = Self::linear();
        p.linked = linked;
        if stats.is_empty() {
            return p;
        }
        if linked {
            p.black = [stats.iter().map(|s| s.min).fold(f32::INFINITY, f32::min); 3];
            p.white = [stats
                .iter()
                .map(|s| s.max)
                .fold(f32::NEG_INFINITY, f32::max); 3];
        } else {
            for ch in 0..3 {
                let s = &stats[ch.min(stats.len() - 1)];
                p.black[ch] = s.min;
                p.white[ch] = s.max;
            }
        }
        p
    }
}

/// Midtones transfer function `((m - 1)·x) / ((2m - 1)·x - m)`: `mtf(m, 0) = 0`, `mtf(m, m) = 0.5`,
/// `mtf(m, 1) = 1`. `x` is clamped to 0..1 (NaN gives 0); `m <= 0` maps every positive `x` to 1 and `m >= 1`
/// every `x < 1` to 0, which avoids the 0/0 of the formula at the limits. A NaN `m` counts as 0.5 (identity).
pub fn mtf(m: f32, x: f32) -> f32 {
    let m = if m.is_nan() { 0.5 } else { m };
    if x.is_nan() || x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 || m <= 0.0 {
        return 1.0;
    }
    if m >= 1.0 {
        return 0.0;
    }
    let (m, x) = (f64::from(m), f64::from(x));
    // For 0 < m < 1 and 0 < x < 1 the denominator is strictly negative.
    (((m - 1.0) * x) / ((2.0 * m - 1.0) * x - m)).clamp(0.0, 1.0) as f32
}

/// Shadows clip and midtones balance for one (possibly averaged) median/MAD pair.
fn stf_channel(median: f32, mad: f32) -> (f32, f32) {
    let median = if median.is_finite() {
        median.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mad = if mad.is_finite() { mad.max(0.0) } else { 0.0 };
    let black = if mad > MAD_EPSILON {
        (median + STF_SHADOWS_CLIP * MAD_TO_SIGMA * mad).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let x = median - black;
    // Nothing above the clip: no midtones lift can be derived, keep the identity.
    let mid = if x > 0.0 {
        mtf(STF_TARGET_BACKGROUND, x)
    } else {
        0.5
    };
    (black, mid)
}

/// Automatic screen transfer function from per-channel statistics. Linked: one set from the mean median and mean
/// MAD of all channels, copied to all three entries. Unlinked: each channel from its own statistics (a mono image
/// fills all three entries from its single channel). Highlights clip is always 1.
pub fn auto_stf(stats: &[ChannelStats], linked: bool) -> StretchParams {
    let mut p = StretchParams {
        mode: StretchMode::AutoStf,
        linked,
        ..StretchParams::linear()
    };
    if stats.is_empty() {
        return p;
    }
    if linked {
        let n = stats.len() as f32;
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        let median = stats.iter().map(|s| finite(s.median)).sum::<f32>() / n;
        let mad = stats.iter().map(|s| finite(s.mad)).sum::<f32>() / n;
        let (black, mid) = stf_channel(median, mad);
        p.black = [black; 3];
        p.mid = [mid; 3];
    } else {
        for ch in 0..3 {
            let s = &stats[ch.min(stats.len() - 1)];
            (p.black[ch], p.mid[ch]) = stf_channel(s.median, s.mad);
        }
    }
    p
}

/// Default stretch of a freshly opened image: linear for already stretched images, otherwise the linked automatic
/// STF. Already stretched means `Image::nonlinear`, or a float image within 0..1 (display maximum <= 1) whose mean
/// channel median exceeds [`NONLINEAR_MEDIAN`].
pub fn default_params(image: &Image, stats: &[ChannelStats]) -> StretchParams {
    if image.nonlinear || looks_stretched(image, stats) {
        StretchParams::linear()
    } else {
        auto_stf(stats, true)
    }
}

/// The spec's heuristic for float data whose reader could not tell that it is already stretched.
fn looks_stretched(image: &Image, stats: &[ChannelStats]) -> bool {
    use crate::image::SampleKind::{F32, F64};
    if stats.is_empty() || !matches!(image.raw.kind, F32 | F64) || image.display_range().1 > 1.0 {
        return false;
    }
    let sum: f32 = stats
        .iter()
        .map(|s| if s.median.is_finite() { s.median } else { 0.0 })
        .sum();
    sum / stats.len() as f32 > NONLINEAR_MEDIAN
}

/// Position of a normalised value between the black and the white point, 0..1. An empty or inverted range
/// (`white <= black`) is a hard threshold at the black point.
#[inline]
fn range_position(value_norm: f32, black: f32, white: f32) -> f32 {
    let span = white - black;
    if span > 0.0 {
        ((value_norm - black) / span).clamp(0.0, 1.0)
    } else if value_norm > black {
        1.0
    } else {
        0.0
    }
}

/// The curve of a mode over the position `x` between black and white.
fn curve(x: f32, mode: StretchMode, mid: f32) -> f32 {
    match mode {
        StretchMode::AutoStf | StretchMode::Linear | StretchMode::Manual => mtf(mid, x),
        StretchMode::Asinh { strength } => {
            if strength > ASINH_EPSILON {
                let k = f64::from(strength);
                ((k * f64::from(x)).asinh() / k.asinh()) as f32
            } else {
                x
            }
        }
        StretchMode::Log => {
            let a = f64::from(LOG_STRENGTH);
            ((1.0 + a * f64::from(x)).ln() / (1.0 + a).ln()) as f32
        }
    }
}

/// Stretches a normalised value of channel `ch` to 0..1. NaN gives 0.
pub fn apply(value_norm: f32, ch: usize, params: &StretchParams) -> f32 {
    if value_norm.is_nan() {
        return 0.0;
    }
    let i = if params.linked { 0 } else { ch.min(2) };
    let x = range_position(value_norm, params.black[i], params.white[i]);
    curve(x, params.mode, params.mid[i])
}

/// Lookup table of [`apply`] for one channel, 8-bit output, within one step of `round(apply · 255)`.
///
/// The table does not sample the input but the position `x` between black and white, in a square-root scale:
/// [`LUT_SIZE`] entries at `x = (j / (LUT_SIZE - 1))²`, linearly interpolated. The black point is applied exactly in
/// `map`, so its kink costs no precision, and the entries are densest near 0, where a small midtones balance makes
/// the curve steep (tested down to a `mid` of 1e-7).
#[derive(Debug, Clone)]
pub struct StretchLut {
    black: f32,
    white: f32,
    /// Output scaled to 0..255, kept as `f32` so lookups can interpolate.
    table: Vec<f32>,
}

impl StretchLut {
    pub fn new(params: &StretchParams, ch: usize) -> Self {
        let i = if params.linked { 0 } else { ch.min(2) };
        let last = (LUT_SIZE - 1) as f32;
        let table = (0..LUT_SIZE)
            .map(|j| {
                let t = j as f32 / last;
                curve(t * t, params.mode, params.mid[i]) * 255.0
            })
            .collect();
        Self {
            black: params.black[i],
            white: params.white[i],
            table,
        }
    }

    /// 8-bit display value of a normalised input, the same as `apply` would give: NaN gives 0.
    #[inline]
    pub fn map(&self, v_norm: f32) -> u8 {
        if v_norm.is_nan() {
            return 0;
        }
        let x = range_position(v_norm, self.black, self.white);
        let pos = x.sqrt() * (LUT_SIZE - 1) as f32;
        let i = (pos as usize).min(LUT_SIZE - 2);
        let frac = pos - i as f32;
        let out = self.table[i] + (self.table[i + 1] - self.table[i]) * frac;
        (out + 0.5) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{RawScale, SampleKind};

    fn approx(a: f32, b: f32, tol: f32) {
        assert!((a - b).abs() <= tol, "{a} != {b} (tol {tol})");
    }

    fn stat(median: f32, mad: f32) -> ChannelStats {
        ChannelStats {
            min: 0.0,
            max: 1.0,
            median,
            mad,
        }
    }

    fn image(nonlinear: bool, kind: SampleKind) -> Image {
        Image {
            width: 1,
            height: 1,
            planes: vec![vec![0.5]],
            raw: RawScale {
                kind,
                bzero: 0.0,
                bscale: 1.0,
            },
            cfa: None,
            nonlinear,
        }
    }

    fn params(mode: StretchMode, black: f32, mid: f32, white: f32) -> StretchParams {
        StretchParams {
            mode,
            black: [black; 3],
            mid: [mid; 3],
            white: [white; 3],
            linked: true,
        }
    }

    #[test]
    fn mtf_identities() {
        for m in [0.01_f32, 0.1, 0.25, 0.5, 0.75, 0.99] {
            approx(mtf(m, 0.0), 0.0, 1e-7);
            approx(mtf(m, m), 0.5, 1e-6);
            approx(mtf(m, 1.0), 1.0, 1e-6);
        }
        for x in [0.0_f32, 0.1, 0.5, 0.9, 1.0] {
            approx(mtf(0.5, x), x, 1e-6);
        }
    }

    /// By hand: mtf(0.25, 0.5) = (-0.75 * 0.5) / (-0.5 * 0.5 - 0.25) = -0.375 / -0.5 = 0.75;
    /// mtf(0.1, 0.2) = (-0.9 * 0.2) / (-0.8 * 0.2 - 0.1) = -0.18 / -0.26.
    #[test]
    fn mtf_hand_values() {
        approx(mtf(0.25, 0.5), 0.75, 1e-6);
        approx(mtf(0.1, 0.2), 0.18 / 0.26, 1e-6);
    }

    #[test]
    fn mtf_edge_cases_do_not_produce_nan() {
        for m in [0.0_f32, 1.0, -1.0, 2.0] {
            for x in [0.0_f32, 0.3, 1.0] {
                let y = mtf(m, x);
                assert!(
                    y.is_finite() && (0.0..=1.0).contains(&y),
                    "mtf({m}, {x}) = {y}"
                );
            }
        }
        approx(mtf(0.0, 0.5), 1.0, 0.0);
        approx(mtf(1.0, 0.5), 0.0, 0.0);
    }

    /// Median 0.3, MAD 0.02:
    /// black = 0.3 - 2.8 * 1.4826 * 0.02 = 0.3 - 0.0830256 = 0.2169744,
    /// mid = mtf(0.25, 0.0830256) = 3x / (2x + 1) = 0.2490768 / 1.1660512 = 0.2136071.
    #[test]
    fn auto_stf_parameters_of_a_known_distribution() {
        let p = auto_stf(&[stat(0.3, 0.02)], true);
        assert_eq!(p.mode, StretchMode::AutoStf);
        assert!(p.linked);
        for ch in 0..3 {
            approx(p.black[ch], 0.216_974_4, 1e-6);
            approx(p.mid[ch], 0.213_607_09, 1e-6);
            approx(p.white[ch], 1.0, 0.0);
        }
    }

    /// Median 0.2, MAD 0.05: 0.2 - 0.207564 < 0, so the shadows clip is clamped to 0;
    /// mid = mtf(0.25, 0.2) = 0.6 / 1.4 = 0.4285714.
    #[test]
    fn auto_stf_clamps_the_shadows_clip_to_zero() {
        let p = auto_stf(&[stat(0.2, 0.05)], true);
        approx(p.black[0], 0.0, 0.0);
        approx(p.mid[0], 0.428_571_4, 1e-6);
    }

    #[test]
    fn auto_stf_of_a_stretched_median_gives_the_known_output() {
        // Median 0.3, MAD 0.02 once more: the median maps to mtf(mid, (0.3 - black) / (1 - black)) = 0.3039384.
        let p = auto_stf(&[stat(0.3, 0.02)], true);
        approx(apply(0.3, 0, &p), 0.303_938_4, 1e-5);
        approx(apply(0.0, 0, &p), 0.0, 0.0);
        approx(apply(1.0, 0, &p), 1.0, 1e-6);
        approx(apply(0.1, 0, &p), 0.0, 0.0); // below the shadows clip
    }

    /// Three channels with medians 0.3 / 0.2 / 0.1 and MADs 0.02 / 0.01 / 0.005:
    /// black_c = median - 4.15128 * mad -> 0.2169744 / 0.1584872 / 0.0792436.
    #[test]
    fn unlinked_stf_has_parameters_per_channel() {
        let stats = [stat(0.3, 0.02), stat(0.2, 0.01), stat(0.1, 0.005)];
        let p = auto_stf(&stats, false);
        assert!(!p.linked);
        approx(p.black[0], 0.216_974_4, 1e-6);
        approx(p.black[1], 0.158_487_2, 1e-6);
        approx(p.black[2], 0.079_243_6, 1e-6);
        approx(p.mid[0], 0.213_607_09, 1e-6);
        approx(p.mid[1], 0.114_991_19, 1e-6);
        approx(p.mid[2], 0.059_787_26, 1e-6);
    }

    /// Linked: mean median 0.2, mean MAD 0.0116667 -> black = 0.2 - 4.15128 * 0.0116667 = 0.1515684,
    /// mid = mtf(0.25, 0.0484316) = 0.1324639; identical for all three channels.
    #[test]
    fn linked_stf_uses_the_mean_of_the_channel_statistics() {
        let stats = [stat(0.3, 0.02), stat(0.2, 0.01), stat(0.1, 0.005)];
        let p = auto_stf(&stats, true);
        assert!(p.linked);
        for ch in 0..3 {
            approx(p.black[ch], 0.151_568_4, 1e-6);
            approx(p.mid[ch], 0.132_463_92, 1e-6);
        }
    }

    #[test]
    fn mono_statistics_fill_all_three_entries() {
        for linked in [true, false] {
            let p = auto_stf(&[stat(0.3, 0.02)], linked);
            assert_eq!(p.black[0], p.black[2]);
            assert_eq!(p.mid[0], p.mid[1]);
        }
    }

    #[test]
    fn auto_stf_without_a_spread_falls_back_without_nan() {
        // MAD 0: no shadows clip can be derived, black stays 0 and the median alone sets the midtones.
        let p = auto_stf(&[stat(0.1, 0.0)], true);
        approx(p.black[0], 0.0, 0.0);
        approx(p.mid[0], 0.25, 1e-6); // mtf(0.25, 0.1) = 0.3 / 1.2
        // Median 0: nothing to lift, the stretch is the identity.
        let p = auto_stf(&[stat(0.0, 0.0)], true);
        approx(p.black[0], 0.0, 0.0);
        approx(p.mid[0], 0.5, 0.0);
        // No statistics at all.
        let p = auto_stf(&[], true);
        approx(p.mid[0], 0.5, 0.0);
        for stats in [
            [stat(0.0, 0.3)],
            [stat(1.0, 0.0)],
            [stat(1.0, 0.5)],
            [stat(f32::NAN, f32::NAN)],
        ] {
            let p = auto_stf(&stats, false);
            for ch in 0..3 {
                assert!(
                    p.black[ch].is_finite() && p.mid[ch].is_finite() && p.white[ch].is_finite()
                );
                assert!((0.0..=1.0).contains(&p.mid[ch]), "{:?}", p);
                let y = apply(0.5, ch, &p);
                assert!((0.0..=1.0).contains(&y), "{:?} -> {y}", p);
            }
        }
    }

    #[test]
    fn default_is_linear_for_nonlinear_images() {
        let p = default_params(&image(true, SampleKind::U8), &[stat(0.4, 0.1)]);
        assert_eq!(p.mode, StretchMode::Linear);
        assert_eq!(p.black, [0.0; 3]);
        assert_eq!(p.mid, [0.5; 3]);
        assert_eq!(p.white, [1.0; 3]);
        assert!(p.linked);
        approx(apply(0.37, 0, &p), 0.37, 1e-6);
    }

    #[test]
    fn default_is_linked_auto_stf_for_linear_data() {
        let stats = [stat(0.3, 0.02), stat(0.2, 0.01), stat(0.1, 0.005)];
        let p = default_params(&image(false, SampleKind::U16), &stats);
        assert_eq!(p, auto_stf(&stats, true));
        // A float image with a background well below the finished-image threshold.
        let mono = default_params(&image(false, SampleKind::F32), &[stat(0.05, 0.005)]);
        assert_eq!(mono.mode, StretchMode::AutoStf);
        assert!(mono.linked);
    }

    #[test]
    fn linear_and_manual_use_black_and_white_then_the_midtones() {
        let lin = params(StretchMode::Linear, 0.1, 0.5, 0.9);
        approx(apply(0.1, 0, &lin), 0.0, 0.0);
        approx(apply(0.5, 0, &lin), 0.5, 1e-6);
        approx(apply(0.9, 0, &lin), 1.0, 1e-6);
        approx(apply(0.05, 0, &lin), 0.0, 0.0);
        approx(apply(0.95, 0, &lin), 1.0, 0.0);
        // x = (0.3 - 0.1) / 0.8 = 0.25 -> mtf(0.25, 0.25) = 0.5.
        let man = params(StretchMode::Manual, 0.1, 0.25, 0.9);
        approx(apply(0.3, 0, &man), 0.5, 1e-6);
    }

    #[test]
    fn asinh_and_log_hand_values() {
        // asinh(10 * 0.5) / asinh(10) = 2.3124383 / 2.9982230 = 0.7712696
        let a = params(StretchMode::Asinh { strength: 10.0 }, 0.0, 0.5, 1.0);
        approx(apply(0.5, 0, &a), 0.771_269_6, 1e-6);
        approx(apply(0.0, 0, &a), 0.0, 0.0);
        approx(apply(1.0, 0, &a), 1.0, 1e-6);
        // ln(1 + 1000 * 0.5) / ln(1001) = 6.2166061 / 6.9087548 = 0.8998157
        let l = params(StretchMode::Log, 0.0, 0.5, 1.0);
        approx(apply(0.5, 0, &l), 0.899_815_7, 1e-6);
        approx(apply(1.0, 0, &l), 1.0, 1e-6);
        // Without strength asinh degenerates to the identity.
        let flat = params(StretchMode::Asinh { strength: 0.0 }, 0.0, 0.5, 1.0);
        approx(apply(0.3, 0, &flat), 0.3, 1e-6);
    }

    #[test]
    fn every_mode_is_monotonic_and_stays_in_range() {
        for mode in [
            StretchMode::AutoStf,
            StretchMode::Linear,
            StretchMode::Asinh { strength: 25.0 },
            StretchMode::Log,
            StretchMode::Manual,
        ] {
            let p = params(mode, 0.05, 0.2, 0.95);
            let mut last = 0.0;
            for i in 0..=1000 {
                let y = apply(i as f32 / 1000.0, 0, &p);
                assert!(
                    (0.0..=1.0).contains(&y) && y >= last,
                    "{mode:?} at {i}: {y}"
                );
                last = y;
            }
        }
    }

    #[test]
    fn degenerate_ranges_and_non_finite_input_do_not_produce_nan() {
        let p = params(StretchMode::Manual, 0.5, 0.5, 0.5);
        assert_eq!(apply(0.4, 0, &p), 0.0);
        assert_eq!(apply(0.6, 0, &p), 1.0);
        let inverted = params(StretchMode::Linear, 0.8, 0.5, 0.2);
        for v in [0.0, 0.5, 1.0] {
            assert!(apply(v, 0, &inverted).is_finite());
        }
        assert_eq!(
            apply(f32::NAN, 0, &params(StretchMode::Linear, 0.0, 0.5, 1.0)),
            0.0
        );
    }

    #[test]
    fn unlinked_parameters_are_used_per_channel_and_linked_ones_follow_channel_zero() {
        let mut p = params(StretchMode::Linear, 0.0, 0.5, 1.0);
        p.black = [0.0, 0.5, 0.0];
        p.linked = false;
        approx(apply(0.5, 0, &p), 0.5, 1e-6);
        approx(apply(0.5, 1, &p), 0.0, 1e-6);
        p.linked = true;
        approx(apply(0.5, 1, &p), 0.5, 1e-6);
    }

    #[test]
    fn lut_agrees_with_apply_within_one_step() {
        let stats = [stat(0.3, 0.02), stat(0.2, 0.01), stat(0.002, 0.0004)];
        let mut sets = vec![
            auto_stf(&stats, false),
            auto_stf(&stats, true),
            params(StretchMode::Linear, 0.0, 0.5, 1.0),
            params(StretchMode::Manual, 0.1, 0.01, 0.8),
            params(StretchMode::Asinh { strength: 50.0 }, 0.02, 0.5, 1.0),
            params(StretchMode::Log, 0.0, 0.5, 0.7),
        ];
        sets.push(auto_stf(&[stat(0.0015, 0.0003)], true));
        for p in &sets {
            for ch in 0..3 {
                let lut = StretchLut::new(p, ch);
                for i in 0..=20_000 {
                    // An off-grid input: the LUT has 65536 entries, the sweep does not hit them exactly.
                    let v = i as f32 / 20_000.0 * 0.999_97 + 0.000_011;
                    let want = (apply(v, ch, p) * 255.0).round() as i32;
                    let got = i32::from(lut.map(v));
                    assert!(
                        (want - got).abs() <= 1,
                        "{p:?} ch {ch} v {v}: apply {want}, lut {got}"
                    );
                }
            }
        }
    }

    #[test]
    fn lut_end_points_and_invalid_input() {
        let p = auto_stf(&[stat(0.3, 0.02)], true);
        let lut = StretchLut::new(&p, 0);
        assert_eq!(lut.map(0.0), 0);
        assert_eq!(lut.map(1.0), 255);
        assert_eq!(lut.map(-3.0), 0);
        assert_eq!(lut.map(7.0), 255);
        assert_eq!(lut.map(f32::NAN), 0);
        assert_eq!(lut.map(f32::INFINITY), 255);
    }

    #[test]
    fn a_non_finite_midtones_balance_is_the_identity() {
        approx(mtf(f32::NAN, 0.3), 0.3, 1e-6);
        let p = params(StretchMode::Manual, 0.0, f32::NAN, 1.0);
        approx(apply(0.4, 0, &p), 0.4, 1e-6);
    }

    #[test]
    fn linear_from_stats_uses_the_data_range() {
        let a = ChannelStats {
            min: 0.1,
            max: 0.6,
            median: 0.3,
            mad: 0.01,
        };
        let b = ChannelStats {
            min: 0.2,
            max: 0.9,
            median: 0.3,
            mad: 0.01,
        };
        let c = ChannelStats {
            min: 0.05,
            max: 0.7,
            median: 0.3,
            mad: 0.01,
        };
        let p = StretchParams::linear_from_stats(&[a, b, c], false);
        assert_eq!(p.mode, StretchMode::Linear);
        assert!(!p.linked);
        assert_eq!(p.black, [0.1, 0.2, 0.05]);
        assert_eq!(p.white, [0.6, 0.9, 0.7]);
        assert_eq!(p.mid, [0.5; 3]);
        let p = StretchParams::linear_from_stats(&[a, b, c], true);
        assert!(p.linked);
        assert_eq!(p.black, [0.05; 3]);
        assert_eq!(p.white, [0.9; 3]);
        // Mono fills all three entries; no statistics give the plain identity.
        let p = StretchParams::linear_from_stats(&[a], false);
        assert_eq!(p.black, [0.1; 3]);
        assert_eq!(
            StretchParams::linear_from_stats(&[], true),
            StretchParams::linear()
        );
        approx(
            apply(0.35, 0, &StretchParams::linear_from_stats(&[a], true)),
            0.5,
            1e-6,
        );
    }

    fn float_image(kind: SampleKind, values: Vec<f32>) -> Image {
        Image {
            width: values.len(),
            height: 1,
            planes: vec![values],
            raw: RawScale {
                kind,
                bzero: 0.0,
                bscale: 1.0,
            },
            cfa: None,
            nonlinear: false,
        }
    }

    /// The spec's rule: float data within 0..1 whose median is already high is a finished image.
    #[test]
    fn float_data_in_unit_range_with_a_high_median_defaults_to_linear() {
        for kind in [SampleKind::F32, SampleKind::F64] {
            let img = float_image(kind, vec![0.1, 0.9]);
            let p = default_params(&img, &[stat(0.3, 0.05)]);
            assert_eq!(p.mode, StretchMode::Linear, "{kind:?}");
            assert_eq!(p.black, [0.0; 3]);
            assert_eq!(p.white, [1.0; 3]);
            // The channel medians are averaged: (0.35 + 0.35 + 0.05) / 3 = 0.25 > 0.2.
            let img3 = Image {
                planes: vec![vec![0.1]; 3],
                ..img
            };
            let p = default_params(
                &img3,
                &[stat(0.35, 0.05), stat(0.35, 0.05), stat(0.05, 0.05)],
            );
            assert_eq!(p.mode, StretchMode::Linear);
        }
    }

    #[test]
    fn float_data_with_a_low_median_keeps_the_auto_stf() {
        let img = float_image(SampleKind::F32, vec![0.01, 0.9]);
        let stats = [stat(0.1, 0.01)];
        assert_eq!(default_params(&img, &stats), auto_stf(&stats, true));
        // The threshold itself still stretches: the rule is "above 0.2".
        let stats = [stat(NONLINEAR_MEDIAN, 0.01)];
        assert_eq!(default_params(&img, &stats), auto_stf(&stats, true));
    }

    #[test]
    fn integer_data_and_float_data_above_one_keep_the_auto_stf_at_a_high_median() {
        let stats = [stat(0.3, 0.05)];
        let u16 = float_image(SampleKind::U16, vec![0.1, 0.9]);
        assert_eq!(default_params(&u16, &stats), auto_stf(&stats, true));
        // Stacked float ADU: the display range is 0..max, so this is not a finished 0..1 image.
        let adu = float_image(SampleKind::F32, vec![100.0, 48000.0]);
        assert_eq!(default_params(&adu, &stats), auto_stf(&stats, true));
    }

    #[test]
    fn lut_follows_apply_for_a_degenerate_range() {
        // black >= 1: apply(1) is 0, so the LUT must not return 255 for an input of 1.
        let p = params(StretchMode::Linear, 1.0, 0.5, 0.5);
        let lut = StretchLut::new(&p, 0);
        assert_eq!(apply(1.0, 0, &p), 0.0);
        assert_eq!(lut.map(1.0), 0);
        let p = params(StretchMode::Manual, 0.5, 0.5, 0.5);
        let lut = StretchLut::new(&p, 0);
        assert_eq!(lut.map(0.4), 0);
        assert_eq!(lut.map(0.6), 255);
    }

    /// Float data with a very low background (narrowband stack, or ADU data divided by one hot-pixel maximum):
    /// the midtones balance falls to 1e-4 and below, where the curve is steeper than a uniform table.
    #[test]
    fn lut_stays_within_one_step_for_very_small_midtones() {
        let mut sets = vec![
            auto_stf(&[stat(5e-4, 2e-5)], true),
            auto_stf(&[stat(2e-4, 1e-5)], true),
            auto_stf(&[stat(1e-4, 5e-6)], true),
        ];
        for mid in [1e-4, 1e-5, 1e-6, 1e-7] {
            sets.push(params(StretchMode::Manual, 0.0, mid, 1.0));
            sets.push(params(StretchMode::Manual, 0.001, mid, 0.5));
        }
        for p in &sets {
            let lut = StretchLut::new(p, 0);
            // A dense sweep of the steep start of the curve and a coarse one over the rest, all off-grid.
            let inputs = (0..=20_000)
                .map(|i| i as f32 / 20_000.0 * 0.01 + 0.000_003_3)
                .chain((0..=20_000).map(|i| i as f32 / 20_000.0 * 0.999 + 0.000_011));
            for v in inputs {
                let want = (apply(v, 0, p) * 255.0).round() as i32;
                let got = i32::from(lut.map(v));
                assert!(
                    (want - got).abs() <= 1,
                    "{p:?} v {v}: apply {want}, lut {got}"
                );
            }
        }
    }
}
