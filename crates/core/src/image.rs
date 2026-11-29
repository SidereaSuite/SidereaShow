//! Shared image model: decoded planes plus the raw-value reference needed to show the camera value (ADU).

use rayon::prelude::*;

/// Sample format of the stored (raw) values of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SampleKind {
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    F32,
    F64,
}

impl SampleKind {
    /// Nominal range of the stored type; `None` for floating point kinds.
    fn integer_range(self) -> Option<(f64, f64)> {
        match self {
            Self::U8 => Some((0.0, f64::from(u8::MAX))),
            Self::I16 => Some((f64::from(i16::MIN), f64::from(i16::MAX))),
            Self::U16 => Some((0.0, f64::from(u16::MAX))),
            Self::I32 => Some((f64::from(i32::MIN), f64::from(i32::MAX))),
            Self::U32 => Some((0.0, f64::from(u32::MAX))),
            Self::I64 => Some((i64::MIN as f64, i64::MAX as f64)),
            Self::F32 | Self::F64 => None,
        }
    }
}

/// Raw-value reference: `physical = bzero + bscale * stored`. The planes of an [`Image`] hold physical values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawScale {
    pub kind: SampleKind,
    pub bzero: f64,
    pub bscale: f64,
}

/// Colour filter array pattern of a raw one-shot-colour image, read left to right, top to bottom
/// (`Rggb`: row 0 is R G R G …, row 1 is G B G B …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BayerPattern {
    Rggb,
    Bggr,
    Grbg,
    Gbrg,
}

impl BayerPattern {
    /// Pattern seen from a grid whose origin lies `dx` columns and `dy` rows right and below this pattern's origin.
    /// Only the parity matters, so `shift(2, 2)` is the identity.
    pub fn shift(self, dx: usize, dy: usize) -> BayerPattern {
        let mut p = self;
        if dx % 2 == 1 {
            p = match p {
                Self::Rggb => Self::Grbg,
                Self::Grbg => Self::Rggb,
                Self::Bggr => Self::Gbrg,
                Self::Gbrg => Self::Bggr,
            };
        }
        if dy % 2 == 1 {
            p = match p {
                Self::Rggb => Self::Gbrg,
                Self::Gbrg => Self::Rggb,
                Self::Bggr => Self::Grbg,
                Self::Grbg => Self::Bggr,
            };
        }
        p
    }
}

/// A decoded image: 1 (mono) or 3 (R, G, B) planes of physical `f32` values.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// Row-major; row 0 is the top of the displayed image.
    pub planes: Vec<Vec<f32>>,
    pub raw: RawScale,
    /// Pattern relative to displayed row 0 / column 0, offsets already applied.
    pub cfa: Option<BayerPattern>,
    /// Already stretched (8-bit JPEG/PNG, …): the default stretch is linear.
    pub nonlinear: bool,
}

impl Image {
    /// Range that maps to 0..1 for display. Integer kinds: the nominal range of the stored type mapped through
    /// BZERO/BSCALE. Floating point kinds: 0..1 if the maximum is ≤ 1, else 0..max.
    pub fn display_range(&self) -> (f32, f32) {
        if let Some((lo, hi)) = self.raw.kind.integer_range() {
            let a = self.raw.bzero + self.raw.bscale * lo;
            let b = self.raw.bzero + self.raw.bscale * hi;
            return (a.min(b) as f32, a.max(b) as f32);
        }
        // A parallel scan: this runs over every pixel of a float image each time a view is set up.
        let max = self
            .planes
            .iter()
            .map(|plane| {
                plane
                    .par_chunks(1 << 16)
                    .map(|chunk| {
                        chunk
                            .iter()
                            .copied()
                            .filter(|v| v.is_finite())
                            .fold(f32::NEG_INFINITY, f32::max)
                    })
                    .reduce(|| f32::NEG_INFINITY, f32::max)
            })
            .fold(f32::NEG_INFINITY, f32::max);
        if max > 1.0 { (0.0, max) } else { (0.0, 1.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(kind: SampleKind, bzero: f64, bscale: f64, planes: Vec<Vec<f32>>) -> Image {
        Image {
            width: planes[0].len(),
            height: 1,
            planes,
            raw: RawScale {
                kind,
                bzero,
                bscale,
            },
            cfa: None,
            nonlinear: false,
        }
    }

    #[test]
    fn display_range_of_unsigned_16_bit_is_the_full_adu_range() {
        let img = image(SampleKind::U16, 0.0, 1.0, vec![vec![0.0, 100.0]]);
        assert_eq!(img.display_range(), (0.0, 65535.0));
    }

    #[test]
    fn display_range_maps_signed_range_through_bzero() {
        // FITS BITPIX 16 with BZERO 32768 stored as signed 16 bit: physical 0..65535.
        let img = image(SampleKind::I16, 32768.0, 1.0, vec![vec![0.0]]);
        assert_eq!(img.display_range(), (0.0, 65535.0));
    }

    #[test]
    fn display_range_applies_bscale_and_orders_a_negative_scale() {
        let img = image(SampleKind::U8, 10.0, 2.0, vec![vec![0.0]]);
        assert_eq!(img.display_range(), (10.0, 520.0));
        let img = image(SampleKind::U8, 0.0, -1.0, vec![vec![0.0]]);
        assert_eq!(img.display_range(), (-255.0, 0.0));
    }

    #[test]
    fn display_range_of_float_up_to_one_is_unit() {
        let img = image(SampleKind::F32, 0.0, 1.0, vec![vec![0.0, 0.5, 1.0]]);
        assert_eq!(img.display_range(), (0.0, 1.0));
    }

    /// Review focus 2: stacked float data in ADU must not be clipped to white by a 0..1 range.
    #[test]
    fn display_range_of_float_above_one_is_zero_to_max() {
        let img = image(
            SampleKind::F32,
            0.0,
            1.0,
            vec![vec![0.0, 1200.5, 48000.0], vec![3.0, 4.0, 5.0]],
        );
        assert_eq!(img.display_range(), (0.0, 48000.0));
    }

    #[test]
    fn display_range_of_float_ignores_non_finite_values() {
        let img = image(
            SampleKind::F64,
            0.0,
            1.0,
            vec![vec![f32::NAN, 7.0, f32::INFINITY]],
        );
        assert_eq!(img.display_range(), (0.0, 7.0));
        let empty = image(SampleKind::F32, 0.0, 1.0, vec![vec![f32::NAN]]);
        assert_eq!(empty.display_range(), (0.0, 1.0));
    }

    #[test]
    fn bayer_shift_swaps_columns_and_rows_by_parity() {
        use BayerPattern::*;
        assert_eq!(Rggb.shift(1, 0), Grbg);
        assert_eq!(Rggb.shift(0, 1), Gbrg);
        assert_eq!(Rggb.shift(1, 1), Bggr);
        assert_eq!(Bggr.shift(1, 1), Rggb);
        assert_eq!(Grbg.shift(1, 0), Rggb);
        assert_eq!(Gbrg.shift(0, 1), Rggb);
        assert_eq!(Rggb.shift(2, 4), Rggb);
        assert_eq!(Rggb.shift(3, 0), Grbg);
    }
}
