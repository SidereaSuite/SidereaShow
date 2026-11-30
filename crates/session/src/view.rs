//! What the window shows of a decoded image: the view state (Auto, Linked, channel, Debayer) and the image derived from it.
//!
//! A [`Loaded`] is the decoded file and never changes, which is what the cache holds. A [`Shown`] is that file seen through one
//! [`ViewState`]: the debayered image when Debayer is on, its statistics, the stretch and its tables. The state lives in the
//! [`Session`], apart from the images, and is changed atomically; every change counts up a version, and a [`Shown`] made from an
//! older version is dropped instead of installed. So two quick changes never lose the later one, and an image that arrives after
//! it was decoded is always shown with the state of the moment it is installed, not the one of the moment it was requested.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use show_core::{
    BayerPattern, ChannelStats, ChannelView, Histogram, Image, PixelValue, Pyramid, RenderError,
    StretchLut, StretchParams, ViewRequest, auto_stf, build_luts, debayer_bilinear,
    histogram_display_with, histogram_with, render_rgba_with, stats::channel_stats_with,
};

use crate::{ImageSummary, Loaded, SessionError};

/// An image as it is drawn: the pyramid and the statistics of its samples. The histogram of the input values is made on first use
/// and kept, so the panel asking again (or toggling Auto, which keeps the source) costs nothing.
pub(crate) struct Source {
    pyramid: Arc<Pyramid>,
    stats: Vec<ChannelStats>,
    input_histogram: OnceLock<Arc<Histogram>>,
}

impl Source {
    /// Fails with a readable message when the coarser levels of the pyramid cannot be allocated.
    pub(crate) fn new(image: Image) -> Result<Source, RenderError> {
        let pyramid = Arc::new(Pyramid::new(Arc::new(image))?);
        let stats = channel_stats_with(pyramid.image(), pyramid.normaliser());
        Ok(Source {
            pyramid,
            stats,
            input_histogram: OnceLock::new(),
        })
    }

    /// The colour image of the mosaic `image`, `None` when it is too large or does not fit in memory: the window shows the mosaic then.
    pub(crate) fn coloured(image: &Image, pattern: BayerPattern) -> Option<Source> {
        debayer_bilinear(image, pattern)
            .ok()
            .and_then(|colour| Source::new(colour).ok())
    }

    pub(crate) fn pyramid(&self) -> &Pyramid {
        &self.pyramid
    }

    pub(crate) fn stats(&self) -> &[ChannelStats] {
        &self.stats
    }
}

/// The choices of the window about how an image is shown. They belong to the window, not to an image: they stay when the next file
/// is shown, except the two that are about one image only (see [`ViewState::for_next_image`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ViewState {
    /// The Auto choice that carries from file to file; persisted by the app.
    auto: bool,
    /// The choice for the image on screen when it is already stretched (JPEG, PNG, a finished float image). Such an image opens
    /// with Auto off whatever `auto` says, so only an explicit choice on that image can switch it on.
    auto_here: Option<bool>,
    linked: bool,
    channel: ChannelView,
    debayer: bool,
    /// A pattern the user picked for an image whose header has none.
    pattern: Option<BayerPattern>,
}

impl ViewState {
    /// The state of a fresh window: Auto as given (the persisted choice), Linked and Debayer on, all channels.
    pub fn new(auto: bool) -> ViewState {
        ViewState {
            auto,
            auto_here: None,
            linked: true,
            channel: ChannelView::Rgb,
            debayer: true,
            pattern: None,
        }
    }

    /// The state for the next image: what is about one image only (the choice on an already stretched one, a picked pattern) goes.
    /// Another HDU or plane of the same document keeps the picked pattern, and the choice on a stretched image when the next one is
    /// stretched too.
    fn for_next_image(&self, same_document: bool, next: &Loaded) -> ViewState {
        ViewState {
            auto_here: self.auto_here.filter(|_| same_document && next.stretched()),
            pattern: self.pattern.filter(|_| same_document),
            ..self.clone()
        }
    }

    /// The state the second image of a comparison is shown with: the same choices as the image on screen. The choice made on an
    /// already stretched image belongs to that image; it carries over only to another stretched one (as it does when browsing). A picked
    /// Bayer pattern is for one image only: it applies to the second image only when that is the same document.
    fn for_compare(&self, second: &Loaded, same_document: bool) -> ViewState {
        ViewState {
            auto_here: self.auto_here.filter(|_| second.stretched()),
            pattern: self.pattern.filter(|_| same_document),
            ..self.clone()
        }
    }

    /// Whether Debayer is on: the neighbours of a Bayer frame are prepared in colour only then.
    pub fn debayer_enabled(&self) -> bool {
        self.debayer
    }

    /// The Auto choice that carries from file to file (what the app stores in its settings).
    pub fn auto_preference(&self) -> bool {
        self.auto
    }

    /// Whether Auto is on for `loaded`.
    fn auto_for(&self, loaded: &Loaded) -> bool {
        self.auto_here.unwrap_or(self.auto && !loaded.stretched())
    }

    /// The pattern the image is debayered with, `None` when it is shown as it is. The header wins over a picked pattern.
    fn debayer_pattern(&self, image: &Image) -> Option<BayerPattern> {
        if !self.debayer || image.planes.len() != 1 {
            return None;
        }
        image.cfa.or(self.pattern)
    }

    fn set_auto(&mut self, on: bool, loaded: &Loaded) {
        if loaded.stretched() {
            self.auto_here = Some(on);
        } else {
            self.auto = on;
            self.auto_here = None;
        }
    }
}

/// Which histogram of an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistogramKind {
    /// The values of the file (on the display range), before the stretch.
    Input,
    /// The values after the stretch, what the screen shows.
    Display,
}

/// Debayer as the window sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebayerInfo {
    /// The header says the frame is a colour-camera mosaic (a `BAYERPAT` card, even an unreadable one), or a pattern was picked: the
    /// section shows the switch, with a pattern list when the header has no usable pattern.
    pub available: bool,
    /// The image is shown debayered right now.
    pub enabled: bool,
    /// The pattern in use or picked, from the header or from the user.
    pub pattern: Option<BayerPattern>,
    pub from_header: bool,
    /// Debayer is on, but the colour image of this frame is too large or does not fit in memory, so the mosaic is shown.
    pub failed: bool,
}

/// Everything the window shows about the view of the current image.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewInfo {
    /// Identifies the image on screen: it changes with every file (HDU, plane) that is installed and stays through view changes, so the
    /// window can tell the answer of a change for an image that has been replaced meanwhile.
    pub image_id: u64,
    pub auto: bool,
    pub linked: bool,
    pub channel: ChannelView,
    /// Planes of the image on screen: 3 once debayered.
    pub channels: usize,
    pub debayer: DebayerInfo,
    /// Black and white point of the stretch on the display range (0 and 1 when Auto is off).
    pub black: [f32; 3],
    pub white: [f32; 3],
}

/// A decoded image seen through one view state. Immutable and shared by `Arc`: a caller takes a snapshot ([`Session::snapshot`])
/// and renders or reads pixels from it without holding any lock.
pub struct Shown {
    id: u64,
    loaded: Arc<Loaded>,
    source: Arc<Source>,
    /// The pattern `source` was debayered with, `None` when it is the file's own image.
    debayered: Option<BayerPattern>,
    /// The pattern the colour image could not be made for (too large or no memory): `source` is the mosaic.
    colour_failed: Option<BayerPattern>,
    auto: bool,
    linked: bool,
    channel: ChannelView,
    pattern: Option<BayerPattern>,
    stretch: StretchParams,
    luts: Arc<Vec<StretchLut>>,
    display_histogram: OnceLock<Arc<Histogram>>,
}

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shown")
            .field("loaded", &self.loaded)
            .field("auto", &self.auto)
            .field("debayered", &self.debayered)
            .finish_non_exhaustive()
    }
}

impl Shown {
    /// `loaded` seen through `state`. `previous` is a [`Shown`] of the same `loaded` whose debayered image and stretch tables are
    /// reused when `state` leaves them unchanged (switching Auto must not debayer again, switching the channel must not do anything).
    pub(crate) fn derive(
        loaded: &Arc<Loaded>,
        state: &ViewState,
        previous: Option<&Shown>,
    ) -> Shown {
        let previous = previous.filter(|p| Arc::ptr_eq(&p.loaded, loaded));
        let pattern = state.debayer_pattern(loaded.image());
        let mut colour_failed = None;
        let source = match (pattern, previous) {
            (None, _) => Arc::clone(loaded.source()),
            (Some(p), Some(prev)) if prev.debayered == Some(p) => Arc::clone(&prev.source),
            // The colour image did not fit before: show the mosaic again without another attempt.
            (Some(p), Some(prev)) if prev.colour_failed == Some(p) => {
                colour_failed = Some(p);
                Arc::clone(loaded.source())
            }
            // Made ahead of time by the prefetch, or now.
            (Some(p), _) => match loaded.debayered(p) {
                Some(ready) => Arc::clone(ready),
                None => match Source::coloured(loaded.image(), p) {
                    Some(made) => Arc::new(made),
                    None => {
                        colour_failed = Some(p);
                        Arc::clone(loaded.source())
                    }
                },
            },
        };
        let auto = state.auto_for(loaded);
        let stretch = if auto {
            auto_stf(source.stats(), state.linked)
        } else {
            StretchParams::linear()
        };
        let luts = match previous {
            Some(prev) if Arc::ptr_eq(&prev.source, &source) && prev.stretch == stretch => {
                Arc::clone(&prev.luts)
            }
            _ => Arc::new(build_luts(source.pyramid(), &stretch)),
        };
        // A mono image shows its one channel whatever was picked.
        let channel = if source.pyramid().image().planes.len() == 3 {
            state.channel
        } else {
            ChannelView::Rgb
        };
        Shown {
            id: previous.map_or(0, |p| p.id),
            loaded: Arc::clone(loaded),
            source,
            debayered: pattern.filter(|_| colour_failed.is_none()),
            colour_failed,
            auto,
            linked: state.linked,
            channel,
            pattern: state.pattern,
            stretch,
            luts,
            display_histogram: OnceLock::new(),
        }
    }

    pub fn document(&self) -> &show_io::Document {
        self.loaded.document()
    }

    /// The decoded file this is a view of (what the cache holds).
    pub fn loaded(&self) -> &Arc<Loaded> {
        &self.loaded
    }

    /// The image as drawn: the debayered one when Debayer is on.
    pub fn image(&self) -> &Image {
        self.source.pyramid().image()
    }

    pub fn stretch(&self) -> StretchParams {
        self.stretch
    }

    /// The channel view in use. A mono image always shows its one channel.
    pub fn channel(&self) -> ChannelView {
        self.channel
    }

    /// The visible part of the image as RGBA. The channel of `req` is ignored: it is part of the view state.
    pub fn render(&self, req: &ViewRequest) -> Result<Vec<u8>, SessionError> {
        let req = ViewRequest {
            channel: self.channel,
            ..*req
        };
        Ok(render_rgba_with(self.source.pyramid(), &req, &self.luts)?)
    }

    /// Values of the pixel containing the image point `(x, y)`, `None` outside the image. Debayered: the colour values.
    pub fn pixel_at(&self, x: f64, y: f64) -> Option<PixelValue> {
        self.source.pyramid().pixel_at(x, y)
    }

    /// Bytes of sample data of the image on screen, the debayered image included.
    pub fn bytes(&self) -> usize {
        self.source.pyramid().bytes()
    }

    pub fn summary(&self) -> ImageSummary {
        let mut summary = self.loaded.summary();
        let image = self.image();
        summary.channels = image.planes.len();
        summary
    }

    pub fn view_info(&self) -> ViewInfo {
        let base = self.loaded.image();
        let pattern = base.cfa.or(self.pattern);
        ViewInfo {
            image_id: self.id,
            auto: self.auto,
            linked: self.linked,
            channel: self.channel,
            channels: self.image().planes.len(),
            debayer: DebayerInfo {
                available: base.planes.len() == 1
                    && !base.nonlinear
                    && (self.loaded.bayer_hint() || self.pattern.is_some()),
                enabled: self.debayered.is_some(),
                pattern,
                from_header: base.cfa.is_some(),
                failed: self.colour_failed.is_some(),
            },
            black: self.stretch.black,
            white: self.stretch.white,
        }
    }

    /// The histogram of the image on screen: 4096 bins per channel and luminance. Made once per image and stretch.
    pub fn histogram(&self, kind: HistogramKind) -> Arc<Histogram> {
        let pyramid = self.source.pyramid();
        match kind {
            HistogramKind::Input => {
                Arc::clone(self.source.input_histogram.get_or_init(|| {
                    Arc::new(histogram_with(pyramid.image(), pyramid.normaliser()))
                }))
            }
            HistogramKind::Display => Arc::clone(self.display_histogram.get_or_init(|| {
                Arc::new(histogram_display_with(
                    pyramid.image(),
                    pyramid.normaliser(),
                    &self.stretch,
                ))
            })),
        }
    }
}

/// A view change that has been recorded in the state and waits for its image: made by [`Session::begin`], finished by
/// [`Session::commit`].
pub(crate) struct Pending {
    base: Arc<Shown>,
    state: ViewState,
    version: u64,
}

impl Pending {
    /// The image for the state this change produced.
    pub(crate) fn derive(&self) -> Shown {
        Shown::derive(&self.base.loaded, &self.state, Some(&self.base))
    }
}

/// The second image of a comparison (SIDSHOW-20): the decoded image and what it looked like for the state it was last made for.
struct Compare {
    loaded: Arc<Loaded>,
    /// Identifies this image to the window (counts up with every image put in the slot).
    id: u64,
    /// The image seen through `state`; made again when the view state changes (see [`Session::compare_snapshot`]).
    shown: Option<(ViewState, Arc<Shown>)>,
}

struct Inner {
    shown: Option<Arc<Shown>>,
    compare: Option<Compare>,
    compare_ids: u64,
    state: ViewState,
    /// Counts up with every change of the state and every installed image. Work that started under an older version is dropped.
    version: u64,
}

/// The image on screen and the view state, behind one short lock. Every method takes `&self`; the lock is held for a pointer swap,
/// a pointer clone or a few field writes, never for decoding, debayering or rendering.
pub struct Session {
    inner: Mutex<Inner>,
    /// Serialises the derive of the second image (see [`Session::compare_snapshot`]); never held together with `inner` by a caller.
    compare_derive: Mutex<()>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self::with_state(ViewState::new(true))
    }

    /// A session whose first state has the given Auto choice (the one stored in the settings).
    pub fn with_auto(auto: bool) -> Self {
        Self::with_state(ViewState::new(auto))
    }

    fn with_state(state: ViewState) -> Self {
        Session {
            inner: Mutex::new(Inner {
                shown: None,
                compare: None,
                compare_ids: 0,
                state,
                version: 0,
            }),
            compare_derive: Mutex::new(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The current image for use outside the lock.
    pub fn snapshot(&self) -> Option<Arc<Shown>> {
        self.lock().shown.clone()
    }

    /// The view state as it is now.
    pub fn view_state(&self) -> ViewState {
        self.lock().state.clone()
    }

    /// Runs `f` under the session lock, so a check and the work that depends on it cannot be interleaved with an install.
    pub fn guarded<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.lock();
        f()
    }

    /// Makes `loaded` the current image, seen through the view state of the moment of the swap. The derived image is made outside
    /// the lock; if the state changed meanwhile, it is made again (cheaply: the debayered image is reused when it still fits).
    /// `commit` runs under the lock right before the swap and decides whether the install goes ahead (a newer request may have
    /// taken over); `None` is returned when it says no.
    pub fn show(&self, loaded: Arc<Loaded>, commit: impl FnOnce() -> bool) -> Option<Arc<Shown>> {
        self.show_if(loaded, || true, commit)
    }

    /// [`Session::show`] that also asks `wanted` (outside the lock) before every derive: a request that was overtaken while it waited
    /// does not debayer a frame nobody will see. `None` when it is not wanted any more.
    pub fn show_if(
        &self,
        loaded: Arc<Loaded>,
        wanted: impl Fn() -> bool,
        commit: impl FnOnce() -> bool,
    ) -> Option<Arc<Shown>> {
        self.show_with(loaded, wanted, commit, || {})
    }

    pub(crate) fn show_with(
        &self,
        loaded: Arc<Loaded>,
        wanted: impl Fn() -> bool,
        commit: impl FnOnce() -> bool,
        mut after_derive: impl FnMut(),
    ) -> Option<Arc<Shown>> {
        let mut previous: Option<Shown> = None;
        loop {
            if !wanted() {
                return None;
            }
            let (state, version) = {
                let inner = self.lock();
                let same_document = inner
                    .shown
                    .as_ref()
                    .is_some_and(|shown| shown.loaded.same_document(&loaded));
                (
                    inner.state.for_next_image(same_document, &loaded),
                    inner.version,
                )
            };
            let shown = Shown::derive(&loaded, &state, previous.as_ref());
            after_derive();
            let mut inner = self.lock();
            if inner.version != version {
                drop(inner);
                previous = Some(shown);
                continue;
            }
            if !commit() {
                return None;
            }
            inner.state = state;
            inner.version += 1;
            let mut shown = shown;
            shown.id = inner.version;
            let shown = Arc::new(shown);
            inner.shown = Some(Arc::clone(&shown));
            return Some(shown);
        }
    }

    /// Records a change of the view state and returns what is needed to make its image. The change is applied to the shared state
    /// at once, so a second change made before the first one is finished builds on it.
    pub(crate) fn begin(
        &self,
        change: impl FnOnce(&mut ViewState, &Loaded),
    ) -> Result<Pending, SessionError> {
        let mut inner = self.lock();
        let base = inner.shown.clone().ok_or(SessionError::NotOpen)?;
        change(&mut inner.state, &base.loaded);
        inner.version += 1;
        Ok(Pending {
            base,
            state: inner.state.clone(),
            version: inner.version,
        })
    }

    /// Installs the image of a change unless something newer happened since: another change (whose image has the whole state in it)
    /// or another file. `None` then.
    pub(crate) fn commit(&self, pending: Pending, next: Shown) -> Option<Arc<Shown>> {
        let mut inner = self.lock();
        if inner.version != pending.version {
            return None;
        }
        let next = Arc::new(next);
        inner.shown = Some(Arc::clone(&next));
        Some(next)
    }

    /// Changes the view state and shows the result. `None` when a newer change or file took over before this one was ready; the
    /// state keeps the change all the same.
    pub fn update(
        &self,
        change: impl FnOnce(&mut ViewState, &Loaded),
    ) -> Result<Option<Arc<Shown>>, SessionError> {
        let pending = self.begin(change)?;
        let next = pending.derive();
        Ok(self.commit(pending, next))
    }

    pub fn set_auto(&self, on: bool) -> Result<Option<Arc<Shown>>, SessionError> {
        self.update(|state, loaded| state.set_auto(on, loaded))
    }

    pub fn set_linked(&self, on: bool) -> Result<Option<Arc<Shown>>, SessionError> {
        self.update(|state, _| state.linked = on)
    }

    pub fn set_channel_view(&self, view: ChannelView) -> Result<Option<Arc<Shown>>, SessionError> {
        self.update(|state, _| state.channel = view)
    }

    /// Switches Debayer. `pattern` is the pattern the user picked for an image without a header pattern; picking one switches
    /// Debayer on. A file with a header pattern keeps it.
    pub fn set_debayer(
        &self,
        enabled: bool,
        pattern: Option<BayerPattern>,
    ) -> Result<Option<Arc<Shown>>, SessionError> {
        self.update(|state, loaded| {
            state.debayer = enabled;
            if let Some(pattern) = pattern.filter(|_| loaded.image().cfa.is_none()) {
                state.pattern = Some(pattern);
            }
        })
    }

    /// Opens a file and shows its first image (the app goes through the library instead).
    ///
    /// Hidden from the docs: only tests call it, the app goes through the other paths of this crate.
    #[doc(hidden)]
    pub fn open(&self, path: &Path) -> Result<(), SessionError> {
        self.show(Arc::new(Loaded::load(path)?), || true);
        Ok(())
    }

    /// Switches to another HDU or cube plane of the open document.
    ///
    /// Hidden from the docs: only tests call it, the app goes through the other paths of this crate.
    #[doc(hidden)]
    pub fn select(&self, hdu: usize, plane: usize) -> Result<(), SessionError> {
        let base = self.snapshot().ok_or(SessionError::NotOpen)?;
        self.show(Arc::new(base.loaded.select(hdu, plane)?), || true);
        Ok(())
    }

    /// Puts `loaded` into the second slot of a comparison (SIDSHOW-20), replacing the image that was there. `commit` runs under the
    /// lock right before and decides whether it goes ahead (a newer request may have taken over); `None` when it says no, else the
    /// id of the image in the slot. The slot holds the decoded image only; what it looks like is made on the first
    /// [`Session::compare_snapshot`].
    pub fn set_compare(&self, loaded: Arc<Loaded>, commit: impl FnOnce() -> bool) -> Option<u64> {
        let mut inner = self.lock();
        if !commit() {
            return None;
        }
        inner.compare_ids += 1;
        let id = inner.compare_ids;
        let replaced = inner.compare.replace(Compare {
            loaded,
            id,
            shown: None,
        });
        drop(inner);
        // The image that was there is freed outside the lock: it may be the last reference to a large debayered frame.
        drop(replaced);
        Some(id)
    }

    /// Empties the second slot.
    pub fn clear_compare(&self) {
        self.clear_compare_if(|| true);
    }

    /// Empties the second slot if `commit`, which runs under the lock like the one of [`Session::set_compare`], says so; false
    /// when it refuses (a newer request took over). The slot is emptied and `commit` decided in one step, so a close that was
    /// overtaken cannot empty the slot a newer open has just filled.
    pub fn clear_compare_if(&self, commit: impl FnOnce() -> bool) -> bool {
        let taken = {
            let mut inner = self.lock();
            if !commit() {
                return false;
            }
            inner.compare.take()
        };
        // Freed here, outside the lock.
        drop(taken);
        true
    }

    /// The second image seen through the view state of the session, for use outside the lock; `None` when the slot is empty. The
    /// image is derived when it is asked for: after a change of the state (Auto, Linked, channel, Debayer) the next call makes it again
    /// (reusing the debayered image and the stretch tables where the change leaves them alone), and while nothing changed it hands
    /// out the one it made. It always follows the state of the moment, so the two images of a comparison are never out of step.
    pub fn compare_snapshot(&self) -> Option<Arc<Shown>> {
        // One derive at a time: a render and a pixel read-out asked for together must not debayer the same frame twice.
        let _derive = self
            .compare_derive
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (loaded, id, state, previous) = {
            let inner = self.lock();
            let compare = inner.compare.as_ref()?;
            let same_document = inner
                .shown
                .as_ref()
                .is_some_and(|shown| shown.loaded.same_document(&compare.loaded));
            let state = inner.state.for_compare(&compare.loaded, same_document);
            if let Some((made_for, shown)) = &compare.shown
                && *made_for == state
            {
                return Some(Arc::clone(shown));
            }
            (
                Arc::clone(&compare.loaded),
                compare.id,
                state,
                compare.shown.as_ref().map(|(_, shown)| Arc::clone(shown)),
            )
        };
        let mut shown = Shown::derive(&loaded, &state, previous.as_deref());
        shown.id = id;
        let shown = Arc::new(shown);
        let mut inner = self.lock();
        // The slot may have been given another image or emptied while this was made: then the result is still right for the caller's
        // snapshot but is not kept.
        if let Some(compare) = inner.compare.as_mut()
            && compare.id == id
        {
            compare.shown = Some((state, Arc::clone(&shown)));
        }
        Some(shown)
    }

    /// The file of the second image of a comparison, `None` without one. Cheap: nothing is made (the export asks, to never write over it).
    pub fn compare_path(&self) -> Option<std::path::PathBuf> {
        let inner = self.lock();
        Some(inner.compare.as_ref()?.loaded.document().path.clone())
    }

    /// Planes the second image has (3 once debayered) with the view state of this moment, `None` without a comparison. Cheap: it does
    /// not make the image, it works out what [`Session::compare_snapshot`] would show (a colour image over the sample limit is
    /// foreseen; one that does not fit in memory is not: the window then shows the mosaic and counts it as colour until the next change).
    pub fn compare_channels(&self) -> Option<usize> {
        let inner = self.lock();
        let compare = inner.compare.as_ref()?;
        let same_document = inner
            .shown
            .as_ref()
            .is_some_and(|shown| shown.loaded.same_document(&compare.loaded));
        let state = inner.state.for_compare(&compare.loaded, same_document);
        let image = compare.loaded.image();
        // Too large for its colour image: B shows its mosaic (an image that does not fit in memory is not foreseen here, see above).
        Some(
            if state.debayer_pattern(image).is_some()
                && show_core::colour_fits(image.width, image.height)
            {
                3
            } else {
                image.planes.len()
            },
        )
    }

    /// The visible part of the image on screen as RGBA.
    ///
    /// Hidden from the docs: only tests call it, the app goes through the other paths of this crate.
    #[doc(hidden)]
    pub fn render(&self, req: &ViewRequest) -> Result<Vec<u8>, SessionError> {
        self.snapshot().ok_or(SessionError::NotOpen)?.render(req)
    }

    /// Values of the pixel containing the image point `(x, y)`, `None` outside the image or without an image.
    ///
    /// Hidden from the docs: only tests call it, the app goes through the other paths of this crate.
    #[doc(hidden)]
    pub fn pixel_at(&self, x: f64, y: f64) -> Option<PixelValue> {
        self.snapshot()?.pixel_at(x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SIMPLE, TempDir, f32_fits, hdu, u16_fits, u16_fits_with};
    use show_core::StretchMode;

    const RGGB: &str = "BAYERPAT= 'RGGB    '";
    /// A colour-camera frame whose pattern the reader does not know: the header calls it Bayer, `cfa` stays empty.
    const UNKNOWN_PATTERN: &str = "BAYERPAT= 'XXXX    '";

    /// A colour-camera frame with the header pattern `RGGB` (of the first stored row) in which every red site holds 3000, every green
    /// one 2000 and every blue one 1000, so a debayered pixel away from the border is exactly (3000, 2000, 1000).
    fn bayer_fits(cards: &[&str]) -> Vec<u8> {
        u16_fits_with(
            16,
            16,
            |x, y| match (x % 2, y % 2) {
                (0, 0) => 3000,
                (1, 1) => 1000,
                _ => 2000,
            },
            cards,
        )
    }

    fn mono_file(dir: &TempDir, name: &str) -> std::path::PathBuf {
        dir.write(name, &u16_fits(16, 16, |x, y| 500 + (x * y) as u16))
    }

    fn bayer_file(dir: &TempDir, name: &str, cards: &[&str]) -> std::path::PathBuf {
        dir.write(name, &bayer_fits(cards))
    }

    /// A float image within 0..1 with a bright background: the reader cannot tell it is stretched, the default rule can.
    fn stretched_file(dir: &TempDir, name: &str) -> std::path::PathBuf {
        dir.write(
            name,
            &f32_fits(16, 16, |x, y| 0.5 + 0.01 * ((x + y) % 8) as f32),
        )
    }

    fn open(path: &std::path::Path) -> Arc<Loaded> {
        Arc::new(Loaded::load(path).unwrap())
    }

    fn info(session: &Session) -> ViewInfo {
        session.snapshot().unwrap().view_info()
    }

    fn centre(session: &Session) -> Vec<f32> {
        session.pixel_at(8.5, 8.5).unwrap().raw
    }

    // ---- comparison (SIDSHOW-20) -------------------------------------------------------------------------------------

    /// A ramp of `base + x + 16 * y` in FITS rows (row 0 is the bottom one), so displayed row `y` holds `base + x + 16 * (15 - y)`;
    /// the brightness is told apart by `base`.
    fn ramp_file(dir: &TempDir, name: &str, base: u16) -> std::path::PathBuf {
        dir.write(
            name,
            &u16_fits(16, 16, move |x, y| base + (x + 16 * y) as u16),
        )
    }

    #[test]
    fn the_second_slot_holds_another_image_next_to_the_one_on_screen() {
        let dir = TempDir::new();
        let session = Session::new();
        assert!(session.compare_snapshot().is_none());
        session.open(&ramp_file(&dir, "a.fits", 1000)).unwrap();
        let id = session
            .set_compare(open(&ramp_file(&dir, "b.fits", 5000)), || true)
            .expect("the image went into the slot");
        let b = session.compare_snapshot().expect("the slot is filled");
        assert_eq!(b.view_info().image_id, id);
        assert_eq!(b.pixel_at(2.5, 1.5).unwrap().raw, vec![5226.0]);
        assert_eq!(session.pixel_at(2.5, 1.5).unwrap().raw, vec![1226.0]);
        session.clear_compare();
        assert!(session.compare_snapshot().is_none());
        assert!(session.snapshot().is_some(), "the image on screen stays");
    }

    #[test]
    fn a_new_image_in_the_slot_has_a_new_id_and_a_refused_one_changes_nothing() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&ramp_file(&dir, "a.fits", 1000)).unwrap();
        let first = session
            .set_compare(open(&ramp_file(&dir, "b.fits", 2000)), || true)
            .unwrap();
        let second = session
            .set_compare(open(&ramp_file(&dir, "c.fits", 3000)), || true)
            .unwrap();
        assert_ne!(first, second);
        assert!(
            session
                .set_compare(open(&ramp_file(&dir, "d.fits", 4000)), || false)
                .is_none()
        );
        let b = session.compare_snapshot().unwrap();
        assert_eq!(b.view_info().image_id, second);
        assert_eq!(b.pixel_at(0.5, 0.5).unwrap().raw, vec![3240.0]);
    }

    #[test]
    fn both_images_follow_the_same_view_state_and_each_has_its_own_stretch() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&ramp_file(&dir, "a.fits", 1000)).unwrap();
        session
            .set_compare(open(&ramp_file(&dir, "b.fits", 20_000)), || true)
            .unwrap();
        let a = session.snapshot().unwrap().view_info();
        let b = session.compare_snapshot().unwrap().view_info();
        assert!(a.auto && b.auto);
        // The auto stretch is worked out from each image's own statistics.
        assert_ne!(a.black, b.black);

        session.set_auto(false).unwrap().unwrap();
        let b = session.compare_snapshot().unwrap().view_info();
        assert!(!b.auto, "Auto off reaches the second image");
        assert_eq!((b.black, b.white), ([0.0; 3], [1.0; 3]));
    }

    #[test]
    fn the_second_image_is_debayered_and_shown_raw_with_the_switch_of_the_session() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        session
            .set_compare(open(&bayer_file(&dir, "b.fits", &[RGGB])), || true)
            .unwrap();
        let colour = session.compare_snapshot().unwrap();
        assert_eq!(colour.view_info().channels, 3);
        assert_eq!(
            colour.pixel_at(8.5, 8.5).unwrap().raw,
            vec![3000.0, 2000.0, 1000.0]
        );
        // The unchanged state gives back the image that was made, not a second debayer.
        assert!(Arc::ptr_eq(&colour, &session.compare_snapshot().unwrap()));

        session.set_debayer(false, None).unwrap().unwrap();
        assert_eq!(session.compare_snapshot().unwrap().view_info().channels, 1);
        session.set_debayer(true, None).unwrap().unwrap();
        assert_eq!(session.compare_snapshot().unwrap().view_info().channels, 3);
    }

    #[test]
    fn two_callers_asking_for_the_second_image_at_once_share_one_derive() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        session
            .set_compare(open(&bayer_file(&dir, "b.fits", &[RGGB])), || true)
            .unwrap();
        let (one, two) = std::thread::scope(|scope| {
            let first = scope.spawn(|| session.compare_snapshot().unwrap());
            let second = scope.spawn(|| session.compare_snapshot().unwrap());
            (first.join().unwrap(), second.join().unwrap())
        });
        assert!(Arc::ptr_eq(&one, &two));
    }

    #[test]
    fn a_clear_that_is_refused_leaves_the_second_image_and_one_that_is_not_empties_it() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&ramp_file(&dir, "a.fits", 1000)).unwrap();
        session
            .set_compare(open(&ramp_file(&dir, "b.fits", 2000)), || true)
            .unwrap();
        assert!(!session.clear_compare_if(|| false));
        assert!(session.compare_snapshot().is_some());
        assert!(session.clear_compare_if(|| true));
        assert!(session.compare_snapshot().is_none());
    }

    #[test]
    fn the_second_image_is_not_changed_by_another_file_on_screen() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&ramp_file(&dir, "a.fits", 1000)).unwrap();
        session
            .set_compare(open(&ramp_file(&dir, "b.fits", 5000)), || true)
            .unwrap();
        session.open(&ramp_file(&dir, "c.fits", 9000)).unwrap();
        assert_eq!(
            session
                .compare_snapshot()
                .unwrap()
                .pixel_at(0.5, 0.5)
                .unwrap()
                .raw,
            vec![5240.0]
        );
        assert_eq!(session.pixel_at(0.5, 0.5).unwrap().raw, vec![9240.0]);
    }

    #[test]
    fn the_planes_of_the_second_image_follow_debayer_without_making_it() {
        let dir = TempDir::new();
        let session = Session::new();
        assert_eq!(session.compare_channels(), None);
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        session
            .set_compare(open(&bayer_file(&dir, "b.fits", &[RGGB])), || true)
            .unwrap();
        assert_eq!(session.compare_channels(), Some(3));
        session.set_debayer(false, None).unwrap().unwrap();
        assert_eq!(session.compare_channels(), Some(1));
        session.set_debayer(true, None).unwrap().unwrap();
        assert_eq!(session.compare_channels(), Some(3));
        // What it says is what the image then has.
        assert_eq!(session.compare_snapshot().unwrap().image().planes.len(), 3);
        session.clear_compare_if(|| true);
        assert_eq!(session.compare_channels(), None);
    }

    /// A second image whose colour image is over the sample limit shows its mosaic, and says one plane, not three.
    #[test]
    fn the_planes_of_a_second_image_too_large_for_colour_stay_one() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let big = too_large_for_colour(Loaded::load(&bayer_file(&dir, "b.fits", &[RGGB])).unwrap());
        session.set_compare(Arc::new(big), || true).unwrap();
        // Its colour image is refused by the sample limit, so B shows its mosaic: one plane, as `compare_snapshot` makes it.
        assert_eq!(session.compare_channels(), Some(1));
        assert_eq!(session.compare_snapshot().unwrap().image().planes.len(), 1);
    }

    /// A header-less colour frame gets the pattern its user picked; a mono frame beside it must not be debayered with it.
    #[test]
    fn a_pattern_picked_for_the_first_image_is_not_applied_to_the_second() {
        let dir = TempDir::new();
        let session = Session::new();
        session
            .open(&bayer_file(&dir, "a.fits", &[UNKNOWN_PATTERN]))
            .unwrap();
        session
            .set_debayer(true, Some(BayerPattern::Rggb))
            .unwrap()
            .unwrap();
        assert_eq!(session.snapshot().unwrap().image().planes.len(), 3);
        session
            .set_compare(open(&mono_file(&dir, "b.fits")), || true)
            .unwrap();
        let second = session.compare_snapshot().unwrap();
        assert_eq!(
            second.image().planes.len(),
            1,
            "B was debayered with A's pattern"
        );
        assert!(!second.view_info().debayer.enabled);
        // The first image keeps its picked pattern.
        assert_eq!(session.snapshot().unwrap().image().planes.len(), 3);
    }

    #[test]
    fn an_already_stretched_second_image_opens_with_auto_off_like_any_stretched_image() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&ramp_file(&dir, "a.fits", 1000)).unwrap();
        session
            .set_compare(open(&stretched_file(&dir, "b.fits")), || true)
            .unwrap();
        assert!(session.snapshot().unwrap().view_info().auto);
        assert!(!session.compare_snapshot().unwrap().view_info().auto);
    }

    #[test]
    fn a_debayered_image_made_ahead_of_time_is_the_one_that_is_shown() {
        let dir = TempDir::new();
        let loaded = Arc::new(
            Loaded::load(&bayer_file(&dir, "a.fits", &[RGGB]))
                .unwrap()
                .with_debayer(),
        );
        let ready = loaded
            .debayered(BayerPattern::Gbrg)
            .expect("the debayered image was made");
        let session = Session::new();
        session.show(Arc::clone(&loaded), || true).unwrap();
        let shown = session.snapshot().unwrap();
        assert!(Arc::ptr_eq(&shown.source, ready), "it was made again");
        assert_eq!(centre(&session), vec![3000.0, 2000.0, 1000.0]);
        // Switching Debayer off shows the mosaic, on again the ready image.
        session.set_debayer(false, None).unwrap().unwrap();
        assert!(!Arc::ptr_eq(&session.snapshot().unwrap().source, ready));
        session.set_debayer(true, None).unwrap().unwrap();
        assert!(Arc::ptr_eq(&session.snapshot().unwrap().source, ready));
    }

    /// `base` with a claimed size of 2^30 samples (and a plane that is far smaller): the colour image would hold three times the
    /// sample limit, so it is refused before anything is allocated.
    fn too_large_for_colour(base: Loaded) -> Loaded {
        let mut image = base.image().clone();
        (image.width, image.height) = (1 << 15, 1 << 15);
        Loaded {
            source: Arc::new(Source::new(image).unwrap()),
            ..base
        }
    }

    #[test]
    fn a_mosaic_too_large_for_its_colour_image_is_shown_as_the_mosaic_and_says_so() {
        let dir = TempDir::new();
        let loaded = Arc::new(too_large_for_colour(
            Loaded::load(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap(),
        ));
        let session = Session::new();
        session.show(Arc::clone(&loaded), || true).unwrap();
        let shown = session.snapshot().unwrap();
        let info = shown.view_info();
        assert_eq!(shown.image().planes.len(), 1, "the mosaic is shown");
        assert!(!info.debayer.enabled);
        assert!(info.debayer.failed);
        assert!(
            info.debayer.available,
            "the switch stays, the frame is a Bayer frame"
        );
        // A change that does not touch the colour keeps the answer (Auto toggled: no second attempt, still the mosaic).
        session.set_auto(false).unwrap().unwrap();
        let again = session.snapshot().unwrap();
        assert!(again.view_info().debayer.failed);
        assert_eq!(again.image().planes.len(), 1);
        // Switching Debayer off is an ordinary choice, not a failure.
        session.set_debayer(false, None).unwrap().unwrap();
        assert!(!session.snapshot().unwrap().view_info().debayer.failed);
    }

    #[test]
    fn the_prefetch_leaves_a_mosaic_too_large_for_colour_as_it_is() {
        let dir = TempDir::new();
        let loaded =
            too_large_for_colour(Loaded::load(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap())
                .with_debayer();
        assert!(!loaded.has_debayered());
    }

    #[test]
    fn a_mosaic_without_a_pattern_in_the_header_has_nothing_ready() {
        let dir = TempDir::new();
        let loaded = Loaded::load(&mono_file(&dir, "a.fits"))
            .unwrap()
            .with_debayer();
        assert!(!loaded.has_debayered());
    }

    #[test]
    fn a_bayer_file_is_shown_in_colour_and_raw_when_debayer_is_off() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap();
        let on = info(&session);
        assert!(on.debayer.available && on.debayer.enabled && on.debayer.from_header);
        assert_eq!(on.debayer.pattern, Some(BayerPattern::Gbrg));
        assert_eq!(on.channels, 3);
        assert_eq!(centre(&session), vec![3000.0, 2000.0, 1000.0]);

        session.set_debayer(false, None).unwrap().unwrap();
        let raw = info(&session);
        assert!(!raw.debayer.enabled && raw.debayer.available);
        assert_eq!(raw.channels, 1);
        assert_eq!(centre(&session).len(), 1);

        session.set_debayer(true, None).unwrap().unwrap();
        assert_eq!(centre(&session), vec![3000.0, 2000.0, 1000.0]);
    }

    #[test]
    fn switching_debayer_works_from_the_decoded_image_without_reading_the_file_again() {
        let dir = TempDir::new();
        let path = bayer_file(&dir, "a.fits", &[RGGB]);
        let session = Session::new();
        session.open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let off = session.set_debayer(false, None);
        assert!(off.is_ok(), "{off:?}");
        off.unwrap().unwrap();
        assert_eq!(info(&session).channels, 1);
        let on = session.set_debayer(true, None);
        assert!(on.is_ok(), "{on:?}");
        on.unwrap().unwrap();
        assert_eq!(centre(&session), vec![3000.0, 2000.0, 1000.0]);
    }

    #[test]
    fn a_pattern_can_be_picked_for_a_file_without_one_and_goes_with_the_file() {
        let dir = TempDir::new();
        let session = Session::new();
        session
            .open(&bayer_file(&dir, "a.fits", &[UNKNOWN_PATTERN]))
            .unwrap();
        let none = info(&session);
        assert!(none.debayer.available && !none.debayer.enabled && !none.debayer.from_header);
        assert_eq!(none.debayer.pattern, None);
        // Switching Debayer on without a pattern changes nothing.
        session.set_debayer(true, None).unwrap().unwrap();
        assert_eq!(info(&session).channels, 1);

        session
            .set_debayer(true, Some(BayerPattern::Gbrg))
            .unwrap()
            .unwrap();
        let picked = info(&session);
        assert!(picked.debayer.enabled && !picked.debayer.from_header);
        assert_eq!(picked.debayer.pattern, Some(BayerPattern::Gbrg));
        assert_eq!(centre(&session), vec![3000.0, 2000.0, 1000.0]);

        // The next file does not inherit the pick.
        session
            .open(&bayer_file(&dir, "b.fits", &[UNKNOWN_PATTERN]))
            .unwrap();
        assert!(!info(&session).debayer.enabled);
    }

    #[test]
    fn a_header_pattern_wins_over_a_picked_one() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap();
        session
            .set_debayer(true, Some(BayerPattern::Bggr))
            .unwrap()
            .unwrap();
        assert_eq!(info(&session).debayer.pattern, Some(BayerPattern::Gbrg));
        assert_eq!(centre(&session), vec![3000.0, 2000.0, 1000.0]);
    }

    #[test]
    fn debayer_is_offered_for_bayer_frames_only_until_a_pattern_is_picked() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "mono.fits")).unwrap();
        assert!(
            !info(&session).debayer.available,
            "a plain mono frame has no Debayer row"
        );
        // The View menu picks a pattern for a frame the header does not call Bayer; the row appears with the pick.
        session
            .set_debayer(true, Some(BayerPattern::Rggb))
            .unwrap()
            .unwrap();
        let picked = info(&session);
        assert!(picked.debayer.available && picked.debayer.enabled);
        assert_eq!(picked.channels, 3);

        session
            .open(&bayer_file(&dir, "unknown.fits", &[UNKNOWN_PATTERN]))
            .unwrap();
        assert!(info(&session).debayer.available, "BAYERPAT says Bayer");
        session.open(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap();
        // The image on screen has three planes, but the file is still a mosaic: the switch must stay to get back to the raw view.
        assert_eq!(info(&session).channels, 3);
        assert!(info(&session).debayer.available);
    }

    #[test]
    fn a_picked_pattern_stays_for_another_plane_of_the_same_file() {
        let dir = TempDir::new();
        let primary = hdu(SIMPLE, 16, &[], &[], &[]);
        let mut cube = Vec::new();
        for _ in 0..2 {
            for _ in 0..8 {
                cube.extend(100_i16.to_be_bytes());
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
        session
            .set_debayer(true, Some(BayerPattern::Rggb))
            .unwrap()
            .unwrap();
        session.select(1, 1).unwrap();
        assert!(info(&session).debayer.enabled, "the pick follows the plane");
        // Another file forgets it.
        session.open(&mono_file(&dir, "b.fits")).unwrap();
        assert!(!info(&session).debayer.enabled);
    }

    #[test]
    fn the_image_id_changes_with_every_install_and_stays_through_view_changes() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let first = info(&session).image_id;
        session.set_auto(false).unwrap().unwrap();
        session.set_linked(false).unwrap().unwrap();
        assert_eq!(info(&session).image_id, first);
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        assert_ne!(
            info(&session).image_id,
            first,
            "even the same file again is a new image"
        );
    }

    #[test]
    fn an_install_nobody_wants_any_more_derives_nothing() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let next = open(&bayer_file(&dir, "b.fits", &[RGGB]));
        let mut derived = 0;
        let shown = session.show_with(next, || false, || true, || derived += 1);
        assert!(shown.is_none());
        assert_eq!(derived, 0, "no debayer for a frame that is not wanted");
        assert_eq!(
            session.snapshot().unwrap().document().path,
            dir.path("a.fits")
        );
    }

    #[test]
    fn an_install_that_is_overtaken_while_it_derives_stops_before_deriving_again() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let next = open(&bayer_file(&dir, "b.fits", &[RGGB]));
        let wanted = std::cell::Cell::new(true);
        let mut derived = 0;
        let shown = session.show_with(
            next,
            || wanted.get(),
            || true,
            || {
                derived += 1;
                // A change arrives (the install has to derive again) and so does a newer request (it must not).
                session.set_auto(false).unwrap().unwrap();
                wanted.set(false);
            },
        );
        assert!(shown.is_none());
        assert_eq!(derived, 1);
    }

    #[test]
    fn auto_off_is_linear_over_the_display_range() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let on = session.snapshot().unwrap();
        assert!(on.view_info().auto);
        assert_eq!(on.stretch().mode, StretchMode::AutoStf);
        assert!(
            on.stretch().black[0] > 0.0,
            "an auto stretch sets a black point"
        );

        let off = session.set_auto(false).unwrap().unwrap();
        assert_eq!(off.stretch().mode, StretchMode::Linear);
        let view = off.view_info();
        assert!(!view.auto);
        assert_eq!((view.black, view.white), ([0.0; 3], [1.0; 3]));
    }

    #[test]
    fn auto_carries_from_file_to_file() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        session.set_auto(false).unwrap().unwrap();
        session.open(&mono_file(&dir, "b.fits")).unwrap();
        assert!(!info(&session).auto);
        assert!(!session.view_state().auto_preference());
        session.set_auto(true).unwrap().unwrap();
        session.open(&mono_file(&dir, "c.fits")).unwrap();
        assert!(info(&session).auto);
    }

    #[test]
    fn an_already_stretched_file_opens_with_auto_off_and_leaves_the_choice_alone() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        assert!(info(&session).auto);

        session.open(&stretched_file(&dir, "s.fits")).unwrap();
        assert!(!info(&session).auto);
        assert_eq!(
            session.snapshot().unwrap().stretch().mode,
            StretchMode::Linear
        );
        assert!(
            session.view_state().auto_preference(),
            "the choice is still Auto"
        );

        // A choice on that image is for that image only.
        session.set_auto(true).unwrap().unwrap();
        assert!(info(&session).auto);
        assert!(session.view_state().auto_preference());
        session.open(&stretched_file(&dir, "s2.fits")).unwrap();
        assert!(!info(&session).auto);

        // Back to a linear file: Auto is on again.
        session.open(&mono_file(&dir, "b.fits")).unwrap();
        assert!(info(&session).auto);
        // Switching it off on a stretched file does not turn the choice off for the linear ones.
        session.open(&stretched_file(&dir, "s3.fits")).unwrap();
        session.set_auto(false).unwrap().unwrap();
        session.open(&mono_file(&dir, "c.fits")).unwrap();
        assert!(info(&session).auto);
    }

    #[test]
    fn a_session_starts_with_the_stored_auto_choice() {
        let dir = TempDir::new();
        let session = Session::with_auto(false);
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        assert!(!info(&session).auto);
    }

    #[test]
    fn linked_and_channel_change_a_colour_image_and_leave_a_mono_one_alone() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap();
        let req = ViewRequest {
            x0: 0.0,
            y0: 0.0,
            scale: 1.0,
            out_w: 16,
            out_h: 16,
            channel: ChannelView::Rgb,
        };
        let rgb = session.render(&req).unwrap();
        session.set_channel_view(ChannelView::Red).unwrap().unwrap();
        let red = session.render(&req).unwrap();
        assert_ne!(rgb, red);
        assert_eq!(info(&session).channel, ChannelView::Red);
        // A grey result: red, green and blue of every pixel agree.
        assert!(red.chunks(4).all(|p| p[0] == p[1] && p[1] == p[2]));

        session.set_channel_view(ChannelView::Rgb).unwrap().unwrap();
        assert_eq!(session.render(&req).unwrap(), rgb);
        let linked = session.snapshot().unwrap();
        assert!(linked.view_info().linked && linked.stretch().linked);
        let unlinked = session.set_linked(false).unwrap().unwrap();
        assert!(!unlinked.stretch().linked && !unlinked.view_info().linked);
        assert_ne!(
            session.render(&req).unwrap(),
            rgb,
            "per-channel stretch changes the colours"
        );

        // A mono image shows its one channel whatever was picked.
        session.set_debayer(false, None).unwrap().unwrap();
        session
            .set_channel_view(ChannelView::Blue)
            .unwrap()
            .unwrap();
        assert_eq!(session.snapshot().unwrap().channel(), ChannelView::Rgb);
    }

    #[test]
    fn switching_auto_or_the_channel_keeps_the_debayered_image() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap();
        let before = session.snapshot().unwrap();
        let off = session.set_auto(false).unwrap().unwrap();
        assert!(Arc::ptr_eq(&before.source, &off.source));
        let channel = session
            .set_channel_view(ChannelView::Green)
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(&before.source, &channel.source));
        assert!(
            Arc::ptr_eq(&off.luts, &channel.luts),
            "the tables are reused too"
        );
    }

    #[test]
    fn a_change_without_an_image_is_an_error_not_a_panic() {
        let session = Session::new();
        assert!(matches!(
            session.set_auto(false),
            Err(SessionError::NotOpen)
        ));
        assert!(matches!(
            session.set_linked(false),
            Err(SessionError::NotOpen)
        ));
        assert!(matches!(
            session.set_debayer(true, None),
            Err(SessionError::NotOpen)
        ));
    }

    // ---- the race of SIDSHOW-11 --------------------------------------------------------------------------------------

    #[test]
    fn two_changes_made_from_the_same_snapshot_both_stay_whichever_finishes_first() {
        for later_first in [false, true] {
            let dir = TempDir::new();
            let session = Session::new();
            session.open(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap();
            let first = session.begin(|state, _| state.linked = false).unwrap();
            let second = session
                .begin(|state, loaded| state.set_auto(false, loaded))
                .unwrap();
            let (first_image, second_image) = (first.derive(), second.derive());
            // The image of the first change knows nothing of the second; it must not win.
            assert!(first_image.view_info().auto);
            let (installed_first, installed_second) = if later_first {
                let second_done = session.commit(second, second_image);
                (session.commit(first, first_image), second_done)
            } else {
                (
                    session.commit(first, first_image),
                    session.commit(second, second_image),
                )
            };
            assert!(installed_first.is_none(), "an older change is dropped");
            assert!(installed_second.is_some(), "the newest change is installed");
            let shown = info(&session);
            assert!(
                !shown.auto,
                "the later change survived (later_first: {later_first})"
            );
            assert!(
                !shown.linked,
                "the earlier change survived (later_first: {later_first})"
            );
            assert_eq!(
                session.snapshot().unwrap().stretch().mode,
                StretchMode::Linear
            );
        }
    }

    #[test]
    fn a_change_that_finishes_after_a_new_file_was_shown_does_not_replace_it() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let pending = session
            .begin(|state, loaded| state.set_auto(false, loaded))
            .unwrap();
        let late = pending.derive();
        session.open(&bayer_file(&dir, "b.fits", &[RGGB])).unwrap();
        assert!(session.commit(pending, late).is_none());
        let shown = session.snapshot().unwrap();
        assert_eq!(shown.document().path, dir.path("b.fits"));
        // The change was recorded in the state, so the new file shows it.
        assert!(!shown.view_info().auto);
    }

    #[test]
    fn a_file_is_shown_with_the_state_of_the_moment_it_is_installed_not_of_the_moment_it_was_decoded()
     {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        // The next file is decoded while the window still has Auto and Linked on ...
        let next = open(&bayer_file(&dir, "b.fits", &[RGGB]));
        // ... and the user changes them before it arrives.
        session.set_auto(false).unwrap().unwrap();
        session.set_linked(false).unwrap().unwrap();
        session.set_debayer(false, None).unwrap().unwrap();
        let shown = session.show(next, || true).unwrap();
        let view = shown.view_info();
        assert!(!view.auto && !view.linked && !view.debayer.enabled);
        assert_eq!(view.channels, 1);
        assert_eq!(shown.stretch().mode, StretchMode::Linear);
    }

    #[test]
    fn a_change_made_while_the_new_file_is_being_prepared_is_not_lost() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let next = open(&bayer_file(&dir, "b.fits", &[RGGB]));
        let mut derived = 0;
        let shown = session
            .show_with(
                next,
                || true,
                || true,
                || {
                    derived += 1;
                    if derived == 1 {
                        // After the first image was derived and before it is swapped in.
                        session.set_auto(false).unwrap().unwrap();
                    }
                },
            )
            .unwrap();
        assert_eq!(derived, 2, "the image was derived again for the new state");
        assert!(!shown.view_info().auto);
        assert!(!info(&session).auto);
    }

    #[test]
    fn a_refused_install_changes_nothing() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let next = open(&mono_file(&dir, "b.fits"));
        assert!(session.show(next, || false).is_none());
        assert_eq!(
            session.snapshot().unwrap().document().path,
            dir.path("a.fits")
        );
    }

    #[test]
    fn many_threads_changing_the_view_end_with_the_image_of_the_final_state() {
        let dir = TempDir::new();
        let session = Arc::new(Session::new());
        session.open(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap();
        let threads: Vec<_> = (0..4)
            .map(|t| {
                let session = Arc::clone(&session);
                std::thread::spawn(move || {
                    for i in 0..40 {
                        let on = (i + t) % 2 == 0;
                        let _ = match t {
                            0 => session.set_auto(on),
                            1 => session.set_linked(on),
                            2 => session.set_debayer(on, None),
                            _ => session.set_channel_view(if on {
                                ChannelView::Luminance
                            } else {
                                ChannelView::Rgb
                            }),
                        };
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let shown = session.snapshot().unwrap();
        let expected = Shown::derive(shown.loaded(), &session.view_state(), None);
        assert_eq!(
            shown.view_info(),
            ViewInfo {
                image_id: shown.view_info().image_id,
                ..expected.view_info()
            }
        );
        assert_eq!(shown.stretch(), expected.stretch());
    }

    // ---- histograms --------------------------------------------------------------------------------------------------

    #[test]
    fn the_histograms_cover_every_pixel_and_the_display_one_follows_the_stretch() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&bayer_file(&dir, "a.fits", &[RGGB])).unwrap();
        let shown = session.snapshot().unwrap();
        let input = shown.histogram(HistogramKind::Input);
        let display = shown.histogram(HistogramKind::Display);
        // Colour: R, G, B and luminance, each counting all 16 x 16 pixels.
        assert_eq!(input.bins.len(), 4);
        for bins in input.bins.iter().chain(&display.bins) {
            assert_eq!(bins.iter().sum::<u32>(), 256);
        }
        assert_ne!(input.bins, display.bins, "Auto moves the values");
        assert!(
            Arc::ptr_eq(&input, &shown.histogram(HistogramKind::Input)),
            "made once"
        );

        let off = session.set_auto(false).unwrap().unwrap();
        let linear = off.histogram(HistogramKind::Display);
        // Identity stretch: every value stays in its bin (up to float rounding at a bin edge, which these values do not touch).
        assert_eq!(linear.bins, off.histogram(HistogramKind::Input).bins);
        assert!(
            Arc::ptr_eq(&input, &off.histogram(HistogramKind::Input)),
            "Auto off keeps the input histogram"
        );
    }

    #[test]
    fn a_mono_histogram_has_one_channel_and_its_luminance() {
        let dir = TempDir::new();
        let session = Session::new();
        session.open(&mono_file(&dir, "a.fits")).unwrap();
        let histogram = session.snapshot().unwrap().histogram(HistogramKind::Input);
        assert_eq!(histogram.bins.len(), 2);
    }

    /// Real files (26 MP): switching Auto or Linked must feel instant, and the histograms and a debayer must not take seconds. Skipped
    /// without `SIDEREA_SHOW_SAMPLES` (a folder of sample files).
    #[test]
    fn with_real_samples_the_view_changes_are_fast() {
        use std::time::{Duration, Instant};
        let Some(folder) = std::env::var_os("SIDEREA_SHOW_SAMPLES") else {
            eprintln!("SIDEREA_SHOW_SAMPLES is not set: skipping");
            return;
        };
        let Some(files) = crate::Library::scan(&std::path::PathBuf::from(folder).join("x.fits"))
        else {
            return;
        };
        // A linear frame, if there is one: a stretched file opens with Auto off and has no Auto to switch.
        let linear = files
            .iter()
            .find(|p| Loaded::load(p).is_ok_and(|l| !l.stretched()));
        let Some(path) = linear.or(files.first()) else {
            return;
        };
        eprintln!("file: {}", path.display());
        let session = Session::new();
        let started = Instant::now();
        session.open(path).unwrap();
        eprintln!("open and derive: {:?}", started.elapsed());
        let shown = session.snapshot().unwrap();
        let (w, h) = (shown.image().width, shown.image().height);
        eprintln!("{w} x {h}");

        let started = Instant::now();
        session.set_auto(false).unwrap().unwrap();
        let auto_off = started.elapsed();
        let started = Instant::now();
        session.set_auto(true).unwrap().unwrap();
        let auto_on = started.elapsed();
        eprintln!("Auto off {auto_off:?}, on {auto_on:?}");
        assert!(
            auto_off < Duration::from_millis(300),
            "Auto off took {auto_off:?}"
        );
        assert!(
            auto_on < Duration::from_millis(300),
            "Auto on took {auto_on:?}"
        );

        let started = Instant::now();
        let shown = session.snapshot().unwrap();
        shown.histogram(HistogramKind::Input);
        eprintln!("input histogram: {:?}", started.elapsed());
        let started = Instant::now();
        shown.histogram(HistogramKind::Display);
        eprintln!("display histogram: {:?}", started.elapsed());

        let view = session.snapshot().unwrap().view_info();
        eprintln!(
            "channels {}, debayer available {} enabled {} pattern {:?}",
            view.channels, view.debayer.available, view.debayer.enabled, view.debayer.pattern
        );
        // A raw colour frame is debayered on open; a mono frame without a header pattern is debayered with a picked one.
        let started = Instant::now();
        session.set_debayer(false, None).unwrap().unwrap();
        eprintln!("debayer off: {:?}", started.elapsed());
        let started = Instant::now();
        session
            .set_debayer(true, Some(BayerPattern::Rggb))
            .unwrap()
            .unwrap();
        eprintln!(
            "debayer on (derive, pyramid, statistics): {:?}",
            started.elapsed()
        );
        let started = Instant::now();
        session.set_auto(false).unwrap().unwrap();
        eprintln!("Auto off on the debayered image: {:?}", started.elapsed());
    }
}
