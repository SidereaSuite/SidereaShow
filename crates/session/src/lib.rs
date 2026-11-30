//! Open file, folder, cache, prefetch, thumbnails and settings of Siderea Show (GUI-free).
//!
//! [`Session`] holds the image on screen and the view state (Auto, Linked, channel, Debayer); [`Library`] knows the folder around
//! it, keeps decoded neighbours ready and makes the thumbnails; [`Settings`] are the persisted choices of the window. The session
//! and the library only read image files and folders; the one thing written is `settings.json` in the app config folder.
//!
//! Decoding is the slow part, so it is split off: [`Loaded::load`] and [`Loaded::select`] build a whole new image without touching
//! the session, and [`Session::show`] swaps it in. A [`Loaded`] is what the cache holds; a [`Shown`] is a [`Loaded`] seen through the
//! view state. The state is changed atomically and an install applies the state of the moment it happens (see `view.rs`).

use std::path::Path;
use std::sync::Arc;

mod cache;
mod folder;
mod library;
mod lru;
mod settings;
#[cfg(test)]
mod testutil;
mod thumbs;
mod view;

pub use folder::FolderInfo;
pub use library::{Library, LibraryConfig, ThumbEvent};
pub use settings::{SETTINGS_FILE, Settings};
pub use thumbs::{Thumb, ThumbStatus};
pub use view::{DebayerInfo, HistogramKind, Session, Shown, ViewInfo, ViewState};

use cache::FileStamp;
use show_core::{BayerPattern, Image, RenderError, SampleKind, StretchMode, default_params};
use show_io::{Document, HduKind};
use view::Source;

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
    /// A file that failed to open earlier and has not changed since; the text is the original message.
    #[error("{0}")]
    Remembered(String),
    /// A newer request took over while this one was being decoded; the work was dropped at a safe point.
    #[error("The request was overtaken by a newer one.")]
    Cancelled,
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

/// A decoded image of a file with its statistics: pyramid and everything the display needs, as read. Immutable and shared by
/// `Arc`; the cache holds these. What the window shows of it (Auto, Linked, Debayer) is a [`Shown`], made from a [`Loaded`] and the
/// [`ViewState`] of the [`Session`].
pub struct Loaded {
    doc: Arc<Document>,
    hdu: usize,
    plane: usize,
    source: Arc<Source>,
    /// The image is already stretched (`Image::nonlinear`, or a float image that looks like it): it opens with Auto off.
    stretched: bool,
    /// The header says the frame comes from a colour camera (`BAYERPAT`, or a pattern the reader understood).
    bayer_hint: bool,
    /// The debayered image, when it was made ahead of time (the prefetch does that while the user looks at another file).
    derived: Option<Derived>,
    /// The stamp of the file as it was before it was read; the cache and the "image on screen" are keyed by it.
    stamp: Option<FileStamp>,
}

/// The debayered image of a mosaic and the pattern it was made with.
struct Derived {
    pattern: BayerPattern,
    source: Arc<Source>,
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loaded")
            .field("path", &self.doc.path)
            .field("hdu", &self.hdu)
            .field("plane", &self.plane)
            .finish_non_exhaustive()
    }
}

/// The first HDU that holds an image.
pub(crate) fn first_image_hdu(doc: &Document) -> Option<usize> {
    doc.hdus
        .iter()
        .find(|h| h.kind == HduKind::Image && h.info.is_some())
        .map(|h| h.index)
}

impl Loaded {
    /// Opens a file and decodes its first image.
    pub fn load(path: &Path) -> Result<Loaded, SessionError> {
        Self::load_cancellable(path, &|| false)
    }

    /// [`Loaded::load`] that asks `cancel` at the safe points (after the headers, after the samples are read, before the pyramid and
    /// the statistics are built) and gives up with [`SessionError::Cancelled`] when it says yes: a request that was overtaken
    /// does not pay for the rest of the work.
    pub fn load_cancellable(
        path: &Path,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Loaded, SessionError> {
        let doc = Arc::new(show_io::open(path)?);
        if cancel() {
            return Err(SessionError::Cancelled);
        }
        let hdu = first_image_hdu(&doc).ok_or(SessionError::NoImage)?;
        Self::decode(doc, hdu, 0, cancel)
    }

    /// The same document with another HDU or cube plane decoded.
    pub fn select(&self, hdu: usize, plane: usize) -> Result<Loaded, SessionError> {
        self.select_cancellable(hdu, plane, &|| false)
    }

    /// [`Loaded::select`] that gives up with [`SessionError::Cancelled`] when `cancel` says yes (see [`Loaded::load_cancellable`]).
    pub fn select_cancellable(
        &self,
        hdu: usize,
        plane: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Loaded, SessionError> {
        Self::decode(Arc::clone(&self.doc), hdu, plane, cancel)
    }

    fn decode(
        doc: Arc<Document>,
        hdu: usize,
        plane: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Loaded, SessionError> {
        let info = doc
            .hdus
            .get(hdu)
            .and_then(|h| h.info.as_ref())
            .ok_or(SessionError::NoImage)?;
        // A cube is read plane by plane; mono and RGB images come as one piece.
        let cube = !matches!(info.depth, 0..=1 | 3);
        let image = show_io::read_image(&doc, hdu, cube.then_some(plane))?;
        if cancel() {
            return Err(SessionError::Cancelled);
        }
        let source = Source::new(image)?;
        let stretched =
            default_params(source.pyramid().image(), source.stats()).mode != StretchMode::AutoStf;
        let bayer_hint = source.pyramid().image().cfa.is_some()
            || doc.hdus.get(hdu).is_some_and(|h| {
                h.header
                    .iter()
                    .any(|card| card.key.eq_ignore_ascii_case("BAYERPAT"))
            });
        Ok(Loaded {
            doc,
            hdu,
            plane: if cube { plane } else { 0 },
            source: Arc::new(source),
            stretched,
            bayer_hint,
            derived: None,
            stamp: None,
        })
    }

    /// Makes the debayered image now, so that showing this image later costs no debayer (the prefetch calls this for the neighbours
    /// while the user looks at another file). Only a single-plane image with a pattern in the file can be prepared: a pattern the user
    /// picks belongs to one image on screen and is never carried over to another file. The image counts in [`Loaded::bytes`]. A frame
    /// whose colour image is too large or does not fit in memory stays a mosaic, which is better than none.
    #[must_use]
    pub fn with_debayer(mut self) -> Loaded {
        let image = self.image();
        if self.derived.is_none()
            && image.planes.len() == 1
            && let Some(pattern) = image.cfa
            && let Some(source) = Source::coloured(image, pattern)
        {
            self.derived = Some(Derived {
                pattern,
                source: Arc::new(source),
            });
        }
        self
    }

    pub(crate) fn debayered(&self, pattern: BayerPattern) -> Option<&Arc<Source>> {
        self.derived
            .as_ref()
            .filter(|d| d.pattern == pattern)
            .map(|d| &d.source)
    }

    /// Whether the debayered image was made ahead of time.
    pub fn has_debayered(&self) -> bool {
        self.derived.is_some()
    }

    /// Notes the stamp the file had before it was read.
    #[must_use]
    pub(crate) fn with_stamp(mut self, stamp: FileStamp) -> Loaded {
        self.stamp = Some(stamp);
        self
    }

    pub(crate) fn stamp(&self) -> Option<&FileStamp> {
        self.stamp.as_ref()
    }

    /// Both are images of the same opened document (another HDU or plane of one file).
    pub(crate) fn same_document(&self, other: &Loaded) -> bool {
        Arc::ptr_eq(&self.doc, &other.doc)
    }

    pub(crate) fn bayer_hint(&self) -> bool {
        self.bayer_hint
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// Bytes of sample data this image holds (level 0 and the coarser pyramid levels, and the debayered image if one was made ahead of
    /// time); what the cache counts against its budget.
    pub fn bytes(&self) -> usize {
        self.source.pyramid().bytes()
            + self
                .derived
                .as_ref()
                .map_or(0, |d| d.source.pyramid().bytes())
    }

    /// The image as the file holds it (a Bayer frame is still a mosaic here).
    pub fn image(&self) -> &Image {
        self.source.pyramid().image()
    }

    pub(crate) fn source(&self) -> &Arc<Source> {
        &self.source
    }

    pub(crate) fn stretched(&self) -> bool {
        self.stretched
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SIMPLE, TempDir, broken_fits, hdu, u16_fits};
    use show_core::{ChannelView, SampleKind, ViewRequest};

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
    fn a_load_that_is_cancelled_gives_up_before_it_builds_anything() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(8, 4, |x, y| (x + 10 * y) as u16));
        assert!(matches!(
            Loaded::load_cancellable(&path, &|| true),
            Err(SessionError::Cancelled)
        ));
        assert!(Loaded::load_cancellable(&path, &|| false).is_ok());
    }

    #[test]
    fn open_shows_the_first_image_with_its_summary() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(8, 4, |x, y| (x + 10 * y) as u16 * 100));
        let session = Session::new();
        session.open(&path).unwrap();
        let summary = session.snapshot().unwrap().summary();
        assert_eq!((summary.width, summary.height, summary.channels), (8, 4, 1));
        assert_eq!(summary.sample, SampleKind::U16);
        assert_eq!((summary.hdu, summary.plane), (0, 0));
    }

    #[test]
    fn pixel_read_out_shows_the_camera_adu_not_the_stored_value() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(4, 4, |x, y| 1000 + (x + 4 * y) as u16));
        let session = Session::new();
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
        let session = Session::new();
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
        assert!(session.snapshot().is_none());
    }

    #[test]
    fn switching_auto_off_changes_the_rendered_pixels() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(16, 16, |x, y| 500 + (x * y) as u16));
        let session = Session::new();
        session.open(&path).unwrap();
        let auto = session.render(&view(16, 16)).unwrap();
        session.set_auto(false).unwrap().unwrap();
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
        let session = Session::new();
        session.open(&path).unwrap();
        // The empty primary HDU is skipped: the first image is HDU 1.
        assert_eq!(session.snapshot().unwrap().summary().hdu, 1);
        assert_eq!(session.pixel_at(0.0, 0.0).unwrap().raw, vec![100.0]);
        session.select(1, 1).unwrap();
        assert_eq!(session.snapshot().unwrap().summary().plane, 1);
        assert_eq!(session.pixel_at(0.0, 0.0).unwrap().raw, vec![1100.0]);
    }

    #[test]
    fn a_missing_hdu_is_an_error_and_keeps_the_open_image() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(4, 4, |_, _| 7));
        let session = Session::new();
        session.open(&path).unwrap();
        assert!(session.select(5, 0).is_err());
        assert_eq!(session.snapshot().unwrap().summary().width, 4);
    }

    #[test]
    fn a_broken_file_is_an_error_and_keeps_the_previous_image() {
        let dir = TempDir::new();
        let good = dir.write("a.fits", &u16_fits(4, 4, |_, _| 7));
        let bad = dir.write("b.fits", &broken_fits());
        let session = Session::new();
        session.open(&good).unwrap();
        assert!(session.open(&bad).is_err());
        assert_eq!(session.snapshot().unwrap().document().path, good);
    }

    #[test]
    fn a_file_without_any_image_reports_it() {
        let dir = TempDir::new();
        let path = dir.write("empty.fits", &hdu(SIMPLE, 8, &[], &[], &[]));
        let session = Session::new();
        let error = session.open(&path).unwrap_err();
        assert!(matches!(error, SessionError::NoImage), "{error}");
    }

    #[test]
    fn a_snapshot_keeps_rendering_after_another_image_was_installed() {
        let dir = TempDir::new();
        let a = dir.write("a.fits", &u16_fits(4, 4, |_, _| 1000));
        let b = dir.write("b.fits", &u16_fits(6, 6, |_, _| 2000));
        let session = Session::new();
        session.open(&a).unwrap();
        let snapshot = session.snapshot().unwrap();
        session.open(&b).unwrap();
        // The old snapshot is still the 4 x 4 image; the session now holds the 6 x 6 one.
        assert_eq!(snapshot.render(&view(4, 4)).unwrap().len(), 4 * 4 * 4);
        assert_eq!(snapshot.summary().width, 4);
        assert_eq!(snapshot.pixel_at(1.0, 1.0).unwrap().raw, vec![1000.0]);
        assert_eq!(session.snapshot().unwrap().summary().width, 6);
    }

    /// The crate shares the workspace version, so every crate of a release carries the same number.
    #[test]
    fn crate_version_matches_workspace_version() {
        let manifest =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"))
                .expect("workspace manifest is readable");
        let needle = format!("version = \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            manifest.contains(&needle),
            "workspace version is not {}",
            env!("CARGO_PKG_VERSION")
        );
    }
}
