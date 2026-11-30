//! Thumbnails of the files of the folder: the finished ones (LRU) and the queue of those still to make.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;
use show_core::{
    BayerPattern, ChannelView, Image, Normaliser, Pyramid, RawScale, SampleKind, StretchMode,
    StretchParams, ViewRequest, auto_stf, build_luts, channel_stats_with, default_params,
    render_rgba_with,
};

use crate::cache::FileStamp;
use crate::lru::Lru;
use crate::{Loaded, SessionError, first_image_hdu};

/// A small RGBA preview (opaque, top row first), auto-stretched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Where the thumbnail of a file stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThumbStatus {
    /// Not made (yet); ask for it with `request_thumbnails`.
    Pending,
    Ready(Arc<Thumb>),
    /// The file could not be read; the text is what the window can show.
    Failed(String),
    /// The folder changed since the caller learnt its folder generation, or there is no such index: nothing to show; ask for the
    /// folder again.
    Stale,
}

/// Why a thumbnail could not be made. A `transient` failure (the file could not be read, as opposed to its content being bad) is
/// tried again when the thumbnail is requested again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbFailure {
    pub message: String,
    pub transient: bool,
}

enum Made {
    Ready(Arc<Thumb>),
    Failed(ThumbFailure),
}

struct Entry {
    /// The file as it was when the thumbnail was made; `None` when it could not even be looked at.
    stamp: Option<FileStamp>,
    made: Made,
}

impl Entry {
    fn is_transient_failure(&self) -> bool {
        matches!(&self.made, Made::Failed(f) if f.transient)
    }
}

pub struct ThumbStore {
    done: Lru<PathBuf, Entry>,
    capacity: usize,
    /// Files to make, next one first.
    queue: VecDeque<PathBuf>,
}

/// Requests that are not served yet are kept, but not without bound: as many as the thumbnails the store keeps, since a result that is
/// older than that many newer ones is gone before anybody looks at it.
const QUEUE_LIMIT: usize = 512;

impl ThumbStore {
    pub fn new(capacity: usize) -> ThumbStore {
        ThumbStore {
            done: Lru::new(),
            capacity: capacity.max(1),
            queue: VecDeque::new(),
        }
    }

    pub fn status(&mut self, path: &Path) -> ThumbStatus {
        match self.done.get(&path.to_path_buf()) {
            None => ThumbStatus::Pending,
            Some(Entry {
                made: Made::Ready(thumb),
                ..
            }) => ThumbStatus::Ready(Arc::clone(thumb)),
            Some(Entry {
                made: Made::Failed(failure),
                ..
            }) => ThumbStatus::Failed(failure.message.clone()),
        }
    }

    /// True when a thumbnail (or a failure of its content) of this file as it is now exists. A transient failure never counts.
    pub fn is_current(&self, path: &Path, stamp: Option<&FileStamp>) -> bool {
        self.done.peek(&path.to_path_buf()).is_some_and(|e| {
            e.stamp.is_some() && e.stamp.as_ref() == stamp && !e.is_transient_failure()
        })
    }

    /// Forgets the thumbnail of a file that changed since it was made.
    pub fn drop_if_stale(&mut self, path: &Path, stamp: &FileStamp) {
        let key = path.to_path_buf();
        if self
            .done
            .peek(&key)
            .is_some_and(|e| e.stamp.as_ref() != Some(stamp))
        {
            self.done.remove(&key);
        }
    }

    pub fn put(
        &mut self,
        path: &Path,
        stamp: Option<FileStamp>,
        result: Result<Thumb, ThumbFailure>,
    ) {
        let made = match result {
            Ok(thumb) => Made::Ready(Arc::new(thumb)),
            Err(failure) => Made::Failed(failure),
        };
        self.done.insert(path.to_path_buf(), Entry { stamp, made });
        while self.done.len() > self.capacity {
            match self.done.oldest_where(|_, _| true) {
                Some(oldest) => {
                    self.done.remove(&oldest);
                }
                None => break,
            }
        }
    }

    /// Puts `paths` (in the given order) in front of everything already waiting. What is done already is not queued again, except a
    /// transient failure.
    pub fn request(&mut self, paths: Vec<PathBuf>) {
        let wanted: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| {
                self.done
                    .peek(p)
                    .is_none_or(|entry| entry.is_transient_failure())
            })
            .collect();
        let listed: HashSet<&PathBuf> = wanted.iter().collect();
        let mut queue: VecDeque<PathBuf> = wanted.iter().cloned().collect();
        queue.extend(self.queue.drain(..).filter(|p| !listed.contains(p)));
        queue.truncate(QUEUE_LIMIT);
        self.queue = queue;
    }

    /// Forgets what is still to be made (the folder changed); finished thumbnails stay.
    pub fn clear_queue(&mut self) {
        self.queue.clear();
    }

    pub fn next_to_make(&mut self) -> Option<PathBuf> {
        self.queue.pop_front()
    }

    pub fn is_idle(&self) -> bool {
        self.queue.is_empty()
    }
}

/// Reads a file for its preview alone: the first image (plane 0 of a cube) is decoded, reduced to preview size and drawn, and the
/// samples are let go before this returns. No pyramid, stretch tables or statistics of the full image are built, which is what a
/// window load pays for; only the statistics the stretch needs are taken, from a sample.
pub(crate) fn decode(path: &Path, edge: u32) -> Result<Thumb, SessionError> {
    let doc = show_io::open(path)?;
    let hdu = first_image_hdu(&doc).ok_or(SessionError::NoImage)?;
    let info = doc
        .hdus
        .get(hdu)
        .and_then(|h| h.info.as_ref())
        .ok_or(SessionError::NoImage)?;
    let cube = !matches!(info.depth, 0..=1 | 3);
    let image = show_io::read_image(&doc, hdu, cube.then_some(0))?;
    render_image(&image, edge)
}

/// The preview of a decoded image (the cache already holds one, or [`decode`] has just made it).
pub(crate) fn render(loaded: &Loaded, edge: u32) -> Result<Thumb, SessionError> {
    render_image(loaded.image(), edge)
}

/// Samples taken per channel for the statistics of a Bayer frame (the same order of magnitude as `show_core::stats`).
const SITE_SAMPLE: usize = 1_000_000;

/// Where the red and blue sites lie in a 2 x 2 cell of the pattern, as (column, row); the two others are green.
fn red_blue_sites(pattern: BayerPattern) -> ((usize, usize), (usize, usize)) {
    match pattern {
        BayerPattern::Rggb => ((0, 0), (1, 1)),
        BayerPattern::Bggr => ((1, 1), (0, 0)),
        BayerPattern::Grbg => ((1, 0), (0, 1)),
        BayerPattern::Gbrg => ((0, 1), (1, 0)),
    }
}

/// The green sites of a cell, given where red and blue are.
fn green_sites(red: (usize, usize), blue: (usize, usize)) -> [(usize, usize); 2] {
    let mut sites = [(0, 0), (1, 0), (0, 1), (1, 1)]
        .into_iter()
        .filter(|s| *s != red && *s != blue);
    [
        sites.next().unwrap_or((1, 0)),
        sites.next().unwrap_or((0, 1)),
    ]
}

/// Statistics of the colours of a mosaic: the values of the red, green and blue sites, thinned out like the sample of the main view.
/// The main view takes them from the debayered image; the sites hold the same populations of values.
fn site_stats(
    image: &Image,
    pattern: BayerPattern,
    norm: &Normaliser,
) -> Vec<show_core::ChannelStats> {
    let (w, h) = (image.width, image.height);
    let (cw, ch) = (w / 2, h / 2);
    let cells = cw * ch;
    let (red, blue) = red_blue_sites(pattern);
    let green = green_sites(red, blue)[0];
    let stride = odd_stride_for((cells / SITE_SAMPLE).max(1), cw);
    let mosaic = &image.planes[0];
    let at =
        |i: usize, (dx, dy): (usize, usize)| mosaic[(2 * (i / cw) + dy) * w + 2 * (i % cw) + dx];
    let (mut r, mut g, mut b) = (Vec::new(), Vec::new(), Vec::new());
    for i in (0..cells).step_by(stride) {
        r.push(at(i, red));
        g.push(at(i, green));
        b.push(at(i, blue));
    }
    let sample = Image {
        width: r.len(),
        height: 1,
        planes: vec![r, g, b],
        raw: image.raw,
        cfa: None,
        nonlinear: image.nonlinear,
    };
    channel_stats_with(&sample, norm)
}

/// The largest odd number up to `stride` that shares no factor with `width`, so the sample does not fall into columns.
fn odd_stride_for(stride: usize, width: usize) -> usize {
    fn gcd(a: usize, b: usize) -> usize {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let mut k = if stride.is_multiple_of(2) {
        stride.saturating_sub(1)
    } else {
        stride
    }
    .max(1);
    while k > 1 && gcd(k, width) != 1 {
        k -= 2;
    }
    k
}

/// Reduces `image` to `out_w x out_h` colour or grey pixels by box means of the values on 0..1 of the display range of the full image
/// (`norm`). A Bayer mosaic is first read as a grid of colour pixels, one per 2 x 2 cell. Values that are not finite do not count.
fn reduce(
    image: &Image,
    bayer: Option<BayerPattern>,
    norm: &Normaliser,
    (out_w, out_h): (usize, usize),
) -> Image {
    let (w, h) = (image.width, image.height);
    let (gw, gh) = if bayer.is_some() {
        (w / 2, h / 2)
    } else {
        (w, h)
    };
    let channels = if bayer.is_some() {
        3
    } else {
        image.planes.len()
    };
    let mut planes = vec![vec![0.0_f32; out_w * out_h]; channels];
    let mean = |sum: f32, n: u32| if n == 0 { f32::NAN } else { sum / n as f32 };
    for (c, plane) in planes.iter_mut().enumerate() {
        // The mosaic sites of this channel: one for red and blue, two for green.
        let sites: Vec<(usize, usize)> = bayer
            .map(|pattern| {
                let (red, blue) = red_blue_sites(pattern);
                match c {
                    0 => vec![red],
                    1 => green_sites(red, blue).to_vec(),
                    _ => vec![blue],
                }
            })
            .unwrap_or_default();
        plane
            .par_chunks_mut(out_w)
            .enumerate()
            .for_each(|(oy, row)| {
                let (y0, y1) = span(oy, out_h, gh);
                for (ox, out) in row.iter_mut().enumerate() {
                    let (x0, x1) = span(ox, out_w, gw);
                    let (mut sum, mut n) = (0.0_f32, 0_u32);
                    match bayer {
                        None => {
                            let src = &image.planes[c];
                            for y in y0..y1 {
                                for v in &src[y * w + x0..y * w + x1] {
                                    let v = norm.norm(*v);
                                    if v.is_finite() {
                                        sum += v;
                                        n += 1;
                                    }
                                }
                            }
                        }
                        Some(_) => {
                            let src = &image.planes[0];
                            for cy in y0..y1 {
                                for cx in x0..x1 {
                                    for (dx, dy) in &sites {
                                        let v = norm.norm(src[(2 * cy + dy) * w + 2 * cx + dx]);
                                        if v.is_finite() {
                                            sum += v;
                                            n += 1;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    *out = mean(sum, n);
                }
            });
    }
    Image {
        width: out_w,
        height: out_h,
        planes,
        raw: RawScale {
            kind: SampleKind::F32,
            bzero: 0.0,
            bscale: 1.0,
        },
        cfa: None,
        nonlinear: image.nonlinear,
    }
}

/// The source range `[from, to)` of output pixel `i` of `out` pixels over `len` source pixels: never empty, never past `len`.
fn span(i: usize, out: usize, len: usize) -> (usize, usize) {
    let from = (i * len / out).min(len.saturating_sub(1));
    let to = ((i + 1) * len / out).clamp(from + 1, len.max(1));
    (from, to)
}

/// The size of the preview: long edge `edge` (never enlarged beyond the grid), aspect kept, the short side rounded down so the last
/// output pixel never reaches past the image.
fn preview_size(width: usize, height: usize, edge: u32) -> (usize, usize) {
    let (w, h) = (width.max(1), height.max(1));
    let long = w.max(h);
    let edge = edge.max(1) as usize;
    if long <= edge {
        return (w, h);
    }
    let scale = edge as f64 / long as f64;
    let short = |side: usize| ((side as f64 * scale).floor() as usize).max(1);
    if w >= h {
        (edge, short(h))
    } else {
        (short(w), edge)
    }
}

fn render_image(image: &Image, edge: u32) -> Result<Thumb, SessionError> {
    let n = image.width.checked_mul(image.height).unwrap_or(0);
    let consistent = n > 0
        && matches!(image.planes.len(), 1 | 3)
        && image.planes.iter().all(|plane| plane.len() == n);
    if !consistent {
        return Err(SessionError::Read(show_io::Error::Malformed(
            "This image has no pixels to show.".to_owned(),
        )));
    }
    let norm = Normaliser::new(image);
    // A mosaic with a header pattern is drawn in colour: a preview is made at the size of the colour grid, so no full debayer.
    let bayer = image
        .cfa
        .filter(|_| image.planes.len() == 1 && image.width >= 2 && image.height >= 2);
    let stats = match bayer {
        Some(pattern) => site_stats(image, pattern, &norm),
        None => channel_stats_with(image, &norm),
    };
    // The same rule as the main view: an image that is already stretched is shown linearly, any other one gets the automatic STF.
    let params = if default_params(image, &stats).mode == StretchMode::AutoStf {
        auto_stf(&stats, true)
    } else {
        StretchParams::linear()
    };
    let (grid_w, grid_h) = if bayer.is_some() {
        (image.width / 2, image.height / 2)
    } else {
        (image.width, image.height)
    };
    let (out_w, out_h) = preview_size(grid_w, grid_h, edge);
    let small = reduce(image, bayer, &norm, (out_w, out_h));
    let pyramid = Pyramid::new(Arc::new(small))?;
    let rgba = render_rgba_with(
        &pyramid,
        &ViewRequest {
            x0: 0.0,
            y0: 0.0,
            scale: 1.0,
            out_w: out_w as u32,
            out_h: out_h as u32,
            channel: ChannelView::Rgb,
        },
        &build_luts(&pyramid, &params),
    )?;
    Ok(Thumb {
        width: out_w as u32,
        height: out_h as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TempDir, f32_fits, u16_fits, u16_fits_with};
    use crate::{Shown, ViewState};

    fn p(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    fn drain(store: &mut ThumbStore) -> Vec<PathBuf> {
        std::iter::from_fn(|| store.next_to_make()).collect()
    }

    fn thumb() -> Thumb {
        Thumb {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        }
    }

    #[test]
    fn the_newest_request_is_made_first() {
        let mut store = ThumbStore::new(8);
        store.request(vec![p("a"), p("b"), p("c"), p("d")]);
        store.request(vec![p("d"), p("c")]);
        assert_eq!(drain(&mut store), [p("d"), p("c"), p("a"), p("b")]);
    }

    #[test]
    fn what_is_done_is_not_queued_again() {
        let mut store = ThumbStore::new(8);
        store.put(&p("a"), None, Ok(thumb()));
        store.request(vec![p("a"), p("b")]);
        assert_eq!(drain(&mut store), [p("b")]);
    }

    #[test]
    fn the_least_recently_used_thumbnail_goes_when_the_store_is_full() {
        let mut store = ThumbStore::new(2);
        store.put(&p("a"), None, Ok(thumb()));
        store.put(&p("b"), None, Ok(thumb()));
        // Looking at `a` makes `b` the oldest.
        assert!(matches!(store.status(&p("a")), ThumbStatus::Ready(_)));
        store.put(&p("c"), None, Ok(thumb()));
        assert!(matches!(store.status(&p("a")), ThumbStatus::Ready(_)));
        assert_eq!(store.status(&p("b")), ThumbStatus::Pending);
        assert!(matches!(store.status(&p("c")), ThumbStatus::Ready(_)));
    }

    #[test]
    fn a_failure_is_kept_as_a_marker() {
        let mut store = ThumbStore::new(4);
        store.put(
            &p("a"),
            None,
            Err(ThumbFailure {
                message: "Bad file.".into(),
                transient: false,
            }),
        );
        assert_eq!(
            store.status(&p("a")),
            ThumbStatus::Failed("Bad file.".into())
        );
    }

    fn failure(transient: bool) -> Result<Thumb, ThumbFailure> {
        Err(ThumbFailure {
            message: "x".into(),
            transient,
        })
    }

    #[test]
    fn a_transient_failure_is_asked_for_again_but_a_bad_file_is_not() {
        let mut store = ThumbStore::new(8);
        store.put(&p("net"), None, failure(true));
        store.put(&p("bad"), None, failure(false));
        store.request(vec![p("net"), p("bad")]);
        assert_eq!(drain(&mut store), [p("net")]);
    }

    #[test]
    fn a_transient_failure_does_not_count_as_made() {
        let mut store = ThumbStore::new(8);
        let stamp = FileStamp::of(&std::env::current_exe().unwrap()).ok();
        store.put(&p("net"), stamp.clone(), failure(true));
        store.put(&p("bad"), stamp.clone(), failure(false));
        assert!(!store.is_current(&p("net"), stamp.as_ref()));
        assert!(store.is_current(&p("bad"), stamp.as_ref()));
    }

    #[test]
    fn clearing_the_queue_keeps_the_finished_thumbnails() {
        let mut store = ThumbStore::new(8);
        store.put(&p("done"), None, Ok(thumb()));
        store.request(vec![p("a"), p("b")]);
        store.clear_queue();
        assert!(drain(&mut store).is_empty());
        assert!(matches!(store.status(&p("done")), ThumbStatus::Ready(_)));
    }

    fn preview(width: usize, height: usize, edge: u32) -> Thumb {
        let dir = TempDir::new();
        let path = dir.write(
            "a.fits",
            &u16_fits(width, height, |x, y| (100 + x + y) as u16),
        );
        render(&Arc::new(Loaded::load(&path).unwrap()), edge).unwrap()
    }

    #[test]
    fn a_wide_image_gets_a_long_edge_of_160_and_keeps_its_aspect() {
        let thumb = preview(400, 200, 160);
        assert_eq!((thumb.width, thumb.height), (160, 80));
        assert_eq!(thumb.rgba.len(), 160 * 80 * 4);
    }

    #[test]
    fn a_tall_image_gets_a_long_edge_of_160() {
        let thumb = preview(100, 300, 160);
        assert_eq!((thumb.width, thumb.height), (53, 160));
    }

    #[test]
    fn an_image_smaller_than_the_edge_is_not_enlarged() {
        let thumb = preview(8, 4, 160);
        assert_eq!((thumb.width, thumb.height), (8, 4));
    }

    #[test]
    fn the_preview_is_opaque_and_stretched_not_flat() {
        let thumb = preview(320, 320, 160);
        assert!(thumb.rgba.chunks(4).all(|px| px[3] == 255));
        let first = &thumb.rgba[..3];
        assert!(
            thumb.rgba.chunks(4).any(|px| &px[..3] != first),
            "a gradient must not come out as one colour"
        );
    }

    // ---- the cheap path: the file is read, reduced to preview size and drawn, nothing else is built ------------------------

    const RGGB: &str = "BAYERPAT= 'RGGB    '";

    /// A colour-camera frame: every red site holds 3000, every green one 2000, every blue one 1000.
    fn bayer_preview(width: usize, height: usize, edge: u32) -> Thumb {
        let dir = TempDir::new();
        let path = dir.write(
            "bayer.fits",
            &u16_fits_with(
                width,
                height,
                |x, y| match (x % 2, y % 2) {
                    (0, 0) => 3000,
                    (1, 1) => 1000,
                    _ => 2000,
                },
                &[RGGB],
            ),
        );
        decode(&path, edge).unwrap()
    }

    #[test]
    fn a_bayer_frame_gets_a_colour_preview() {
        let thumb = bayer_preview(64, 64, 160);
        let pixel = &thumb.rgba[(thumb.width as usize * 8 + 8) * 4..][..3];
        assert!(
            pixel[0] != pixel[2],
            "red and blue must differ in a debayered preview, got {pixel:?}"
        );
    }

    #[test]
    fn a_bayer_preview_is_drawn_on_the_grid_of_colour_pixels() {
        // Four mosaic pixels make one colour pixel, so a 640 x 320 frame has 320 x 160 colour pixels and shrinks to 160 x 80.
        let thumb = bayer_preview(640, 320, 160);
        assert_eq!((thumb.width, thumb.height), (160, 80));
        // A small frame is not enlarged: 8 x 4 mosaic pixels are 4 x 2 colour pixels.
        let small = bayer_preview(8, 4, 160);
        assert_eq!((small.width, small.height), (4, 2));
    }

    /// Noise of known strength on a flat sky with a few bright blobs, as a 16-bit frame.
    fn noisy_sky(x: usize, y: usize) -> u16 {
        let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        h ^= h >> 29;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 32;
        let noise = (h % 400) as i64 - 200;
        let blob = ((x / 40) % 7 == 3 && (y / 40) % 5 == 2) as i64 * 6000;
        (3000 + noise + blob) as u16
    }

    fn mean_abs_difference(a: &Thumb, b: &Thumb) -> f64 {
        assert_eq!((a.width, a.height), (b.width, b.height));
        let total: u64 = a
            .rgba
            .iter()
            .zip(&b.rgba)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum();
        total as f64 / a.rgba.len() as f64
    }

    #[test]
    fn the_cheap_preview_is_stretched_like_the_main_view() {
        // Averaging pixels down to preview size would shrink the noise (and so the MAD the stretch is made from) and brighten the
        // preview; the statistics must come from the full-size samples, as in the main view.
        let dir = TempDir::new();
        let path = dir.write("sky.fits", &u16_fits(640, 480, noisy_sky));
        let loaded = Arc::new(Loaded::load(&path).unwrap());
        let main = {
            let shown = Shown::derive(&loaded, &ViewState::new(true), None);
            let (w, h, scale) = (160, 120, 0.25);
            let rgba = shown
                .render(&ViewRequest {
                    x0: 0.0,
                    y0: 0.0,
                    scale,
                    out_w: w,
                    out_h: h,
                    channel: ChannelView::Rgb,
                })
                .unwrap();
            Thumb {
                width: w,
                height: h,
                rgba,
            }
        };
        let cheap = decode(&path, 160).unwrap();
        let difference = mean_abs_difference(&main, &cheap);
        assert!(
            difference < 2.0,
            "the preview differs from the main view by {difference} levels"
        );
    }

    #[test]
    fn a_float_frame_in_adu_is_judged_on_the_full_image_not_on_the_reduced_one() {
        // Float data above 1 is raw ADU: it gets the automatic stretch (the sky comes out dark, about a quarter). Once reduced and
        // normalised the data lies within 0..1 with a high median and would pass for an already stretched image (shown linearly,
        // the sky bright), so the rule must be asked of the image as it was decoded.
        let dir = TempDir::new();
        let path = dir.write(
            "adu.fits",
            &f32_fits(320, 320, |x, y| {
                let star = if x == 100 && y == 100 { 15000.0 } else { 0.0 };
                45000.0 + ((x * 7 + y * 13) % 50) as f32 + star
            }),
        );
        let thumb = decode(&path, 160).unwrap();
        let mean: f64 = thumb.rgba.chunks(4).map(|p| f64::from(p[0])).sum::<f64>()
            / (thumb.rgba.len() / 4) as f64;
        assert!(
            mean < 150.0,
            "the sky was drawn as an already stretched image (mean {mean})"
        );
    }

    /// A real 26 MP Bayer master flat: the preview is in colour and cheap. Prints the time. Skipped without `SIDEREA_SHOW_SAMPLES`.
    #[test]
    fn with_real_samples_a_preview_of_a_master_flat_is_in_colour_and_quick() {
        let Some(folder) = std::env::var_os("SIDEREA_SHOW_SAMPLES") else {
            eprintln!("SIDEREA_SHOW_SAMPLES is not set: skipping");
            return;
        };
        let Some(path) = std::fs::read_dir(&folder).ok().and_then(|dir| {
            dir.flatten()
                .map(|e| e.path())
                .filter(|p| p.to_string_lossy().contains("CL-FILTER"))
                .min()
        }) else {
            eprintln!("no master flat among the samples: skipping");
            return;
        };
        let start = std::time::Instant::now();
        let thumb = decode(&path, 160).unwrap();
        eprintln!(
            "preview of {path:?}: {:?}, {} x {}",
            start.elapsed(),
            thumb.width,
            thumb.height
        );
        assert_eq!((thumb.width, thumb.height), (160, 106));
        let colour = thumb.rgba.chunks(4).any(|p| p[0].abs_diff(p[2]) > 8);
        assert!(colour, "a master flat of a colour camera has a colour cast");
    }
}
