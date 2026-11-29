//! Rendering of the visible part of an image to 8-bit RGBA, plus the pixel read-out.
//!
//! Rules, constants and the measured timings are documented in `docs/rendering.md`.

use std::sync::Arc;

use rayon::prelude::*;
use thiserror::Error;

use crate::image::Image;
use crate::stats::Normaliser;
use crate::stretch::{StretchLut, StretchParams};

/// Largest accepted output size in pixels (64 M pixels = 256 MB of RGBA).
pub const MAX_OUTPUT_PIXELS: u64 = 64_000_000;
/// Coarser pyramid levels are built until the long edge is at most this many pixels.
pub const PYRAMID_MIN_EDGE: usize = 256;

/// Which channel(s) a render shows. For a mono image every view shows the single channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChannelView {
    Rgb,
    /// The red / green / blue channel alone, drawn as grey.
    Red,
    Green,
    Blue,
    /// Mean of the three displayed (stretched) channels, drawn as grey.
    Luminance,
}

/// Which part of the image to render. `(x0, y0)` is the image coordinate (level-0 pixels) shown at the top-left
/// output pixel, `scale` the number of output pixels per image pixel (1.0 = 100 %). Output pixel `(i, j)` samples
/// the image point `(x0 + (i + 0.5) / scale, y0 + (j + 0.5) / scale)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewRequest {
    pub x0: f64,
    pub y0: f64,
    pub scale: f64,
    pub out_w: u32,
    pub out_h: u32,
    pub channel: ChannelView,
}

/// The values of one image pixel: physical values (camera ADU for integer data) and normalised values
/// (0..1 of the display range) per channel. Non-finite samples stay NaN in both.
#[derive(Debug, Clone, PartialEq)]
pub struct PixelValue {
    pub x: usize,
    pub y: usize,
    pub raw: Vec<f32>,
    pub norm: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RenderError {
    #[error("The zoom factor must be a positive, finite number.")]
    InvalidScale,
    #[error("The view origin must be a finite number.")]
    InvalidOrigin,
    #[error("The requested view is larger than 64 million pixels.")]
    TooLarge,
    #[error("The image has no usable pixel data.")]
    InvalidImage,
    #[error("There is no stretch table for every channel of the image.")]
    MissingLut,
}

/// One coarser level: width and height rounded up, planes of box means.
struct Level {
    width: usize,
    height: usize,
    planes: Vec<Vec<f32>>,
}

/// An image plus its coarser levels (½, ¼, … by 2×2 box mean) for fast zoomed-out rendering.
///
/// Level 0 is the image itself, shared by `Arc` and never copied; the coarser levels add about a third of its
/// size. A pyramid of an inconsistent image (no or two planes, a plane of the wrong length) has no coarser levels
/// and every render of it fails with [`RenderError::InvalidImage`].
pub struct Pyramid {
    base: Arc<Image>,
    coarse: Vec<Level>,
    /// Computed once: for float images the display range scans every pixel.
    norm: Normaliser,
    valid: bool,
}

/// Sizes of all levels of a pyramid for an image of `width × height`, level 0 first. Each level halves the
/// previous one (rounded up) until the long edge is at most [`PYRAMID_MIN_EDGE`].
pub fn level_sizes(width: usize, height: usize) -> Vec<(usize, usize)> {
    let mut sizes = vec![(width, height)];
    let (mut w, mut h) = (width, height);
    while w.max(h) > PYRAMID_MIN_EDGE {
        (w, h) = (w.div_ceil(2), h.div_ceil(2));
        sizes.push((w, h));
    }
    sizes
}

/// Mean of the finite values of one 2×2 block (NaN when there is none). A block at an odd edge has fewer values.
fn block_mean(values: [Option<f32>; 4]) -> f32 {
    let (mut sum, mut n) = (0.0_f32, 0_u32);
    for v in values.into_iter().flatten() {
        if v.is_finite() {
            sum += v;
            n += 1;
        }
    }
    if n == 0 { f32::NAN } else { sum / n as f32 }
}

/// Halves every plane by a 2×2 box mean, rows in parallel.
fn halve(planes: &[Vec<f32>], width: usize, height: usize) -> Level {
    let (nw, nh) = (width.div_ceil(2), height.div_ceil(2));
    let planes = planes
        .iter()
        .map(|src| {
            let mut dst = vec![0.0_f32; nw * nh];
            dst.par_chunks_mut(nw).enumerate().for_each(|(j, row)| {
                let top = &src[2 * j * width..(2 * j + 1) * width];
                let bottom =
                    (2 * j + 1 < height).then(|| &src[(2 * j + 1) * width..(2 * j + 2) * width]);
                for (i, out) in row.iter_mut().enumerate() {
                    let x = 2 * i;
                    let has_right = x + 1 < width;
                    *out = block_mean([
                        Some(top[x]),
                        has_right.then(|| top[x + 1]),
                        bottom.map(|b| b[x]),
                        bottom.filter(|_| has_right).map(|b| b[x + 1]),
                    ]);
                }
            });
            dst
        })
        .collect();
    Level {
        width: nw,
        height: nh,
        planes,
    }
}

impl Pyramid {
    /// Builds the coarser levels in parallel. Level 0 is `image` itself.
    pub fn new(image: Arc<Image>) -> Pyramid {
        let norm = Normaliser::new(&image);
        let n = image.width.checked_mul(image.height);
        let valid = n.is_some_and(|n| {
            n > 0
                && matches!(image.planes.len(), 1 | 3)
                && image.planes.iter().all(|p| p.len() == n)
        });
        let mut coarse: Vec<Level> = Vec::new();
        if valid {
            for _ in 1..level_sizes(image.width, image.height).len() {
                let next = match coarse.last() {
                    Some(l) => halve(&l.planes, l.width, l.height),
                    None => halve(&image.planes, image.width, image.height),
                };
                coarse.push(next);
            }
        }
        Pyramid {
            base: image,
            coarse,
            norm,
            valid,
        }
    }

    /// Level 0, shared with the caller.
    pub fn image(&self) -> &Arc<Image> {
        &self.base
    }

    /// Number of levels including level 0.
    pub fn level_count(&self) -> usize {
        1 + self.coarse.len()
    }

    /// `(width, height)` of a level; level 0 is the image.
    pub fn level_size(&self, level: usize) -> Option<(usize, usize)> {
        match level {
            0 => Some((self.base.width, self.base.height)),
            l => self.coarse.get(l - 1).map(|c| (c.width, c.height)),
        }
    }

    /// Bytes of the sample data of level 0 alone.
    pub fn base_bytes(&self) -> usize {
        self.base
            .planes
            .iter()
            .map(|p| p.len() * size_of::<f32>())
            .sum()
    }

    /// Bytes of the sample data of all levels (level 0 included, although it is shared and not owned).
    pub fn bytes(&self) -> usize {
        let coarse: usize = self
            .coarse
            .iter()
            .flat_map(|l| &l.planes)
            .map(|p| p.len() * size_of::<f32>())
            .sum();
        self.base_bytes() + coarse
    }

    /// Normaliser of the image, computed once when the pyramid was built.
    pub fn normaliser(&self) -> &Normaliser {
        &self.norm
    }

    /// Pixel read-out of level 0 using the stored normaliser (cheap enough for every mouse move).
    pub fn pixel_at(&self, x: f64, y: f64) -> Option<PixelValue> {
        pixel_at_with(&self.base, &self.norm, x, y)
    }

    /// Planes and size of a level; level 0 is the image.
    fn level(&self, level: usize) -> (&[Vec<f32>], usize, usize) {
        match level {
            0 => (&self.base.planes, self.base.width, self.base.height),
            l => {
                let c = &self.coarse[l - 1];
                (&c.planes, c.width, c.height)
            }
        }
    }
}

/// One stretch table per plane of the image (1 or 3), built in parallel.
pub fn build_luts(pyramid: &Pyramid, params: &StretchParams) -> Vec<StretchLut> {
    (0..pyramid.base.planes.len())
        .into_par_iter()
        .map(|ch| StretchLut::new(params, ch))
        .collect()
}

/// Renders the requested view to `out_w · out_h · 4` bytes of RGBA, row-major, top row first. Pixels outside the
/// image are transparent (alpha 0); everything else is opaque. Builds the stretch tables once per call; to reuse
/// them across calls use [`build_luts`] and [`render_rgba_with`].
pub fn render_rgba(
    pyramid: &Pyramid,
    req: &ViewRequest,
    params: &StretchParams,
) -> Result<Vec<u8>, RenderError> {
    check_request(pyramid, req)?;
    if req.out_w == 0 || req.out_h == 0 {
        return Ok(Vec::new());
    }
    render_rgba_with(pyramid, req, &build_luts(pyramid, params))
}

fn check_request(pyramid: &Pyramid, req: &ViewRequest) -> Result<(), RenderError> {
    if !req.scale.is_finite() || req.scale <= 0.0 {
        return Err(RenderError::InvalidScale);
    }
    if !req.x0.is_finite() || !req.y0.is_finite() {
        return Err(RenderError::InvalidOrigin);
    }
    if u64::from(req.out_w) * u64::from(req.out_h) > MAX_OUTPUT_PIXELS {
        return Err(RenderError::TooLarge);
    }
    if !pyramid.valid {
        return Err(RenderError::InvalidImage);
    }
    Ok(())
}

/// Sample positions along one axis of the output: two neighbouring source indices and the weight of the second.
#[derive(Clone, Copy)]
struct Tap {
    i0: usize,
    i1: usize,
    w: f32,
    inside: bool,
}

const OUTSIDE: Tap = Tap {
    i0: 0,
    i1: 0,
    w: 0.0,
    inside: false,
};

/// Taps for `n` output pixels along one axis. `dim` is the level-0 size, `level_dim` the size of the level that is
/// sampled, `factor` the level-0 pixels per level pixel. `smooth` samples bilinearly between level pixel centres,
/// otherwise the level pixel containing the point (nearest).
fn axis_taps(
    origin: f64,
    scale: f64,
    n: u32,
    dim: usize,
    level_dim: usize,
    factor: f64,
    smooth: bool,
) -> Vec<Tap> {
    (0..n)
        .map(|k| {
            let p = origin + (f64::from(k) + 0.5) / scale;
            if !(p >= 0.0 && p < dim as f64) {
                return OUTSIDE;
            }
            let last = level_dim - 1;
            if smooth {
                let q = p / factor - 0.5;
                let q0 = q.floor();
                Tap {
                    i0: (q0.max(0.0) as usize).min(last),
                    i1: ((q0 + 1.0).max(0.0) as usize).min(last),
                    w: (q - q0) as f32,
                    inside: true,
                }
            } else {
                let i = (p as usize).min(last);
                Tap {
                    i0: i,
                    i1: i,
                    w: 0.0,
                    inside: true,
                }
            }
        })
        .collect()
}

/// The finest level that is not finer than needed: the largest `L` with `2^L ≤ 1 / scale`, at most `max_level`.
fn level_for_scale(scale: f64, max_level: usize) -> usize {
    if scale >= 1.0 {
        return 0;
    }
    let inv = 1.0 / scale * (1.0 + 1e-9);
    let mut level = 0;
    while level < max_level && 2.0_f64.powi(level as i32 + 1) <= inv {
        level += 1;
    }
    level
}

/// Value at a column tap `x` and a row (offsets `r0`, `r1` into the plane, weight `wy` of the second row).
/// Non-finite neighbours are left out of the average (NaN when none is finite).
#[inline(always)]
fn sample(plane: &[f32], x: &Tap, r0: usize, r1: usize, wy: f32) -> f32 {
    let a = plane[r0 + x.i0];
    if x.w == 0.0 && wy == 0.0 {
        return a;
    }
    let b = plane[r0 + x.i1];
    let c = plane[r1 + x.i0];
    let d = plane[r1 + x.i1];
    if a.is_finite() && b.is_finite() && c.is_finite() && d.is_finite() {
        let top = a + (b - a) * x.w;
        let bottom = c + (d - c) * x.w;
        return top + (bottom - top) * wy;
    }
    let weights = [
        (1.0 - x.w) * (1.0 - wy),
        x.w * (1.0 - wy),
        (1.0 - x.w) * wy,
        x.w * wy,
    ];
    let (mut sum, mut total) = (0.0_f32, 0.0_f32);
    for (v, w) in [a, b, c, d].into_iter().zip(weights) {
        if v.is_finite() && w > 0.0 {
            sum += v * w;
            total += w;
        }
    }
    if total > 0.0 { sum / total } else { f32::NAN }
}

/// How the planes of the sampled level become grey or colour.
#[derive(Clone, Copy)]
enum Plan {
    Grey(usize),
    Rgb,
    Luminance,
}

fn fill_row(row: &mut [u8], xs: &[Tap], mut pixel: impl FnMut(&Tap) -> [u8; 3]) {
    for (out, tx) in row.as_chunks_mut::<4>().0.iter_mut().zip(xs) {
        if tx.inside {
            let [r, g, b] = pixel(tx);
            *out = [r, g, b, 255];
        }
    }
}

/// [`render_rgba`] with prebuilt stretch tables (one per plane of the image, see [`build_luts`]).
///
/// Below 100 % the finest pyramid level not finer than needed is sampled bilinearly: the output pixel then covers
/// between one and two level pixels, which averages without skipping any. From 100 % up level 0 is sampled with
/// nearest neighbour. Rows are rendered in parallel.
pub fn render_rgba_with(
    pyramid: &Pyramid,
    req: &ViewRequest,
    luts: &[StretchLut],
) -> Result<Vec<u8>, RenderError> {
    check_request(pyramid, req)?;
    let (out_w, out_h) = (req.out_w as usize, req.out_h as usize);
    if out_w == 0 || out_h == 0 {
        return Ok(Vec::new());
    }
    let planes_n = pyramid.base.planes.len();
    if luts.len() < planes_n {
        return Err(RenderError::MissingLut);
    }

    let smooth = req.scale < 1.0;
    let level = level_for_scale(req.scale, pyramid.coarse.len());
    let (planes, lw, lh) = pyramid.level(level);
    let factor = (1_u64 << level) as f64;
    let xs = axis_taps(
        req.x0,
        req.scale,
        req.out_w,
        pyramid.base.width,
        lw,
        factor,
        smooth,
    );
    let ys = axis_taps(
        req.y0,
        req.scale,
        req.out_h,
        pyramid.base.height,
        lh,
        factor,
        smooth,
    );

    let plan = match (planes_n, req.channel) {
        (1, _) => Plan::Grey(0),
        (_, ChannelView::Rgb) => Plan::Rgb,
        (_, ChannelView::Red) => Plan::Grey(0),
        (_, ChannelView::Green) => Plan::Grey(1),
        (_, ChannelView::Blue) => Plan::Grey(2),
        (_, ChannelView::Luminance) => Plan::Luminance,
    };
    let norm = &pyramid.norm;

    let mut out = vec![0_u8; out_w * out_h * 4];
    out.par_chunks_mut(out_w * 4)
        .zip(ys.par_iter())
        .for_each(|(row, ty)| {
            if !ty.inside {
                return;
            }
            let (r0, r1) = (ty.i0 * lw, ty.i1 * lw);
            let value =
                |c: usize, tx: &Tap| luts[c].map(norm.norm(sample(&planes[c], tx, r0, r1, ty.w)));
            match plan {
                Plan::Grey(c) => fill_row(row, &xs, |tx| {
                    let g = value(c, tx);
                    [g, g, g]
                }),
                Plan::Rgb => fill_row(row, &xs, |tx| [value(0, tx), value(1, tx), value(2, tx)]),
                Plan::Luminance => fill_row(row, &xs, |tx| {
                    let sum =
                        u16::from(value(0, tx)) + u16::from(value(1, tx)) + u16::from(value(2, tx));
                    let g = ((sum + 1) / 3) as u8;
                    [g, g, g]
                }),
            }
        });
    Ok(out)
}

/// Values of the pixel containing the image point `(x, y)` (level-0 coordinates), or `None` outside the image.
/// Scans the image for its display range when it holds floats; with a [`Pyramid`] use [`Pyramid::pixel_at`].
pub fn pixel_at(image: &Image, x: f64, y: f64) -> Option<PixelValue> {
    pixel_at_with(image, &Normaliser::new(image), x, y)
}

/// [`pixel_at`] with a prebuilt normaliser.
pub fn pixel_at_with(image: &Image, norm: &Normaliser, x: f64, y: f64) -> Option<PixelValue> {
    if !(x >= 0.0 && y >= 0.0 && x < image.width as f64 && y < image.height as f64) {
        return None;
    }
    let (ix, iy) = (x as usize, y as usize);
    let index = iy * image.width + ix;
    let raw = image
        .planes
        .iter()
        .map(|p| p.get(index).copied())
        .collect::<Option<Vec<f32>>>()?;
    let norm = raw.iter().map(|&v| norm.norm(v)).collect();
    Some(PixelValue {
        x: ix,
        y: iy,
        raw,
        norm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::{RawScale, SampleKind};

    fn raw(kind: SampleKind) -> RawScale {
        RawScale {
            kind,
            bzero: 0.0,
            bscale: 1.0,
        }
    }

    fn image(kind: SampleKind, w: usize, h: usize, planes: Vec<Vec<f32>>) -> Image {
        Image {
            width: w,
            height: h,
            planes,
            raw: raw(kind),
            cfa: None,
            nonlinear: false,
        }
    }

    /// 4x4 U8 image with distinct values 0, 16, ..., 240 (row-major).
    fn grid4() -> Arc<Image> {
        let plane = (0..16).map(|i| (i * 16) as f32).collect();
        Arc::new(image(SampleKind::U8, 4, 4, vec![plane]))
    }

    fn req(x0: f64, y0: f64, scale: f64, w: u32, h: u32, channel: ChannelView) -> ViewRequest {
        ViewRequest {
            x0,
            y0,
            scale,
            out_w: w,
            out_h: h,
            channel,
        }
    }

    /// Grey values (red channel) of an RGBA buffer.
    fn greys(rgba: &[u8]) -> Vec<u8> {
        rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect()
    }

    fn render(p: &Pyramid, r: &ViewRequest) -> Vec<u8> {
        render_rgba(p, r, &StretchParams::linear()).unwrap()
    }

    #[test]
    fn scale_one_reproduces_the_image() {
        let p = Pyramid::new(grid4());
        let out = render(&p, &req(0.0, 0.0, 1.0, 4, 4, ChannelView::Rgb));
        assert_eq!(out.len(), 4 * 4 * 4);
        let want: Vec<u8> = (0..16).map(|i| (i * 16) as u8).collect();
        assert_eq!(greys(&out), want);
        for px in out.as_chunks::<4>().0 {
            assert_eq!((px[0], px[1], px[2], px[3]), (px[0], px[0], px[0], 255));
        }
    }

    #[test]
    fn scale_two_replicates_every_pixel_two_by_two() {
        let p = Pyramid::new(grid4());
        let out = greys(&render(&p, &req(0.0, 0.0, 2.0, 8, 8, ChannelView::Rgb)));
        for j in 0..8 {
            for i in 0..8 {
                let want = (((j / 2) * 4 + i / 2) * 16) as u8;
                assert_eq!(out[j * 8 + i], want, "output pixel ({i}, {j})");
            }
        }
    }

    /// Output pixel (i, j) samples image point (x0 + (i + 0.5) / scale, ...): a pan of 1.5 image pixels at
    /// scale 2 moves the picture by 3 output pixels.
    #[test]
    fn origin_and_scale_map_output_pixels_to_image_points() {
        let p = Pyramid::new(grid4());
        // x0 = 1.5, y0 = 1.0, scale 2: output (0, 0) samples (1.75, 1.25) -> pixel (1, 1) = 80.
        let out = greys(&render(&p, &req(1.5, 1.0, 2.0, 4, 2, ChannelView::Rgb)));
        // Row 0 samples y = 1.25 and 1.75 -> image row 1; columns sample x = 1.75, 2.25, 2.75, 3.25 -> 1, 2, 2, 3.
        assert_eq!(&out[0..4], &[80, 96, 96, 112]);
        // Row 1 samples y = 1.75 -> still image row 1.
        assert_eq!(&out[4..8], &[80, 96, 96, 112]);
    }

    /// 0.5 shows the mean of every 2x2 block: (0 + 16 + 64 + 80) / 4 = 40, then 72, 168, 200.
    #[test]
    fn scale_half_averages_two_by_two_blocks() {
        let p = Pyramid::new(grid4());
        let out = greys(&render(&p, &req(0.0, 0.0, 0.5, 2, 2, ChannelView::Rgb)));
        assert_eq!(out, vec![40, 72, 168, 200]);
    }

    #[test]
    fn pixels_outside_the_image_are_transparent() {
        let p = Pyramid::new(grid4());
        // x0 = -2, y0 = -1: output columns 0, 1 are left of the image, row 0 is above it, columns 6, 7 are right.
        let out = render(&p, &req(-2.0, -1.0, 1.0, 8, 6, ChannelView::Rgb));
        for j in 0..6 {
            for i in 0..8 {
                let px = &out[(j * 8 + i) * 4..(j * 8 + i) * 4 + 4];
                let inside = (2..6).contains(&i) && (1..5).contains(&j);
                if inside {
                    let want = (((j - 1) * 4 + (i - 2)) * 16) as u8;
                    assert_eq!(px, &[want, want, want, 255], "({i}, {j})");
                } else {
                    assert_eq!(px, &[0, 0, 0, 0], "({i}, {j})");
                }
            }
        }
    }

    #[test]
    fn a_view_entirely_outside_is_fully_transparent() {
        let p = Pyramid::new(grid4());
        for scale in [1.0, 0.5, 3.0] {
            let out = render(&p, &req(100.0, 100.0, scale, 5, 5, ChannelView::Rgb));
            assert!(out.iter().all(|&b| b == 0), "scale {scale}");
        }
    }

    /// The edge of the image stays opaque at scale < 1 and the first pixel outside is transparent.
    #[test]
    fn the_border_at_reduced_scale_is_opaque_inside_and_transparent_outside() {
        let p = Pyramid::new(grid4());
        let out = render(&p, &req(-2.0, 0.0, 0.5, 5, 1, ChannelView::Rgb));
        // Output centres sample x = -1, 1, 3, 5, 7: only 1 and 3 lie inside [0, 4).
        let alpha: Vec<u8> = out.as_chunks::<4>().0.iter().map(|px| px[3]).collect();
        assert_eq!(alpha, vec![0, 255, 255, 0, 0]);
    }

    /// Alternating columns 0 / 200 average to 100 at every reduced scale; picking single pixels would not.
    #[test]
    fn reduced_scales_do_not_alias() {
        let (w, h) = (1200, 800);
        let plane: Vec<f32> = (0..w * h)
            .map(|i| if (i % w) % 2 == 0 { 0.0 } else { 200.0 })
            .collect();
        let p = Pyramid::new(Arc::new(image(SampleKind::U8, w, h, vec![plane])));
        for scale in [0.5, 0.3, 0.25, 0.1] {
            let out = greys(&render(
                &p,
                &req(100.0, 100.0, scale, 64, 48, ChannelView::Rgb),
            ));
            for (k, &v) in out.iter().enumerate() {
                assert!(
                    (i32::from(v) - 100).abs() <= 2,
                    "scale {scale}, output pixel {k}: {v}"
                );
            }
        }
    }

    #[test]
    fn pyramid_level_sizes_round_up_for_odd_dimensions() {
        assert_eq!(
            level_sizes(1001, 513),
            vec![(1001, 513), (501, 257), (251, 129)]
        );
        // The long edge decides: 300 > 256 gives one more level, and 1 is never halved below 1.
        assert_eq!(level_sizes(300, 3), vec![(300, 3), (150, 2)]);
        assert_eq!(level_sizes(256, 100), vec![(256, 100)]);
        assert_eq!(level_sizes(6248, 4176).len(), 6);
        assert_eq!(level_sizes(6248, 4176)[5], (196, 131));
        let p = Pyramid::new(Arc::new(image(
            SampleKind::F32,
            1001,
            513,
            vec![vec![1.0; 1001 * 513]],
        )));
        assert_eq!(p.level_count(), 3);
        assert_eq!(p.level_size(1), Some((501, 257)));
        assert_eq!(p.level_size(2), Some((251, 129)));
        assert_eq!(p.level_size(3), None);
    }

    /// 301 x 3: level 1 is 151 x 2 and its row 1 holds row 2 alone (200), not a mean with a missing row.
    #[test]
    fn pyramid_levels_are_box_means_with_partial_edge_blocks() {
        let (w, h) = (301, 3);
        let plane: Vec<f32> = (0..w * h).map(|i| (i / w) as f32 * 100.0).collect();
        let p = Pyramid::new(Arc::new(image(SampleKind::F32, w, h, vec![plane])));
        assert_eq!(p.level_size(1), Some((151, 2)));
        // Output centre (x, y) = (1.5, 2.5) samples level 1 at q_y = 0.75: 0.25 * mean(0, 100) + 0.75 * 200 = 162.5
        // of the display range 0..200, i.e. 255 * 162.5 / 200 = 207.2.
        let out = greys(&render(&p, &req(0.5, 1.5, 0.5, 1, 1, ChannelView::Rgb)));
        assert_eq!(out, vec![207]);
    }

    /// Review focus 4: the pyramid adds a third of level 0, never more than half, and shares level 0.
    #[test]
    fn pyramid_memory_is_bounded() {
        for (w, h) in [
            (1024, 768),
            (6248, 4176),
            (10_000, 6000),
            (257, 5000),
            (3, 3),
        ] {
            let sizes = level_sizes(w, h);
            let total: usize = sizes.iter().map(|(a, b)| a * b).sum();
            assert!(
                total * 2 <= w * h * 3,
                "{w}x{h}: {total} pixels in all levels vs {} in level 0",
                w * h
            );
        }
        let img = Arc::new(image(
            SampleKind::F32,
            2000,
            1500,
            vec![vec![0.5; 3_000_000]; 3],
        ));
        let p = Pyramid::new(Arc::clone(&img));
        assert!(Arc::ptr_eq(p.image(), &img), "level 0 must not be copied");
        assert_eq!(Arc::strong_count(&img), 2);
        assert_eq!(p.base_bytes(), 3 * 3_000_000 * 4);
        assert!(p.bytes() > p.base_bytes());
        assert!(
            p.bytes() * 2 <= p.base_bytes() * 3,
            "{} vs {}",
            p.bytes(),
            p.base_bytes()
        );
        // Three planes of 2000x1500 plus levels 1..3 (1000x750, 500x375, 250x188) of f32 values; level 0 is not owned.
        let coarse = 3 * (1000 * 750 + 500 * 375 + 250 * 188) * 4;
        assert_eq!(p.bytes(), p.base_bytes() + coarse);
    }

    fn rgb_pair() -> Arc<Image> {
        Arc::new(image(
            SampleKind::U8,
            2,
            1,
            vec![vec![255.0, 30.0], vec![0.0, 60.0], vec![0.0, 90.0]],
        ))
    }

    #[test]
    fn channel_views_of_a_colour_image() {
        let p = Pyramid::new(rgb_pair());
        let px = |view| {
            let out = render(&p, &req(0.0, 0.0, 1.0, 2, 1, view));
            [out[0..4].to_vec(), out[4..8].to_vec()]
        };
        assert_eq!(
            px(ChannelView::Rgb),
            [vec![255, 0, 0, 255], vec![30, 60, 90, 255]]
        );
        assert_eq!(
            px(ChannelView::Red),
            [vec![255, 255, 255, 255], vec![30, 30, 30, 255]]
        );
        assert_eq!(
            px(ChannelView::Green),
            [vec![0, 0, 0, 255], vec![60, 60, 60, 255]]
        );
        assert_eq!(
            px(ChannelView::Blue),
            [vec![0, 0, 0, 255], vec![90, 90, 90, 255]]
        );
        // Luminance is the mean of the three displayed channels: 255 / 3 = 85 and (30 + 60 + 90) / 3 = 60.
        assert_eq!(
            px(ChannelView::Luminance),
            [vec![85, 85, 85, 255], vec![60, 60, 60, 255]]
        );
    }

    #[test]
    fn every_view_of_a_mono_image_shows_the_single_channel() {
        let p = Pyramid::new(grid4());
        let rgb = render(&p, &req(0.0, 0.0, 1.0, 4, 4, ChannelView::Rgb));
        for view in [
            ChannelView::Red,
            ChannelView::Green,
            ChannelView::Blue,
            ChannelView::Luminance,
        ] {
            assert_eq!(render(&p, &req(0.0, 0.0, 1.0, 4, 4, view)), rgb, "{view:?}");
        }
    }

    /// An unlinked stretch uses the parameters of the channel that is shown.
    #[test]
    fn a_single_channel_view_uses_the_stretch_of_that_channel() {
        let img = Arc::new(image(SampleKind::U8, 1, 1, vec![vec![100.0]; 3]));
        let p = Pyramid::new(img);
        let mut params = StretchParams::linear();
        params.linked = false;
        params.black = [0.0, 0.5, 0.0];
        let r = |view| render_rgba(&p, &req(0.0, 0.0, 1.0, 1, 1, view), &params).unwrap()[0];
        assert_eq!(r(ChannelView::Red), 100);
        assert_eq!(r(ChannelView::Green), 0);
        assert_eq!(r(ChannelView::Blue), 100);
    }

    #[test]
    fn the_stretch_is_applied_and_non_finite_values_render_black() {
        let img = Arc::new(image(
            SampleKind::U8,
            3,
            1,
            vec![vec![f32::NAN, 100.0, 200.0]],
        ));
        let p = Pyramid::new(img);
        let mut params = StretchParams::linear();
        // Black point 100 / 255, white point 200 / 255: 100 -> 0, 200 -> 255.
        params.black = [100.0 / 255.0; 3];
        params.white = [200.0 / 255.0; 3];
        let out = render_rgba(&p, &req(0.0, 0.0, 1.0, 3, 1, ChannelView::Rgb), &params).unwrap();
        assert_eq!(&out[0..4], &[0, 0, 0, 255]);
        assert_eq!(&out[4..8], &[0, 0, 0, 255]);
        assert_eq!(&out[8..12], &[255, 255, 255, 255]);
    }

    /// Review focus 2: float data in ADU is shown against its maximum, not clipped to white.
    #[test]
    fn float_data_above_one_is_not_clipped() {
        let img = Arc::new(image(
            SampleKind::F32,
            3,
            1,
            vec![vec![0.0, 24000.0, 48000.0]],
        ));
        let p = Pyramid::new(img);
        let out = greys(&render(&p, &req(0.0, 0.0, 1.0, 3, 1, ChannelView::Rgb)));
        assert_eq!(out, vec![0, 128, 255]);
    }

    #[test]
    fn invalid_requests_are_rejected() {
        let p = Pyramid::new(grid4());
        let ok = req(0.0, 0.0, 1.0, 4, 4, ChannelView::Rgb);
        let run = |r: ViewRequest| render_rgba(&p, &r, &StretchParams::linear());
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                run(ViewRequest { scale, ..ok }),
                Err(RenderError::InvalidScale),
                "scale {scale}"
            );
        }
        assert_eq!(
            run(ViewRequest { x0: f64::NAN, ..ok }),
            Err(RenderError::InvalidOrigin)
        );
        assert_eq!(
            run(ViewRequest {
                y0: f64::INFINITY,
                ..ok
            }),
            Err(RenderError::InvalidOrigin)
        );
        // 8001 x 8001 = 64 016 001 pixels, rejected before any allocation.
        assert_eq!(
            run(ViewRequest {
                out_w: 8001,
                out_h: 8001,
                ..ok
            }),
            Err(RenderError::TooLarge)
        );
        assert_eq!(run(ViewRequest { out_w: 0, ..ok }), Ok(Vec::new()));
        assert_eq!(run(ViewRequest { out_h: 0, ..ok }), Ok(Vec::new()));
    }

    #[test]
    fn a_missing_lut_and_an_inconsistent_image_are_errors() {
        let p = Pyramid::new(rgb_pair());
        let r = req(0.0, 0.0, 1.0, 2, 1, ChannelView::Rgb);
        let lut = StretchLut::new(&StretchParams::linear(), 0);
        assert_eq!(
            render_rgba_with(&p, &r, std::slice::from_ref(&lut)),
            Err(RenderError::MissingLut)
        );
        assert!(render_rgba_with(&p, &r, &[lut.clone(), lut.clone(), lut]).is_ok());
        let broken = Pyramid::new(Arc::new(image(SampleKind::U8, 4, 4, vec![vec![0.0; 5]])));
        assert_eq!(
            render_rgba(
                &broken,
                &req(0.0, 0.0, 1.0, 2, 2, ChannelView::Rgb),
                &StretchParams::linear()
            ),
            Err(RenderError::InvalidImage)
        );
        let none = Pyramid::new(Arc::new(image(SampleKind::U8, 4, 4, vec![])));
        assert_eq!(none.level_count(), 1);
        assert!(
            render_rgba(
                &none,
                &req(0.0, 0.0, 1.0, 2, 2, ChannelView::Rgb),
                &StretchParams::linear()
            )
            .is_err()
        );
    }

    /// Review focus 1: the read-out of 16-bit data shows the camera ADU (BZERO 32768), not a negative number.
    #[test]
    fn pixel_at_returns_physical_and_normalised_values() {
        let img = Image {
            width: 3,
            height: 2,
            planes: vec![vec![0.0, 40000.0, 65535.0, 1.0, 2.0, 3.0]],
            raw: RawScale {
                kind: SampleKind::I16,
                bzero: 32768.0,
                bscale: 1.0,
            },
            cfa: None,
            nonlinear: false,
        };
        let v = pixel_at(&img, 1.9, 0.2).unwrap();
        assert_eq!((v.x, v.y), (1, 0));
        assert_eq!(v.raw, vec![40000.0]);
        assert!((v.norm[0] - 40000.0 / 65535.0).abs() < 1e-6);
        let v = pixel_at(&img, 2.0, 1.99).unwrap();
        assert_eq!((v.x, v.y, v.raw[0]), (2, 1, 3.0));
        // Bounds: 0 is inside, negative, width / height and NaN are not.
        assert!(pixel_at(&img, 0.0, 0.0).is_some());
        assert!(pixel_at(&img, -0.1, 0.0).is_none());
        assert!(pixel_at(&img, 0.0, -0.5).is_none());
        assert!(pixel_at(&img, 3.0, 0.0).is_none());
        assert!(pixel_at(&img, 0.0, 2.0).is_none());
        assert!(pixel_at(&img, f64::NAN, 0.0).is_none());
        assert!(pixel_at(&img, 0.0, f64::INFINITY).is_none());
    }

    #[test]
    fn pixel_at_of_a_colour_image_lists_every_channel() {
        let p = Pyramid::new(rgb_pair());
        let v = p.pixel_at(1.5, 0.5).unwrap();
        assert_eq!((v.x, v.y), (1, 0));
        assert_eq!(v.raw, vec![30.0, 60.0, 90.0]);
        assert_eq!(v.norm.len(), 3);
        assert!((v.norm[2] - 90.0 / 255.0).abs() < 1e-6);
        // A non-finite value reads out as NaN, not as a number.
        let nan = image(SampleKind::F32, 1, 1, vec![vec![f32::NAN]]);
        let v = pixel_at(&nan, 0.0, 0.0).unwrap();
        assert!(v.raw[0].is_nan() && v.norm[0].is_nan());
    }

    /// The pixel under the cursor is the pixel that was drawn there.
    #[test]
    fn pixel_at_agrees_with_the_rendered_pixel() {
        let img = grid4();
        let p = Pyramid::new(Arc::clone(&img));
        let (x0, y0, scale) = (0.75, 0.5, 3.0);
        let out = greys(&render(&p, &req(x0, y0, scale, 9, 8, ChannelView::Rgb)));
        for j in 0..8 {
            for i in 0..9 {
                let (ix, iy) = (x0 + (i as f64 + 0.5) / scale, y0 + (j as f64 + 0.5) / scale);
                match pixel_at(&img, ix, iy) {
                    Some(v) => assert_eq!(f32::from(out[j * 9 + i]), v.raw[0], "({i}, {j})"),
                    None => assert_eq!(out[j * 9 + i], 0),
                }
            }
        }
    }

    /// Release timing of the whole path to the first picture of a 26 MP 16-bit image (SIDSHOW-9 acceptance):
    /// `cargo test --release -p show-core -- --ignored --nocapture first_picture`.
    #[test]
    #[ignore = "timing test, run in release mode"]
    fn first_picture_of_a_26_megapixel_image_in_under_a_second() {
        use crate::stats::channel_stats;
        use crate::stretch::auto_stf;
        use std::time::Instant;

        let (w, h) = (6248_usize, 4176_usize);
        // Synthetic sky: a faint gradient plus noise from a cheap integer hash, U16 camera counts.
        let plane: Vec<f32> = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let hash = (i as u32).wrapping_mul(2_654_435_761) >> 22;
                (1500 + (i % w) / 40 + hash as usize) as f32
            })
            .collect();
        let image = Arc::new(image(SampleKind::U16, w, h, vec![plane]));

        let t0 = Instant::now();
        let pyramid = Pyramid::new(Arc::clone(&image));
        let t_pyramid = t0.elapsed();
        let t1 = Instant::now();
        let stats = channel_stats(&image);
        let t_stats = t1.elapsed();
        let t2 = Instant::now();
        let params = auto_stf(&stats, true);
        let t_stf = t2.elapsed();
        // Fit into 2560 x 1440: the whole image at scale min(2560 / 6248, 1440 / 4176).
        let scale = (2560.0 / w as f64).min(1440.0 / h as f64);
        let t3 = Instant::now();
        let out = render_rgba(
            &pyramid,
            &req(0.0, 0.0, scale, 2560, 1440, ChannelView::Rgb),
            &params,
        )
        .unwrap();
        let t_render = t3.elapsed();
        let total = t0.elapsed();
        // A second render with the same tables, as on every zoom or pan.
        let luts = build_luts(&pyramid, &params);
        let t4 = Instant::now();
        let again = render_rgba_with(
            &pyramid,
            &req(1000.0, 800.0, 1.0, 2560, 1440, ChannelView::Rgb),
            &luts,
        )
        .unwrap();
        let t_zoom = t4.elapsed();
        println!(
            "pyramid {t_pyramid:?} | stats {t_stats:?} | auto-STF {t_stf:?} | fit render {t_render:?} | \
             total {total:?} | 100 % render with ready tables {t_zoom:?} | {} levels, {} MB pyramid",
            pyramid.level_count(),
            pyramid.bytes() / 1_000_000
        );
        assert_eq!(out.len(), 2560 * 1440 * 4);
        assert_eq!(again.len(), 2560 * 1440 * 4);
        if !cfg!(debug_assertions) {
            assert!(total.as_millis() < 1000, "{total:?}");
        }
    }
}
