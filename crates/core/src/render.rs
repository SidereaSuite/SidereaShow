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
/// Largest accepted output width or height (the per-axis sample tables are sized by it).
pub const MAX_OUTPUT_EDGE: u32 = 32_768;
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
    #[error("The requested view is larger than 64 million pixels or wider than 32768 pixels.")]
    TooLarge,
    #[error("The image has no usable pixel data.")]
    InvalidImage,
    #[error("There is no stretch table for every channel of the image.")]
    MissingLut,
    #[error("There is not enough memory to draw the image.")]
    OutOfMemory,
}

/// A zeroed buffer of `len` bytes.
///
/// An allocation that fails is an error the window shows, not an abort of the app (the export asks for a buffer of the size of the
/// image, up to 256 MB).
fn zeroed<T: Clone + Default>(len: usize) -> Result<Vec<T>, RenderError> {
    crate::alloc::zeroed(len).map_err(|_| RenderError::OutOfMemory)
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

/// Halves every plane by a 2×2 box mean, rows in parallel. The planes of the level are allocated fallibly: a pyramid that does not
/// fit in memory is an error the window shows, not an abort of the app.
fn halve(planes: &[Vec<f32>], width: usize, height: usize) -> Result<Level, RenderError> {
    let (nw, nh) = (width.div_ceil(2), height.div_ceil(2));
    let len = nw.checked_mul(nh).ok_or(RenderError::OutOfMemory)?;
    let planes = planes
        .iter()
        .map(|src| {
            let mut dst = zeroed::<f32>(len)?;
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
            Ok(dst)
        })
        .collect::<Result<Vec<_>, RenderError>>()?;
    Ok(Level {
        width: nw,
        height: nh,
        planes,
    })
}

impl Pyramid {
    /// Builds the coarser levels in parallel. Level 0 is `image` itself. Fails with [`RenderError::OutOfMemory`] when a level cannot
    /// be allocated.
    pub fn new(image: Arc<Image>) -> Result<Pyramid, RenderError> {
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
                    Some(l) => halve(&l.planes, l.width, l.height)?,
                    None => halve(&image.planes, image.width, image.height)?,
                };
                coarse.push(next);
            }
        }
        Ok(Pyramid {
            base: image,
            coarse,
            norm,
            valid,
        })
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
///
/// Hidden from the docs: only tests call it, the app goes through the other paths of this crate.
#[doc(hidden)]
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
    if req.out_w > MAX_OUTPUT_EDGE
        || req.out_h > MAX_OUTPUT_EDGE
        || u64::from(req.out_w) * u64::from(req.out_h) > MAX_OUTPUT_PIXELS
    {
        return Err(RenderError::TooLarge);
    }
    if !pyramid.valid {
        return Err(RenderError::InvalidImage);
    }
    Ok(())
}

/// The source pixels (index in the sampled level, weight) that make up one output pixel along one axis. Empty:
/// the output pixel lies outside the image. The weights of a non-empty tap sum to 1.
#[derive(Clone, Copy)]
struct AxisTap {
    first: usize,
    len: usize,
}

struct Axis {
    taps: Vec<AxisTap>,
    entries: Vec<(usize, f32)>,
}

impl Axis {
    fn entries(&self, tap: AxisTap) -> &[(usize, f32)] {
        &self.entries[tap.first..tap.first + tap.len]
    }
}

/// Overlaps shorter than this (in level-0 pixels) are floating point noise at the edge of a footprint.
const MIN_OVERLAP: f64 = 1e-9;

/// Taps for `n` output pixels along one axis. `dim` is the level-0 size, `level_dim` the size of the level that is
/// sampled, `factor` the level-0 pixels per level pixel. With `area`, every output pixel averages the level pixels
/// under its footprint `[p - 0.5 / scale, p + 0.5 / scale]` (clipped to the image), each weighted by the length of
/// its overlap with the footprint (a level pixel covers `factor` level-0 pixels, the last one fewer). Without, it is
/// the single level pixel containing the point `p` (nearest neighbour).
fn build_axis(
    origin: f64,
    scale: f64,
    n: u32,
    dim: usize,
    level_dim: usize,
    factor: f64,
    area: bool,
) -> Axis {
    let mut taps = Vec::with_capacity(n as usize);
    let mut entries: Vec<(usize, f32)> = Vec::new();
    let (extent, half, last) = (dim as f64, 0.5 / scale, level_dim - 1);
    for k in 0..n {
        let p = origin + (f64::from(k) + 0.5) / scale;
        let first = entries.len();
        if !(p >= 0.0 && p < extent) {
            taps.push(AxisTap { first, len: 0 });
            continue;
        }
        if area {
            let (lo, hi) = ((p - half).max(0.0), (p + half).min(extent));
            let from = ((lo / factor) as usize).min(last);
            let to = ((hi / factor).ceil() as usize).clamp(from + 1, level_dim);
            let mut total = 0.0_f64;
            for j in from..to {
                let overlap = hi.min((j + 1) as f64 * factor) - lo.max(j as f64 * factor);
                if overlap > MIN_OVERLAP {
                    entries.push((j, overlap as f32));
                    total += overlap;
                }
            }
            if entries.len() == first {
                entries.push((from, 1.0));
            } else {
                let inv = (1.0 / total) as f32;
                entries[first..].iter_mut().for_each(|e| e.1 *= inv);
            }
        } else {
            entries.push(((p as usize).min(last), 1.0));
        }
        taps.push(AxisTap {
            first,
            len: entries.len() - first,
        });
    }
    Axis { taps, entries }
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

/// Weighted mean of the source pixels under one output pixel (`xs` columns, `ys` rows of a plane `width` wide).
/// Non-finite pixels are left out and the remaining weights renormalised (NaN when none is finite).
#[inline(always)]
fn sample(plane: &[f32], width: usize, xs: &[(usize, f32)], ys: &[(usize, f32)]) -> f32 {
    if let ([(x, _)], [(y, _)]) = (xs, ys) {
        return plane[y * width + x];
    }
    let (mut sum, mut total) = (0.0_f32, 0.0_f32);
    for &(y, wy) in ys {
        let row = &plane[y * width..(y + 1) * width];
        for &(x, wx) in xs {
            let v = row[x];
            if v.is_finite() {
                let w = wx * wy;
                sum += v * w;
                total += w;
            }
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

fn fill_row(row: &mut [u8], xs: &Axis, mut pixel: impl FnMut(&[(usize, f32)]) -> [u8; 3]) {
    for (out, &tap) in row.as_chunks_mut::<4>().0.iter_mut().zip(&xs.taps) {
        if tap.len > 0 {
            let [r, g, b] = pixel(xs.entries(tap));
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

    let area = req.scale < 1.0;
    let level = level_for_scale(req.scale, pyramid.coarse.len());
    let (planes, lw, lh) = pyramid.level(level);
    let factor = (1_u64 << level) as f64;
    let (base_w, base_h) = (pyramid.base.width, pyramid.base.height);
    let xs = build_axis(req.x0, req.scale, req.out_w, base_w, lw, factor, area);
    let ys = build_axis(req.y0, req.scale, req.out_h, base_h, lh, factor, area);

    let plan = match (planes_n, req.channel) {
        (1, _) => Plan::Grey(0),
        (_, ChannelView::Rgb) => Plan::Rgb,
        (_, ChannelView::Red) => Plan::Grey(0),
        (_, ChannelView::Green) => Plan::Grey(1),
        (_, ChannelView::Blue) => Plan::Grey(2),
        (_, ChannelView::Luminance) => Plan::Luminance,
    };
    let norm = &pyramid.norm;

    let mut out = zeroed(out_w * out_h * 4)?;
    out.par_chunks_mut(out_w * 4)
        .zip(ys.taps.par_iter())
        .for_each(|(row, &ty)| {
            if ty.len == 0 {
                return;
            }
            let rows = ys.entries(ty);
            let value = |c: usize, cols: &[(usize, f32)]| {
                luts[c].map(norm.norm(sample(&planes[c], lw, cols, rows)))
            };
            match plan {
                Plan::Grey(c) => fill_row(row, &xs, |cols| {
                    let g = value(c, cols);
                    [g, g, g]
                }),
                Plan::Rgb => fill_row(row, &xs, |cols| {
                    [value(0, cols), value(1, cols), value(2, cols)]
                }),
                Plan::Luminance => fill_row(row, &xs, |cols| {
                    let sum = u16::from(value(0, cols))
                        + u16::from(value(1, cols))
                        + u16::from(value(2, cols));
                    let g = ((sum + 1) / 3) as u8;
                    [g, g, g]
                }),
            }
        });
    Ok(out)
}

/// Slow for float images (scans every pixel for the display range): use [`Pyramid::pixel_at`] for mouse moves.
/// Values of the pixel containing the image point `(x, y)` (level-0 coordinates), or `None` outside the image.
///
/// Hidden from the docs: only tests call it, the app goes through the other paths of this crate.
#[doc(hidden)]
pub fn pixel_at(image: &Image, x: f64, y: f64) -> Option<PixelValue> {
    pixel_at_with(image, &Normaliser::new(image), x, y)
}

/// [`pixel_at`] with a prebuilt normaliser.
pub fn pixel_at_with(image: &Image, norm: &Normaliser, x: f64, y: f64) -> Option<PixelValue> {
    if image.planes.is_empty()
        || !(x >= 0.0 && y >= 0.0 && x < image.width as f64 && y < image.height as f64)
    {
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
    /// A level whose size cannot be allocated is an error, not an abort (the sizes are claimed, the planes are tiny).
    #[test]
    fn a_pyramid_level_that_cannot_be_allocated_is_an_error_not_an_abort() {
        let src = vec![vec![0.0_f32; 4]];
        assert!(matches!(
            halve(&src, usize::MAX / 4, usize::MAX / 4),
            Err(RenderError::OutOfMemory)
        ));
        assert!(matches!(
            halve(&src, usize::MAX / 2, 4),
            Err(RenderError::OutOfMemory)
        ));
        let level = halve(&src, 2, 2).expect("a 2x2 image halves");
        assert_eq!((level.width, level.height), (1, 1));
    }

    #[test]
    fn a_buffer_that_cannot_be_allocated_is_an_error_not_an_abort() {
        assert_eq!(
            super::zeroed::<u8>(usize::MAX / 2),
            Err(RenderError::OutOfMemory)
        );
        assert_eq!(super::zeroed::<u8>(16).unwrap(), vec![0_u8; 16]);
    }

    use super::*;
    use crate::image::{RawScale, SampleKind};

    fn pyramid(image: Arc<Image>) -> Pyramid {
        Pyramid::new(image).expect("the pyramid fits in memory")
    }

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
        let p = pyramid(grid4());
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
        let p = pyramid(grid4());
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
        let p = pyramid(grid4());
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
        let p = pyramid(grid4());
        let out = greys(&render(&p, &req(0.0, 0.0, 0.5, 2, 2, ChannelView::Rgb)));
        assert_eq!(out, vec![40, 72, 168, 200]);
    }

    #[test]
    fn pixels_outside_the_image_are_transparent() {
        let p = pyramid(grid4());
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
        let p = pyramid(grid4());
        for scale in [1.0, 0.5, 3.0] {
            let out = render(&p, &req(100.0, 100.0, scale, 5, 5, ChannelView::Rgb));
            assert!(out.iter().all(|&b| b == 0), "scale {scale}");
        }
    }

    /// The edge of the image stays opaque at scale < 1 and the first pixel outside is transparent.
    #[test]
    fn the_border_at_reduced_scale_is_opaque_inside_and_transparent_outside() {
        let p = pyramid(grid4());
        let out = render(&p, &req(-2.0, 0.0, 0.5, 5, 1, ChannelView::Rgb));
        // Output centres sample x = -1, 1, 3, 5, 7: only 1 and 3 lie inside [0, 4).
        let alpha: Vec<u8> = out.as_chunks::<4>().0.iter().map(|px| px[3]).collect();
        assert_eq!(alpha, vec![0, 255, 255, 0, 0]);
    }

    /// Alternating columns 0 / 200 average to 100 at every reduced scale; picking single pixels would not.
    #[test]
    fn reduced_scales_do_not_alias() {
        let p = stripes(1200, 800);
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
        let p = pyramid(Arc::new(image(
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
        let p = pyramid(Arc::new(image(SampleKind::F32, w, h, vec![plane])));
        assert_eq!(p.level_size(1), Some((151, 2)));
        // Output centre (1.5, 2.5), footprint rows 1.5..3 (clipped to the image): level pixel row 0 (mean(0, 100) = 50)
        // overlaps 0.5, row 1 (the single row 200) overlaps 1 -> (0.5 * 50 + 1 * 200) / 1.5 = 150 of the display range
        // 0..200, i.e. 255 * 150 / 200 = 191.25.
        let out = greys(&render(&p, &req(0.5, 1.5, 0.5, 1, 1, ChannelView::Rgb)));
        assert_eq!(out, vec![191]);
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
        let p = pyramid(Arc::clone(&img));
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
        let p = pyramid(rgb_pair());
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
        let p = pyramid(grid4());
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
        let p = pyramid(img);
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
        let p = pyramid(img);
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
        let p = pyramid(img);
        let out = greys(&render(&p, &req(0.0, 0.0, 1.0, 3, 1, ChannelView::Rgb)));
        assert_eq!(out, vec![0, 128, 255]);
    }

    #[test]
    fn invalid_requests_are_rejected() {
        let p = pyramid(grid4());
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
        let p = pyramid(rgb_pair());
        let r = req(0.0, 0.0, 1.0, 2, 1, ChannelView::Rgb);
        let lut = StretchLut::new(&StretchParams::linear(), 0);
        assert_eq!(
            render_rgba_with(&p, &r, std::slice::from_ref(&lut)),
            Err(RenderError::MissingLut)
        );
        assert!(render_rgba_with(&p, &r, &[lut.clone(), lut.clone(), lut]).is_ok());
        let broken = pyramid(Arc::new(image(SampleKind::U8, 4, 4, vec![vec![0.0; 5]])));
        assert_eq!(
            render_rgba(
                &broken,
                &req(0.0, 0.0, 1.0, 2, 2, ChannelView::Rgb),
                &StretchParams::linear()
            ),
            Err(RenderError::InvalidImage)
        );
        let none = pyramid(Arc::new(image(SampleKind::U8, 4, 4, vec![])));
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
        let p = pyramid(rgb_pair());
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
        let p = pyramid(Arc::clone(&img));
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

    fn stripes(w: usize, h: usize) -> Pyramid {
        let plane: Vec<f32> = (0..w * h)
            .map(|i| {
                if (i % w).is_multiple_of(2) {
                    0.0
                } else {
                    200.0
                }
            })
            .collect();
        pyramid(Arc::new(image(SampleKind::U8, w, h, vec![plane])))
    }

    /// Between 50 % and 100 % the output pixel covers 1 to 2 source pixels. An area-weighted box over that footprint
    /// has no phase in which a column is skipped. A box wider than one stripe cannot be flat on 1-pixel stripes: the
    /// darkest window holds one dark column plus the rest bright, e.g. at 70 % (footprint 1.43) `0.43 * 200 / 1.43 = 60`,
    /// i.e. at most 40 away from the mean 100. The old 2-tap bilinear reached 14 and 186 here.
    #[test]
    fn scales_between_half_and_full_do_not_skip_pixels() {
        let p = stripes(1200, 800);
        for (scale, max_dev) in [(0.7, 41), (0.6, 22)] {
            for x0 in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let out = greys(&render(
                    &p,
                    &req(100.0 + x0, 100.0, scale, 96, 8, ChannelView::Rgb),
                ));
                for (k, &v) in out.iter().enumerate() {
                    assert!(
                        (i32::from(v) - 100).abs() <= max_dev,
                        "scale {scale}, x0 {x0}, output pixel {k}: {v}"
                    );
                }
            }
        }
    }

    /// Just below 50 % the footprint is just under two source pixels: every phase averages one even and one odd column.
    #[test]
    fn a_scale_just_above_half_is_flat_in_every_phase() {
        let p = stripes(1200, 800);
        for x0 in [0.0, 0.5, 0.9, 1.3] {
            let out = greys(&render(
                &p,
                &req(100.0 + x0, 100.0, 0.5001, 64, 4, ChannelView::Rgb),
            ));
            for (k, &v) in out.iter().enumerate() {
                assert!(
                    (i32::from(v) - 100).abs() <= 2,
                    "x0 {x0}, output pixel {k}: {v}"
                );
            }
        }
    }

    /// 4x4 grid at 50 %, origin (1, 0): output centre (2, 1), footprint x 1..3, y 0..2 -> pixels 16, 32, 80, 96.
    /// Origin (0.5, 0): centre (1.5, 1), footprint x 0.5..2.5 (weights 1/4, 1/2, 1/4), y 0..2 -> 32, 48, 64 columns.
    #[test]
    fn a_fractional_origin_below_full_scale_weights_by_area() {
        let p = pyramid(grid4());
        let one = |x0, y0| greys(&render(&p, &req(x0, y0, 0.5, 1, 1, ChannelView::Rgb)))[0];
        assert_eq!(one(1.0, 0.0), 56);
        assert_eq!(one(0.5, 0.0), 48);
        // Origin (0.5, 0.25): footprint x 0.5..2.5, y 0.25..2.25 -> weights 1/4 : 1/2 : 1/4 over columns 0..2 and
        // 3/8 : 1/2 : 1/8 over rows 0..2; summed directly.
        let (xs, ys) = (
            [(0, 0.25), (1, 0.5), (2, 0.25)],
            [(0, 0.375), (1, 0.5), (2, 0.125)],
        );
        let want: f64 = ys
            .iter()
            .flat_map(|&(y, wy)| {
                xs.iter()
                    .map(move |&(x, wx)| wx * wy * (16 * (4 * y + x)) as f64)
            })
            .sum();
        assert_eq!(one(0.5, 0.25), want.round() as u8);
    }

    #[test]
    fn a_colour_image_below_full_scale_goes_through_the_pyramid() {
        let img = Arc::new(image(
            SampleKind::U8,
            600,
            400,
            vec![
                vec![50.0; 240_000],
                vec![100.0; 240_000],
                vec![150.0; 240_000],
            ],
        ));
        let p = pyramid(img);
        assert!(p.level_count() > 1);
        for scale in [0.7, 0.3] {
            let out = render(&p, &req(10.0, 10.0, scale, 20, 10, ChannelView::Rgb));
            for px in out.as_chunks::<4>().0 {
                assert_eq!(px, &[50, 100, 150, 255], "scale {scale}");
            }
        }
    }

    /// Image 301 wide (odd): level 1 is 151 wide and its last pixel is column 300 alone. Origin 1, scale 0.5: output
    /// pixel 149 has its centre at 300 and covers 299..301 -> weights 1/2 : 1/2 of level pixels 149 (mean of columns
    /// 298, 299 = 298.5) and 150 (column 300) = 299.25 of 0..300 -> 254. Pixel 150 has its centre at 302, outside.
    #[test]
    fn the_last_column_of_an_odd_image_is_rendered_at_reduced_scale() {
        let (w, h) = (301, 3);
        let plane: Vec<f32> = (0..w * h).map(|i| (i % w) as f32).collect();
        let p = pyramid(Arc::new(image(SampleKind::F32, w, h, vec![plane])));
        let out = render(&p, &req(1.0, 0.0, 0.5, 152, 1, ChannelView::Rgb));
        let px = out.as_chunks::<4>().0;
        assert_eq!((px[149][0], px[149][3]), (254, 255));
        assert_eq!(px[150][3], 0);
        assert_eq!(px[151][3], 0);
    }

    #[test]
    fn luminance_treats_a_non_finite_channel_as_black() {
        let img = Arc::new(image(
            SampleKind::U8,
            1,
            1,
            vec![vec![90.0], vec![f32::NAN], vec![30.0]],
        ));
        let p = pyramid(img);
        let out = render(&p, &req(0.0, 0.0, 1.0, 1, 1, ChannelView::Luminance));
        assert_eq!(out, vec![40, 40, 40, 255]);
    }

    #[test]
    fn absurdly_long_edges_are_rejected_before_any_allocation() {
        let p = pyramid(grid4());
        let long = |w, h| {
            render_rgba(
                &p,
                &req(0.0, 0.0, 1.0, w, h, ChannelView::Rgb),
                &StretchParams::linear(),
            )
        };
        assert_eq!(long(64_000_000, 1), Err(RenderError::TooLarge));
        assert_eq!(long(1, 40_000), Err(RenderError::TooLarge));
        assert!(long(32_768, 1).is_ok());
    }

    #[test]
    fn pixel_at_of_an_image_without_planes_is_none() {
        let empty = image(SampleKind::U8, 2, 2, vec![]);
        assert!(pixel_at(&empty, 0.5, 0.5).is_none());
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
        let pyramid = pyramid(Arc::clone(&image));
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
