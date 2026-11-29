//! Open file, current image, stretch and pixel read-out of Siderea Show (GUI-free).
//!
//! SIDSHOW-11 holds the minimum the window needs: one open document with the current image, its pyramid, statistics and
//! stretch. The folder list, prefetch, cache, thumbnails and settings follow with SIDSHOW-10.
//!
//! Decoding is the slow part, so it is split off: [`Loaded::load`] and [`Loaded::select`] build a whole new state without
//! touching the session, and [`Session::install`] swaps it in. A caller that keeps the session behind a lock decodes
//! outside the lock and holds it only for the swap.

use std::path::Path;
use std::sync::Arc;

use show_core::stats::channel_stats_with;
use show_core::{
    BayerPattern, ChannelStats, Image, PixelValue, Pyramid, RenderError, SampleKind, StretchLut,
    StretchMode, StretchParams, ViewRequest, auto_stf, build_luts, default_params,
    render_rgba_with,
};
use show_io::{Document, HduKind};

/// Asinh strength used when the mode is picked without a strength control (SIDSHOW-12 adds the slider).
pub const DEFAULT_ASINH_STRENGTH: f32 = 50.0;

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("No file is open.")]
    NotOpen,
    #[error("This file has no image to show.")]
    NoImage,
    #[error("{0}")]
    Read(#[from] show_io::Error),
    #[error("{0}")]
    Render(#[from] RenderError),
}

/// What the window shows about the current image.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageSummary {
    /// Index of the HDU the image comes from.
    pub hdu: usize,
    /// Cube plane shown (0 for everything that is not a cube).
    pub plane: usize,
    pub width: usize,
    pub height: usize,
    /// 1 (mono) or 3 (RGB).
    pub channels: usize,
    pub sample: SampleKind,
    pub cfa: Option<BayerPattern>,
    pub nonlinear: bool,
}

/// A decoded image with everything derived from it: pyramid, statistics, stretch and its tables. Immutable and shared by `Arc`:
/// a caller takes a snapshot ([`Session::snapshot`]) and renders or reads pixels from it without holding any lock.
pub struct Loaded {
    doc: Arc<Document>,
    hdu: usize,
    plane: usize,
    pyramid: Arc<Pyramid>,
    stats: Arc<Vec<ChannelStats>>,
    stretch: StretchParams,
    luts: Vec<StretchLut>,
}

/// The first HDU that holds an image.
fn first_image_hdu(doc: &Document) -> Option<usize> {
    doc.hdus
        .iter()
        .find(|h| h.kind == HduKind::Image && h.info.is_some())
        .map(|h| h.index)
}

impl Loaded {
    /// Opens a file and decodes its first image.
    pub fn load(path: &Path) -> Result<Loaded, SessionError> {
        let doc = Arc::new(show_io::open(path)?);
        let hdu = first_image_hdu(&doc).ok_or(SessionError::NoImage)?;
        Self::decode(doc, hdu, 0, None)
    }

    /// The same document with another HDU or cube plane decoded. A stretch that is not Auto-STF carries over.
    pub fn select(&self, hdu: usize, plane: usize) -> Result<Loaded, SessionError> {
        Self::decode(Arc::clone(&self.doc), hdu, plane, Some(self.stretch.mode))
    }

    fn decode(
        doc: Arc<Document>,
        hdu: usize,
        plane: usize,
        keep_mode: Option<StretchMode>,
    ) -> Result<Loaded, SessionError> {
        let info = doc
            .hdus
            .get(hdu)
            .and_then(|h| h.info.as_ref())
            .ok_or(SessionError::NoImage)?;
        // A cube is read plane by plane; mono and RGB images come as one piece.
        let cube = !matches!(info.depth, 0..=1 | 3);
        let image = show_io::read_image(&doc, hdu, cube.then_some(plane))?;
        let pyramid = Pyramid::new(Arc::new(image));
        let stats = channel_stats_with(pyramid.image(), pyramid.normaliser());
        let stretch = match keep_mode {
            Some(mode) if mode != StretchMode::AutoStf => stretch_for(mode, &stats, true),
            _ => default_params(pyramid.image(), &stats),
        };
        let luts = build_luts(&pyramid, &stretch);
        Ok(Loaded {
            doc,
            hdu,
            plane: if cube { plane } else { 0 },
            pyramid: Arc::new(pyramid),
            stats: Arc::new(stats),
            stretch,
            luts,
        })
    }

    /// The same image with another stretch mode; pyramid and statistics are shared, only the tables are rebuilt.
    /// `Asinh` takes its strength from the mode given.
    pub fn with_stretch_mode(&self, mode: StretchMode) -> Loaded {
        let stretch = stretch_for(mode, &self.stats, self.stretch.linked);
        let luts = build_luts(&self.pyramid, &stretch);
        Loaded {
            doc: Arc::clone(&self.doc),
            hdu: self.hdu,
            plane: self.plane,
            pyramid: Arc::clone(&self.pyramid),
            stats: Arc::clone(&self.stats),
            stretch,
            luts,
        }
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    pub fn image(&self) -> &Image {
        self.pyramid.image()
    }

    pub fn stretch(&self) -> StretchParams {
        self.stretch
    }

    /// The visible part of the image as RGBA; the stretch tables are reused until the stretch changes.
    pub fn render(&self, req: &ViewRequest) -> Result<Vec<u8>, SessionError> {
        Ok(render_rgba_with(&self.pyramid, req, &self.luts)?)
    }

    /// Values of the pixel containing the image point `(x, y)`, `None` outside the image.
    pub fn pixel_at(&self, x: f64, y: f64) -> Option<PixelValue> {
        self.pyramid.pixel_at(x, y)
    }

    pub fn summary(&self) -> ImageSummary {
        let image = self.image();
        ImageSummary {
            hdu: self.hdu,
            plane: self.plane,
            width: image.width,
            height: image.height,
            channels: image.planes.len(),
            sample: image.raw.kind,
            cfa: image.cfa,
            nonlinear: image.nonlinear,
        }
    }
}

/// Parameters of a mode for an image with these statistics. Auto-STF has its own rule, Linear, Asinh and Log work on the data
/// range (Asinh and Log have no black point of their own, so a dim sky is lifted by the curve and not clipped).
fn stretch_for(mode: StretchMode, stats: &[ChannelStats], linked: bool) -> StretchParams {
    match mode {
        StretchMode::AutoStf => auto_stf(stats, linked),
        StretchMode::Linear => StretchParams::linear_from_stats(stats, linked),
        StretchMode::Asinh { .. } | StretchMode::Log | StretchMode::Manual => StretchParams {
            mode,
            ..StretchParams::linear_from_stats(stats, linked)
        },
    }
}

/// The open file of the window. All fields are cheap to copy: the heavy state lives in the shared [`Loaded`], so a caller that
/// keeps the session behind a lock holds it for a pointer swap or a pointer clone, never for decoding, rendering or reading pixels.
#[derive(Default)]
pub struct Session {
    loaded: Option<Arc<Loaded>>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes `loaded` the current image.
    pub fn install(&mut self, loaded: Loaded) {
        self.loaded = Some(Arc::new(loaded));
    }

    /// Replaces the current image by `next` only if it is still `base`, the one `next` was made from. A stretch change that took
    /// a while must not wipe out a file that was opened meanwhile. Returns whether `next` was installed.
    pub fn replace_if_current(&mut self, base: &Arc<Loaded>, next: Loaded) -> bool {
        match &self.loaded {
            Some(current) if Arc::ptr_eq(current, base) => {
                self.install(next);
                true
            }
            _ => false,
        }
    }

    /// The current image for use outside the lock.
    pub fn snapshot(&self) -> Option<Arc<Loaded>> {
        self.loaded.clone()
    }

    /// Opens a file. On an error the previous image stays open.
    pub fn open(&mut self, path: &Path) -> Result<(), SessionError> {
        self.install(Loaded::load(path)?);
        Ok(())
    }

    pub fn current(&self) -> Option<&Loaded> {
        self.loaded.as_deref()
    }

    /// Switches to another HDU or cube plane of the open document. On an error the previous image stays open.
    pub fn select(&mut self, hdu: usize, plane: usize) -> Result<(), SessionError> {
        let next = self
            .current()
            .ok_or(SessionError::NotOpen)?
            .select(hdu, plane)?;
        self.install(next);
        Ok(())
    }

    pub fn render(&self, req: &ViewRequest) -> Result<Vec<u8>, SessionError> {
        self.current().ok_or(SessionError::NotOpen)?.render(req)
    }

    /// Values of the pixel containing the image point `(x, y)`, `None` outside the image or without an image.
    pub fn pixel_at(&self, x: f64, y: f64) -> Option<PixelValue> {
        self.current()?.pixel_at(x, y)
    }

    pub fn stretch(&self) -> Option<StretchParams> {
        self.current().map(Loaded::stretch)
    }

    /// Switches the stretch mode and rebuilds the tables.
    pub fn set_stretch_mode(&mut self, mode: StretchMode) -> Result<(), SessionError> {
        let next = self
            .current()
            .ok_or(SessionError::NotOpen)?
            .with_stretch_mode(mode);
        self.install(next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use show_core::{ChannelView, SampleKind};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir =
                std::env::temp_dir().join(format!("show-session-test-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn card(text: &str) -> Vec<u8> {
        let mut b = text.as_bytes().to_vec();
        b.resize(80, b' ');
        b
    }

    fn pad(mut bytes: Vec<u8>, fill: u8) -> Vec<u8> {
        let rem = bytes.len() % 2880;
        if rem != 0 {
            bytes.resize(bytes.len() + 2880 - rem, fill);
        }
        bytes
    }

    /// One FITS HDU. `first` is the SIMPLE or XTENSION card; `extra` are further cards.
    fn hdu(first: &str, bitpix: i64, dims: &[usize], extra: &[&str], data: &[u8]) -> Vec<u8> {
        let mut h = card(first);
        h.extend(card(&format!("BITPIX  = {bitpix:>20}")));
        h.extend(card(&format!("NAXIS   = {:>20}", dims.len())));
        for (i, d) in dims.iter().enumerate() {
            h.extend(card(&format!("NAXIS{:<3}= {d:>20}", i + 1)));
        }
        for e in extra {
            h.extend(card(e));
        }
        h.extend(card("END"));
        let mut out = pad(h, b' ');
        out.extend(pad(data.to_vec(), 0));
        out
    }

    const SIMPLE: &str = "SIMPLE  =                    T";

    /// A 16-bit unsigned (BZERO 32768) mono FITS where every pixel holds `adu(x, y)`.
    fn u16_fits(width: usize, height: usize, adu: impl Fn(usize, usize) -> u16) -> Vec<u8> {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let stored = (i32::from(adu(x, y)) - 32768) as i16;
                data.extend(stored.to_be_bytes());
            }
        }
        hdu(
            SIMPLE,
            16,
            &[width, height],
            &[
                "BZERO   =                32768",
                "BSCALE  =                    1",
            ],
            &data,
        )
    }

    fn view(width: u32, height: u32) -> ViewRequest {
        ViewRequest {
            x0: 0.0,
            y0: 0.0,
            scale: 1.0,
            out_w: width,
            out_h: height,
            channel: ChannelView::Rgb,
        }
    }

    #[test]
    fn open_shows_the_first_image_with_its_summary() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(8, 4, |x, y| (x + 10 * y) as u16 * 100));
        let mut session = Session::new();
        session.open(&path).unwrap();
        let summary = session.current().unwrap().summary();
        assert_eq!((summary.width, summary.height, summary.channels), (8, 4, 1));
        assert_eq!(summary.sample, SampleKind::U16);
        assert_eq!((summary.hdu, summary.plane), (0, 0));
    }

    #[test]
    fn pixel_read_out_shows_the_camera_adu_not_the_stored_value() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(4, 4, |x, y| 1000 + (x + 4 * y) as u16));
        let mut session = Session::new();
        session.open(&path).unwrap();
        // Displayed row 1 of 4 is FITS row 2 (FITS counts from the bottom): 1000 + 2 + 4 * 2.
        let pixel = session.pixel_at(2.5, 1.5).unwrap();
        assert_eq!((pixel.x, pixel.y), (2, 1));
        assert_eq!(pixel.raw, vec![1010.0]);
        assert!(session.pixel_at(4.0, 0.0).is_none());
    }

    #[test]
    fn render_returns_rgba_of_the_requested_size() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(8, 8, |x, _| x as u16 * 1000));
        let mut session = Session::new();
        session.open(&path).unwrap();
        let rgba = session.render(&view(8, 8)).unwrap();
        assert_eq!(rgba.len(), 8 * 8 * 4);
        assert!(rgba.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn render_before_open_is_an_error_not_a_panic() {
        let session = Session::new();
        assert!(matches!(
            session.render(&view(2, 2)),
            Err(SessionError::NotOpen)
        ));
        assert!(session.stretch().is_none());
    }

    #[test]
    fn a_new_image_starts_with_auto_stf_and_the_mode_can_change() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(16, 16, |x, y| 500 + (x * y) as u16));
        let mut session = Session::new();
        session.open(&path).unwrap();
        assert_eq!(session.stretch().unwrap().mode, StretchMode::AutoStf);

        session.set_stretch_mode(StretchMode::Linear).unwrap();
        let linear = session.stretch().unwrap();
        assert_eq!(linear.mode, StretchMode::Linear);
        assert_eq!(linear.mid, [0.5; 3]);

        session.set_stretch_mode(StretchMode::Log).unwrap();
        assert_eq!(session.stretch().unwrap().mode, StretchMode::Log);
    }

    #[test]
    fn changing_the_stretch_changes_the_rendered_pixels() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(16, 16, |x, y| 500 + (x * y) as u16));
        let mut session = Session::new();
        session.open(&path).unwrap();
        let auto = session.render(&view(16, 16)).unwrap();
        session.set_stretch_mode(StretchMode::Linear).unwrap();
        let linear = session.render(&view(16, 16)).unwrap();
        assert_ne!(auto, linear);
    }

    #[test]
    fn select_switches_the_hdu_and_the_cube_plane() {
        let dir = TempDir::new();
        let primary = hdu(SIMPLE, 16, &[], &[], &[]);
        // A cube of two 4 x 2 planes; plane 1 is brighter than plane 0.
        let mut cube = Vec::new();
        for plane in 0..2_i16 {
            for _ in 0..8 {
                cube.extend((100 + 1000 * plane).to_be_bytes());
            }
        }
        let ext = hdu(
            "XTENSION= 'IMAGE   '",
            16,
            &[4, 2, 2],
            &[
                "PCOUNT  =                    0",
                "GCOUNT  =                    1",
            ],
            &cube,
        );
        let path = dir.write("cube.fits", &[primary, ext].concat());
        let mut session = Session::new();
        session.open(&path).unwrap();
        // The empty primary HDU is skipped: the first image is HDU 1.
        assert_eq!(session.current().unwrap().summary().hdu, 1);
        assert_eq!(session.pixel_at(0.0, 0.0).unwrap().raw, vec![100.0]);
        session.select(1, 1).unwrap();
        assert_eq!(session.current().unwrap().summary().plane, 1);
        assert_eq!(session.pixel_at(0.0, 0.0).unwrap().raw, vec![1100.0]);
    }

    #[test]
    fn a_missing_hdu_is_an_error_and_keeps_the_open_image() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(4, 4, |_, _| 7));
        let mut session = Session::new();
        session.open(&path).unwrap();
        assert!(session.select(5, 0).is_err());
        assert_eq!(session.current().unwrap().summary().width, 4);
    }

    #[test]
    fn a_broken_file_is_an_error_and_keeps_the_previous_image() {
        let dir = TempDir::new();
        let good = dir.write("a.fits", &u16_fits(4, 4, |_, _| 7));
        let bad = dir.write(
            "b.fits",
            b"SIMPLE  =                    T this is not a fits file",
        );
        let mut session = Session::new();
        session.open(&good).unwrap();
        assert!(session.open(&bad).is_err());
        assert_eq!(session.current().unwrap().document().path, good);
    }

    #[test]
    fn a_file_without_any_image_reports_it() {
        let dir = TempDir::new();
        let path = dir.write("empty.fits", &hdu(SIMPLE, 8, &[], &[], &[]));
        let mut session = Session::new();
        let error = session.open(&path).unwrap_err();
        assert!(matches!(error, SessionError::NoImage), "{error}");
    }

    #[test]
    fn a_snapshot_keeps_rendering_after_another_image_was_installed() {
        let dir = TempDir::new();
        let a = dir.write("a.fits", &u16_fits(4, 4, |_, _| 1000));
        let b = dir.write("b.fits", &u16_fits(6, 6, |_, _| 2000));
        let mut session = Session::new();
        session.open(&a).unwrap();
        let snapshot = session.snapshot().unwrap();
        session.open(&b).unwrap();
        // The old snapshot is still the 4 x 4 image; the session now holds the 6 x 6 one.
        assert_eq!(snapshot.render(&view(4, 4)).unwrap().len(), 4 * 4 * 4);
        assert_eq!(snapshot.summary().width, 4);
        assert_eq!(snapshot.pixel_at(1.0, 1.0).unwrap().raw, vec![1000.0]);
        assert_eq!(session.snapshot().unwrap().summary().width, 6);
    }

    #[test]
    fn a_stretch_made_from_an_old_snapshot_does_not_replace_a_newer_image() {
        let dir = TempDir::new();
        let a = dir.write("a.fits", &u16_fits(4, 4, |x, y| 500 + (x * y) as u16));
        let b = dir.write("b.fits", &u16_fits(6, 6, |_, _| 2000));
        let mut session = Session::new();
        session.open(&a).unwrap();
        let base = session.snapshot().unwrap();
        let next = base.with_stretch_mode(StretchMode::Log);
        assert_eq!(next.stretch().mode, StretchMode::Log);
        session.open(&b).unwrap();
        assert!(!session.replace_if_current(&base, next));
        assert_eq!(session.snapshot().unwrap().summary().width, 6);
        assert_eq!(session.stretch().unwrap().mode, StretchMode::AutoStf);
    }

    #[test]
    fn a_stretch_made_from_the_current_snapshot_is_installed() {
        let dir = TempDir::new();
        let a = dir.write("a.fits", &u16_fits(4, 4, |x, y| 500 + (x * y) as u16));
        let mut session = Session::new();
        session.open(&a).unwrap();
        let base = session.snapshot().unwrap();
        let next = base.with_stretch_mode(StretchMode::Linear);
        assert!(session.replace_if_current(&base, next));
        assert_eq!(session.stretch().unwrap().mode, StretchMode::Linear);
    }

    /// The crate shares the workspace version, so every crate of a release carries the same number.
    #[test]
    fn crate_version_matches_workspace_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.0");
    }
}
