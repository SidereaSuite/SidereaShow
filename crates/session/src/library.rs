//! The folder of the open file, the cache of decoded images, the prefetch of the neighbours and the thumbnails.
//!
//! A [`Library`] is shared (`Arc` it) and synchronised inside: every method takes `&self` and holds its locks only for in-memory
//! bookkeeping, never while decoding, so the window thread never waits behind a decode of another thread. Two background threads
//! work for it: one decodes the neighbours of the current file (prefetch), one makes the thumbnails.
//!
//! The caller drives a navigation in three steps, so a request that was superseded meanwhile changes nothing:
//! [`Library::load`] (slow, no side effects but the cache), then, if it is still the newest request, install the image in the
//! [`crate::Session`] and call [`Library::arrive`] (fast: sets the folder position and starts the prefetch).
//! [`Library::open`] and [`Library::open_index`] do all three for a caller that has no such concern.
//!
//! The library only reads: it lists the folder and reads files, and never writes into either.
//!
//! Locks: `state`, `cache`, `errors`, `thumbs`, `listener`, `graveyard` and `bg`. The only nestings are `state` then `cache`
//! (`claim`), `state` then `errors` (none), `state` then `graveyard` (`retire`, the prefetch thread); no lock is held across a
//! decode except `bg`, which exists to serialise the two background decoders.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::cache::{Cache, CacheKey, ErrorMemo, FileStamp};
use crate::folder::{self, FolderInfo, folder_of, sort_naturally};
use crate::thumbs::{self, Thumb, ThumbFailure, ThumbStatus, ThumbStore};
use crate::{Loaded, SessionError};

/// Limits of the library. The defaults are what the app uses.
#[derive(Debug, Clone)]
pub struct LibraryConfig {
    /// Decoded images kept (the current one and its neighbours).
    pub cache_capacity: usize,
    /// Sample bytes of all cached images together; the cache drops older images before it passes this.
    pub byte_budget: usize,
    /// Decode the neighbours of the current file in the background.
    pub prefetch: bool,
    /// Long edge of a thumbnail in pixels.
    pub thumbnail_edge: u32,
    /// Thumbnails kept in memory.
    pub thumbnail_capacity: usize,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            cache_capacity: 3,
            byte_budget: 2 << 30,
            prefetch: true,
            thumbnail_edge: 160,
            thumbnail_capacity: 512,
        }
    }
}

/// A thumbnail finished (or failed) for the file at `index` of the folder with the generation `generation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbEvent {
    pub index: usize,
    pub failed: bool,
    /// The folder generation `index` belongs to (see [`FolderInfo::generation`]).
    pub generation: u64,
}

#[cfg(test)]
type Loader = dyn Fn(&Path) -> Result<Loaded, SessionError> + Send + Sync;
/// A loader that asks the second argument at its safe points whether the request was overtaken.
type CancelLoader = dyn Fn(&Path, &dyn Fn() -> bool) -> Result<Loaded, SessionError> + Send + Sync;
/// Decodes a file for its thumbnail alone (the second argument is the long edge of the thumbnail).
type ThumbLoader = dyn Fn(&Path, u32) -> Result<Thumb, SessionError> + Send + Sync;
type Listener = dyn Fn(ThumbEvent) + Send + Sync;

/// How often a background thread that gives way to the window looks again.
const POLL: Duration = Duration::from_millis(10);
/// Stamps of explicitly loaded files that are remembered (to tell whether a document is still the file on disk).
const STAMPS_KEPT: usize = 64;

#[derive(Default)]
struct State {
    /// The files of the folder in natural order.
    folder: Vec<PathBuf>,
    dir: Option<PathBuf>,
    /// Position of the file last arrived at.
    index: usize,
    /// Counts up whenever `folder` is replaced or reshuffled, so an index can be tied to the list it was taken from.
    generation: u64,
    /// The image the window shows (the result of the last explicit load or HDU switch). The cache never drops this one; every
    /// other entry, also another plane of the same file, is ordinary LRU.
    shown: Option<CacheKey>,
    /// The stamp each explicitly loaded file had when it was read, by path.
    stamps: HashMap<PathBuf, FileStamp>,
    /// The neighbours the prefetch is for. A decode that finishes for a file that is no longer in here is thrown away.
    targets: Vec<PathBuf>,
    /// Targets not started yet.
    queue: VecDeque<PathBuf>,
    /// Files being decoded right now, with the number of callers waiting for the result.
    inflight: HashMap<PathBuf, usize>,
}

struct Inner {
    config: LibraryConfig,
    loader: Box<CancelLoader>,
    thumb_loader: Box<ThumbLoader>,
    state: Mutex<State>,
    /// Wakes the prefetch thread.
    work: Condvar,
    /// Wakes whoever waits for a decode in flight.
    finished: Condvar,
    cache: Mutex<Cache>,
    errors: Mutex<ErrorMemo>,
    thumbs: Mutex<ThumbStore>,
    thumb_work: Condvar,
    listener: Mutex<Option<Arc<Listener>>>,
    /// Images that left the cache while the window held its lock; the prefetch thread lets them go.
    graveyard: Mutex<Vec<Arc<Loaded>>>,
    /// Held by the two background decoders while they decode, so a thumbnail and a prefetch never run at the same time.
    bg: Mutex<()>,
    /// Loads a caller is waiting for right now; the background threads give way to them.
    explicit: AtomicUsize,
    /// 1 while the prefetch thread has a file in hand.
    prefetching: AtomicUsize,
    /// 1 while the thumbnail thread has a file in hand.
    thumbnailing: AtomicUsize,
    decodes: AtomicUsize,
    closed: AtomicBool,
    prefetch_alive: AtomicBool,
    /// The prefetch debayers the mosaics it decodes (see [`Library::set_prefetch_debayer`]).
    prefetch_debayer: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts a load somebody waits for, so the background threads stay out of its way.
struct Explicit<'a>(&'a AtomicUsize);

impl<'a> Explicit<'a> {
    fn start(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Explicit(counter)
    }
}

impl Drop for Explicit<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The right to decode one file: whoever else wants it waits. Released when dropped, also on a panic in the loader.
struct Claim<'a> {
    inner: &'a Inner,
    path: &'a Path,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        lock(&self.inner.state).inflight.remove(self.path);
        self.inner.finished.notify_all();
    }
}

/// An error worth remembering: the file's content is bad. A failure to read it (a cloud placeholder not yet downloaded, a share that
/// hiccups, a file the capture program still holds) may be gone a second later and is never remembered.
fn is_content_error(error: &SessionError) -> bool {
    matches!(
        error,
        SessionError::NoImage
            | SessionError::Read(show_io::Error::Malformed(_) | show_io::Error::Unsupported(_))
    )
}

/// The same file under another spelling: on case-insensitive systems (macOS, Windows) a path that differs only in case.
fn same_path(a: &Path, b: &Path) -> bool {
    a == b
        || (cfg!(any(target_os = "macos", target_os = "windows"))
            && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase())
}

pub struct Library {
    inner: Arc<Inner>,
}

impl Library {
    pub fn new(config: LibraryConfig) -> Library {
        Self::build(
            config,
            Box::new(Loaded::load_cancellable),
            Box::new(thumbs::decode),
        )
    }

    /// A library that decodes with `loader` (tests count and delay the decodes with it).
    #[cfg(test)]
    pub(crate) fn with_loader(config: LibraryConfig, loader: Box<Loader>) -> Library {
        Self::with_loaders(config, loader, Box::new(thumbs::decode))
    }

    /// A library that decodes windows and prefetches with `loader` and thumbnails with `thumb_loader`.
    #[cfg(test)]
    pub(crate) fn with_loaders(
        config: LibraryConfig,
        loader: Box<Loader>,
        thumb_loader: Box<ThumbLoader>,
    ) -> Library {
        Self::build(config, Box::new(move |path, _| loader(path)), thumb_loader)
    }

    fn build(
        config: LibraryConfig,
        loader: Box<CancelLoader>,
        thumb_loader: Box<ThumbLoader>,
    ) -> Library {
        let inner = Arc::new(Inner {
            cache: Mutex::new(Cache::new(config.cache_capacity, config.byte_budget)),
            thumbs: Mutex::new(ThumbStore::new(config.thumbnail_capacity)),
            config,
            loader,
            thumb_loader,
            state: Mutex::new(State::default()),
            work: Condvar::new(),
            finished: Condvar::new(),
            errors: Mutex::new(ErrorMemo::new()),
            thumb_work: Condvar::new(),
            listener: Mutex::new(None),
            graveyard: Mutex::new(Vec::new()),
            bg: Mutex::new(()),
            explicit: AtomicUsize::new(0),
            prefetching: AtomicUsize::new(0),
            thumbnailing: AtomicUsize::new(0),
            decodes: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
            prefetch_alive: AtomicBool::new(false),
            prefetch_debayer: AtomicBool::new(true),
        });
        // A thread that cannot be started leaves its feature off; opening files still works.
        let worker = Arc::clone(&inner);
        let prefetch = std::thread::Builder::new()
            .name("show-prefetch".into())
            .spawn(move || worker.prefetch_loop());
        inner
            .prefetch_alive
            .store(prefetch.is_ok(), Ordering::SeqCst);
        let worker = Arc::clone(&inner);
        let _ = std::thread::Builder::new()
            .name("show-thumbnails".into())
            .spawn(move || worker.thumbnail_loop());
        Library { inner }
    }

    /// Called from the thumbnail thread when a thumbnail is made or failed (the app turns it into an event).
    pub fn set_thumbnail_listener(&self, listener: impl Fn(ThumbEvent) + Send + Sync + 'static) {
        *lock(&self.inner.listener) = Some(Arc::new(listener));
    }

    // ---- loading -----------------------------------------------------------------------------------------------------

    /// The image a plain open of `path` shows: from the cache when the file is unchanged, otherwise decoded. An explicit open always
    /// reads the file again if it is not cached, whatever an earlier attempt found. Does not touch the folder position.
    pub fn load(&self, path: &Path) -> Result<Arc<Loaded>, SessionError> {
        self.load_cancellable(path, false, &|| false)
    }

    /// Like [`Library::load`], for browsing: a file already found broken (its content, not a failure to read it) and unchanged since
    /// answers at once with its error (`SessionError::Remembered`) instead of being read again.
    #[cfg(test)]
    pub fn load_browsing(&self, path: &Path) -> Result<Arc<Loaded>, SessionError> {
        self.load_cancellable(path, true, &|| false)
    }

    /// [`Library::load_browsing`] (`browsing`) or [`Library::load`] that gives up with [`SessionError::Cancelled`] as soon as
    /// `cancel` says yes: while it waits for another decode, after the samples are read, before the pyramid is built. A cancelled
    /// load leaves nothing in the cache and nothing in the error memo.
    pub fn load_cancellable(
        &self,
        path: &Path,
        browsing: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Arc<Loaded>, SessionError> {
        self.load_with(path, browsing, cancel)
    }

    /// The file at `index` of the folder list with the generation `generation`: `None` when the folder is another one by now.
    pub fn path_in_generation(&self, index: usize, generation: u64) -> Option<PathBuf> {
        let state = lock(&self.inner.state);
        (state.generation == generation)
            .then(|| state.folder.get(index).cloned())
            .flatten()
    }

    /// The file at `index` of the folder with the generation `generation`, loaded for browsing: `None` when the folder is another
    /// one by now (an index only means something with the generation it was taken from). The path comes back also when the load
    /// fails, because the position moves to a broken file all the same.
    pub fn browse_load(
        &self,
        index: usize,
        generation: u64,
        cancel: &dyn Fn() -> bool,
    ) -> Option<(PathBuf, Result<Arc<Loaded>, SessionError>)> {
        let path = {
            let state = lock(&self.inner.state);
            if state.generation != generation {
                return None;
            }
            state.folder.get(index).cloned()?
        };
        let loaded = self.load_with(&path, true, cancel);
        Some((path, loaded))
    }

    fn load_with(
        &self,
        path: &Path,
        browsing: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Arc<Loaded>, SessionError> {
        let inner = &self.inner;
        let stamp = FileStamp::of(path).map_err(show_io::Error::from)?;
        lock(&inner.thumbs).drop_if_stale(path, &stamp);
        if browsing && let Some(message) = lock(&inner.errors).get(path, &stamp) {
            return Err(SessionError::Remembered(message));
        }
        let _explicit = Explicit::start(&inner.explicit);
        let loaded = loop {
            if cancel() {
                return Err(SessionError::Cancelled);
            }
            // `claim` is false when the file is cached (or was decoded by somebody else while we waited).
            if let Some(claim) = inner.claim(path, &stamp, true) {
                let result = inner.decode(path, &stamp, true, cancel);
                drop(claim);
                break result?;
            }
            if let Some(loaded) = lock(&inner.cache).default_of(path, &stamp, true) {
                break loaded;
            }
            // The decode we waited for found the file broken: browsing takes that answer instead of reading the file once more.
            if browsing && let Some(message) = lock(&inner.errors).get(path, &stamp) {
                return Err(SessionError::Remembered(message));
            }
        };
        inner.note_stamp(&CacheKey::of(path, &loaded, &stamp));
        Ok(loaded)
    }

    /// Another HDU or cube plane of the document `base` is from. Cached like a file, so going back and forth does not decode again,
    /// but as a prefetch is: it never pushes out the image on screen or a cached neighbour (dragging the plane slider decodes many
    /// planes nobody sees), and it is not cached at all when there is no room next to those. A plane that is not cached is still shown,
    /// so the cache and the image on screen can together hold one plane more than the budget; going back to it decodes it again.
    /// `cancel` ends the decode at the next safe point with [`SessionError::Cancelled`] (a newer request took over); a cancelled select
    /// leaves nothing in the cache.
    /// If the file changed on disk since `base` was read, the file is read afresh first: the offsets of the old document must not
    /// be applied to new bytes.
    pub fn select(
        &self,
        base: &Arc<Loaded>,
        hdu: usize,
        plane: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Arc<Loaded>, SessionError> {
        let inner = &self.inner;
        let path = base.document().path.clone();
        let fresh = FileStamp::of(&path).map_err(show_io::Error::from)?;
        let known = lock(&inner.state).stamps.get(&path).cloned();
        let (base, stamp) = match known {
            Some(known) if known != fresh => {
                let reloaded = self.load(&path)?;
                let stamp = lock(&inner.state)
                    .stamps
                    .get(&path)
                    .cloned()
                    .unwrap_or(fresh);
                (reloaded, stamp)
            }
            Some(known) => (Arc::clone(base), known),
            None => (Arc::clone(base), fresh),
        };
        let key = CacheKey {
            path: path.clone(),
            hdu,
            plane,
            stamp: stamp.clone(),
        };
        let hit = lock(&inner.cache).get(&key);
        let loaded = match hit {
            Some(hit) => hit,
            None => {
                let _explicit = Explicit::start(&inner.explicit);
                inner.decodes.fetch_add(1, Ordering::SeqCst);
                let loaded = Arc::new(
                    base.select_cancellable(hdu, plane, cancel)?
                        .with_stamp(stamp.clone()),
                );
                if cancel() {
                    return Err(SessionError::Cancelled);
                }
                let (shown, targets) = {
                    let state = lock(&inner.state);
                    (state.shown.clone(), state.targets.clone())
                };
                let key = CacheKey::of(&path, &loaded, &stamp);
                let (_, victims) = lock(&inner.cache).insert_prefetch(
                    key,
                    Arc::clone(&loaded),
                    shown.as_ref(),
                    &targets,
                );
                drop(victims);
                loaded
            }
        };
        inner.note_stamp(&CacheKey::of(&path, &loaded, &stamp));
        Ok(loaded)
    }

    // ---- folder ------------------------------------------------------------------------------------------------------

    /// Lists the folder of `path` (see [`folder::scan`]). Reads the directory only; do it outside any lock.
    pub fn scan(path: &Path) -> Option<Vec<PathBuf>> {
        folder::scan(path).ok()
    }

    /// The first file of the folder `dir` itself that Siderea Show opens (natural order, by the rules of [`folder::scan`]), `None`
    /// when there is none or the folder cannot be read. This is what a folder dropped on the window opens. Reads names only.
    pub fn first_in(dir: &Path) -> Option<PathBuf> {
        folder::list(dir).ok()?.into_iter().next()
    }

    /// Records that the window now shows (or tried to show) `path`: sets the folder position, replaces the folder list by `listing`
    /// when one is given, and starts the prefetch of the neighbours. Cheap and in memory only (images that leave the cache are let
    /// go by the prefetch thread, not here). Call it also when the load failed: browsing continues from a broken file.
    pub fn arrive(&self, path: &Path, listing: Option<Vec<PathBuf>>) {
        let inner = &self.inner;
        let mut state = lock(&inner.state);
        let dir = folder_of(path);
        let same_dir = state.dir.as_deref() == Some(dir.as_path());
        // The list as it will be: the fresh listing (or the old list when the folder is the same), with the opened file inserted when
        // the listing does not have it (an odd extension, a file that just appeared). Only a different list is a new generation.
        let mut next: Option<Vec<PathBuf>> = match listing {
            Some(list) => Some(list),
            // Without a fresh listing the old one stays if it is the same folder.
            None if !same_dir => Some(Vec::new()),
            None => None,
        };
        // An exact match first: on a case-sensitive volume `A.fits` and `a.fits` are two files.
        let find = |list: &[PathBuf]| {
            list.iter()
                .position(|p| p == path)
                .or_else(|| list.iter().position(|p| same_path(p, path)))
        };
        if find(next.as_deref().unwrap_or(&state.folder)).is_none() {
            let mut list = next.take().unwrap_or_else(|| state.folder.clone());
            list.push(path.to_path_buf());
            sort_naturally(&mut list);
            next = Some(list);
        }
        let mut changed = false;
        if let Some(list) = next
            && list != state.folder
        {
            state.folder = list;
            changed = true;
        }
        let index = find(&state.folder);
        let index = index.unwrap_or(0);
        if changed {
            state.generation += 1;
        }
        let forward = index >= state.index || !same_dir;
        state.dir = Some(dir);
        state.index = index;

        let next = state.folder.get(index + 1).cloned();
        let prev = index
            .checked_sub(1)
            .and_then(|i| state.folder.get(i))
            .cloned();
        let targets: Vec<PathBuf> = if forward { [next, prev] } else { [prev, next] }
            .into_iter()
            .flatten()
            .collect();
        // One cached image is the one on screen; prefetching needs room for at least one more.
        let prefetch = inner.config.prefetch
            && inner.config.cache_capacity >= 2
            && inner.prefetch_alive.load(Ordering::SeqCst);
        let neighbours = targets.clone();
        state.targets = if prefetch { targets } else { Vec::new() };
        state.queue = state.targets.iter().cloned().collect();
        let shown = state.shown.clone();
        drop(state);
        if !same_dir {
            // Thumbnails still to be made belong to the folder that was left.
            lock(&inner.thumbs).clear_queue();
        }
        // The image just left is no longer protected; the cache may be one over its limit until now.
        // The neighbours count as recently used, so making room for the next prefetch drops the image on the far side, not the one just
        // left (going back and forth then never decodes twice).
        let victims = {
            let mut cache = lock(&inner.cache);
            cache.touch_paths(&neighbours);
            cache.trim(shown.as_ref())
        };
        inner.retire(victims);
        inner.work.notify_all();
    }

    /// Opens a file: lists its folder, loads it and moves the folder position to it (also when loading fails).
    pub fn open(&self, path: &Path) -> Result<Arc<Loaded>, SessionError> {
        let listing = Self::scan(path);
        let result = self.load(path);
        if let Ok(loaded) = &result {
            self.mark_shown(loaded);
        }
        self.arrive(path, listing);
        result
    }

    /// Opens the file at `index` of the folder list, answering at once for a file already known to be broken. The position moves
    /// there also when the file is broken.
    #[cfg(test)]
    pub fn open_index(&self, index: usize) -> Result<(PathBuf, Arc<Loaded>), SessionError> {
        let path = self.path_at(index).ok_or_else(|| {
            SessionError::Read(show_io::Error::Malformed(
                "There is no file at that position of the folder.".to_owned(),
            ))
        })?;
        let result = self.load_browsing(&path);
        if let Ok(loaded) = &result {
            self.mark_shown(loaded);
        }
        self.arrive(&path, None);
        result.map(|loaded| (path, loaded))
    }

    /// Whether the prefetch also debayers the mosaics it decodes. It follows the Debayer switch of the window: with Debayer on, the
    /// neighbour of a Bayer frame is shown in colour, so its debayered image is made while the user looks at the current one; with
    /// Debayer off the neighbours are decoded as they are. On by default, as Debayer is.
    pub fn set_prefetch_debayer(&self, on: bool) {
        self.inner.prefetch_debayer.store(on, Ordering::SeqCst);
    }

    /// Records that the window now shows `loaded`: only the image on screen is safe from eviction, so a load that is overtaken and
    /// never installed must not call this. The app calls it, then [`Library::arrive`], under the lock that installs the image.
    pub fn mark_shown(&self, loaded: &Loaded) {
        if let Some(key) = self.key_of(loaded) {
            lock(&self.inner.state).shown = Some(key);
        }
    }

    /// The cache key of an image under the stamp it was read with: another load of the same file may have noted a newer one meanwhile.
    fn key_of(&self, loaded: &Loaded) -> Option<CacheKey> {
        let path = &loaded.document().path;
        let stamp = loaded
            .stamp()
            .cloned()
            .or_else(|| lock(&self.inner.state).stamps.get(path).cloned())
            .or_else(|| FileStamp::of(path).ok())?;
        Some(CacheKey::of(path, loaded, &stamp))
    }

    /// Records that the window compares the shown image with `loaded` (SIDSHOW-20): the cache does not drop it while it is shown, and
    /// it counts in the byte budget like any image. A comparison has one such image; marking another replaces the mark.
    pub fn mark_compare(&self, loaded: &Loaded) {
        let Some(key) = self.key_of(loaded) else {
            return;
        };
        let shown = lock(&self.inner.state).shown.clone();
        let victims = {
            let mut cache = lock(&self.inner.cache);
            cache.set_compared(Some(key));
            // The image it replaces is an ordinary entry again.
            cache.trim(shown.as_ref())
        };
        self.inner.retire(victims);
    }

    /// Ends the protection of the compared image; the cache may drop it from now on (it is trimmed back to its limits at once).
    pub fn clear_compare(&self) {
        let shown = lock(&self.inner.state).shown.clone();
        let victims = {
            let mut cache = lock(&self.inner.cache);
            cache.set_compared(None);
            cache.trim(shown.as_ref())
        };
        self.inner.retire(victims);
    }

    pub fn folder(&self) -> FolderInfo {
        let state = lock(&self.inner.state);
        FolderInfo {
            paths: state.folder.clone(),
            index: state.index,
            generation: state.generation,
        }
    }

    pub fn path_at(&self, index: usize) -> Option<PathBuf> {
        lock(&self.inner.state).folder.get(index).cloned()
    }

    /// The file after the current one; `None` at the end (no wrap-around).
    #[cfg(test)]
    pub fn next(&self) -> Option<PathBuf> {
        let state = lock(&self.inner.state);
        state.folder.get(state.index + 1).cloned()
    }

    /// The file before the current one; `None` at the start (no wrap-around).
    #[cfg(test)]
    pub fn prev(&self) -> Option<PathBuf> {
        let state = lock(&self.inner.state);
        state
            .index
            .checked_sub(1)
            .and_then(|i| state.folder.get(i))
            .cloned()
    }

    // ---- thumbnails --------------------------------------------------------------------------------------------------

    /// Asks for the thumbnails of the files at `range` (clipped to the folder) of the folder with the generation `generation`.
    /// They go in front of everything requested before, in the order of the range, so what the window shows now is made first.
    /// Returns false, and does nothing, when the folder has changed since `generation` was read.
    pub fn request_thumbnails(&self, range: Range<usize>, generation: u64) -> bool {
        let paths: Vec<PathBuf> = {
            let state = lock(&self.inner.state);
            if state.generation != generation {
                return false;
            }
            let end = range.end.min(state.folder.len());
            let start = range.start.min(end);
            state.folder[start..end].to_vec()
        };
        lock(&self.inner.thumbs).request(paths);
        self.inner.thumb_work.notify_all();
        true
    }

    /// The thumbnail of the file at `index` of the folder with the generation `generation`, once it is made.
    #[cfg(test)]
    pub fn thumbnail(&self, index: usize, generation: u64) -> Option<Arc<Thumb>> {
        match self.thumbnail_status(index, generation) {
            ThumbStatus::Ready(thumb) => Some(thumb),
            ThumbStatus::Pending | ThumbStatus::Failed(_) | ThumbStatus::Stale => None,
        }
    }

    /// Whether the thumbnail of the file at `index` is made, failed or still to come; `Stale` when the folder is no longer the one
    /// `generation` belongs to.
    pub fn thumbnail_status(&self, index: usize, generation: u64) -> ThumbStatus {
        let path = {
            let state = lock(&self.inner.state);
            if state.generation != generation {
                return ThumbStatus::Stale;
            }
            state.folder.get(index).cloned()
        };
        match path {
            Some(path) => lock(&self.inner.thumbs).status(&path),
            None => ThumbStatus::Stale,
        }
    }

    // ---- observation (tests, diagnostics) ----------------------------------------------------------------------------

    /// How many images were decoded since the library was made (opens, prefetches, thumbnails and HDU switches).
    pub fn decode_count(&self) -> usize {
        self.inner.decodes.load(Ordering::SeqCst)
    }

    /// Decoded images in the cache and the bytes of their samples.
    pub fn cache_usage(&self) -> (usize, usize) {
        let cache = lock(&self.inner.cache);
        (cache.len(), cache.bytes())
    }

    /// Whether a plain open of `path` would be served from the cache right now.
    pub fn is_cached(&self, path: &Path) -> bool {
        FileStamp::of(path)
            .is_ok_and(|stamp| lock(&self.inner.cache).contains_default(path, &stamp))
    }

    /// The remembered error of a file whose content is bad and which has not changed since.
    #[cfg(test)]
    pub fn remembered_error(&self, path: &Path) -> Option<String> {
        let stamp = FileStamp::of(path).ok()?;
        lock(&self.inner.errors).get(path, &stamp)
    }

    /// How many callers wait for the decode of `path` that is under way (tests).
    #[cfg(test)]
    fn waiting_for(&self, path: &Path) -> usize {
        lock(&self.inner.state)
            .inflight
            .get(path)
            .copied()
            .unwrap_or(0)
    }

    /// Waits until the prefetch has nothing queued or running; false when `timeout` passes first.
    pub fn wait_prefetch_idle(&self, timeout: Duration) -> bool {
        wait_until(timeout, || self.inner.prefetch_idle())
    }

    /// Waits until no thumbnail is queued or being made; false when `timeout` passes first.
    pub fn wait_thumbnails_idle(&self, timeout: Duration) -> bool {
        wait_until(timeout, || {
            lock(&self.inner.thumbs).is_idle()
                && self.inner.thumbnailing.load(Ordering::SeqCst) == 0
        })
    }
}

fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

impl Drop for Library {
    fn drop(&mut self) {
        // Set the flag, then pass through each lock the sleeping threads check it under, so none misses the wake-up.
        self.inner.closed.store(true, Ordering::SeqCst);
        drop(lock(&self.inner.state));
        self.inner.work.notify_all();
        drop(lock(&self.inner.thumbs));
        self.inner.thumb_work.notify_all();
    }
}

impl Inner {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn prefetch_idle(&self) -> bool {
        let state = lock(&self.state);
        state.queue.is_empty()
            && state.inflight.is_empty()
            && self.prefetching.load(Ordering::SeqCst) == 0
    }

    /// Notes when the file of a loaded image was read. This is a fact about the file, not about the screen: which image is shown is
    /// [`Library::mark_shown`].
    fn note_stamp(&self, key: &CacheKey) {
        let mut state = lock(&self.state);
        if state.stamps.len() >= STAMPS_KEPT && !state.stamps.contains_key(&key.path) {
            state.stamps.clear();
        }
        state.stamps.insert(key.path.clone(), key.stamp.clone());
    }

    /// Hands images that left the cache to the prefetch thread to free, so the caller (which may hold the window's session lock)
    /// does not pay for freeing a large image.
    fn retire(&self, victims: Vec<Arc<Loaded>>) {
        if victims.is_empty() {
            return;
        }
        if !self.prefetch_alive.load(Ordering::SeqCst) {
            return;
        }
        // Under the lock the prefetch thread sleeps on, so the wake-up cannot be missed.
        let _state = lock(&self.state);
        lock(&self.graveyard).extend(victims);
        self.work.notify_all();
    }

    /// Makes the caller the one that decodes `path`: `Some` claim. `None` when the file is cached, or (with `wait` false) is being
    /// decoded by somebody else, or (with `wait` true) was decoded by somebody else while the caller waited.
    fn claim<'a>(&'a self, path: &'a Path, stamp: &FileStamp, wait: bool) -> Option<Claim<'a>> {
        loop {
            let mut state = lock(&self.state);
            // Looked at under the lock that guards `inflight`: a decoder that just cached its result and let go is seen here.
            if lock(&self.cache).contains_default(path, stamp) {
                return None;
            }
            match state.inflight.get_mut(path) {
                None => {
                    state.inflight.insert(path.to_path_buf(), 0);
                    return Some(Claim { inner: self, path });
                }
                Some(_) if !wait => return None,
                Some(waiting) => {
                    *waiting += 1;
                    let mut state = self
                        .finished
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                    if let Some(waiting) = state.inflight.get_mut(path) {
                        *waiting = waiting.saturating_sub(1);
                    }
                }
            }
        }
    }

    /// Decodes a file that `claim` handed over and caches the result (`explicit`: somebody waits for it; otherwise it is a prefetch
    /// that is thrown away when it is no longer wanted and nobody waits for it). A file whose content is bad is remembered, so
    /// the prefetch does not read it again and browsing back onto it answers at once; a file that merely could not be read is not.
    fn decode(
        &self,
        path: &Path,
        stamp: &FileStamp,
        explicit: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Arc<Loaded>, SessionError> {
        self.decodes.fetch_add(1, Ordering::SeqCst);
        let result = (self.loader)(path, cancel)
            .map(|loaded| loaded.with_stamp(stamp.clone()))
            .and_then(|loaded| self.prepare(loaded, explicit, cancel))
            .map(Arc::new);
        match &result {
            Ok(loaded) => {
                lock(&self.errors).remove(path, stamp);
                let (shown, waiting, targets) = {
                    let state = lock(&self.state);
                    (
                        state.shown.clone(),
                        state.inflight.get(path).copied().unwrap_or(0) > 0,
                        state.targets.clone(),
                    )
                };
                let wanted = targets.iter().any(|t| t == path);
                if explicit || waiting || wanted {
                    let key = CacheKey::of(path, loaded, stamp);
                    // Somebody who waits for this decode must find the result: do not drop it for want of room. A prefetch never
                    // pushes out the image on screen or the other neighbour.
                    let mut cache = lock(&self.cache);
                    let (_, victims) = if explicit || waiting {
                        cache.insert(key, Arc::clone(loaded), shown.as_ref(), true)
                    } else {
                        cache.insert_prefetch(key, Arc::clone(loaded), shown.as_ref(), &targets)
                    };
                    drop(cache);
                    drop(victims);
                }
            }
            Err(error) if is_content_error(error) => {
                lock(&self.errors).insert(path, stamp, error.to_string());
            }
            Err(_) => {}
        }
        result
    }

    /// What a prefetch does to a decoded image before it is cached: the colour image of a mosaic is made now, so that showing the
    /// neighbour costs no debayer, but only when it fits in the budget next to the image on screen and the other neighbour (a
    /// mosaic plus its colour image is about four times the mosaic); otherwise the neighbour stays raw, which is better than none.
    fn prepare(
        &self,
        loaded: Loaded,
        explicit: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Loaded, SessionError> {
        if cancel() {
            return Err(SessionError::Cancelled);
        }
        if explicit || !self.prefetch_debayer.load(Ordering::SeqCst) {
            return Ok(loaded);
        }
        let path = loaded.document().path.clone();
        let (shown, targets) = {
            let state = lock(&self.state);
            (state.shown.clone(), state.targets.clone())
        };
        let fits = lock(&self.cache).fits_next_to(
            loaded.bytes().saturating_mul(4),
            shown.as_ref(),
            &targets,
            &path,
        );
        Ok(if fits { loaded.with_debayer() } else { loaded })
    }

    // ---- prefetch thread ---------------------------------------------------------------------------------------------

    fn prefetch_loop(self: Arc<Self>) {
        enum Work {
            Fetch(PathBuf),
            Bury(Vec<Arc<Loaded>>),
        }
        loop {
            let work = {
                let mut state = lock(&self.state);
                loop {
                    if self.is_closed() {
                        return;
                    }
                    let buried = std::mem::take(&mut *lock(&self.graveyard));
                    if !buried.is_empty() {
                        break Work::Bury(buried);
                    }
                    if let Some(path) = state.queue.pop_front() {
                        // Set under the lock, so "queue empty and not prefetching" never shows a file in hand as idle.
                        self.prefetching.store(1, Ordering::SeqCst);
                        break Work::Fetch(path);
                    }
                    state = self
                        .work
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            let path = match work {
                Work::Bury(images) => {
                    drop(images);
                    continue;
                }
                Work::Fetch(path) => path,
            };
            // The window comes first: a file somebody waits for is decoded before the neighbours.
            while self.explicit.load(Ordering::SeqCst) > 0 && !self.is_closed() {
                std::thread::sleep(POLL);
            }
            self.prefetch_one(&path);
            self.prefetching.store(0, Ordering::SeqCst);
        }
    }

    fn is_target(&self, path: &Path) -> bool {
        lock(&self.state).targets.iter().any(|t| t == path)
    }

    fn prefetch_one(&self, path: &Path) {
        // A thumbnail decode in progress goes first (one background decode at a time). The slot is taken before the file is claimed:
        // a claimed file is one an open of it would wait for, and an open must never wait for background work.
        let _bg = lock(&self.bg);
        // The user may have moved on while this waited in the queue or for the slot.
        if !self.is_target(path) {
            return;
        }
        let Ok(stamp) = FileStamp::of(path) else {
            return;
        };
        if lock(&self.errors).get(path, &stamp).is_some() {
            return;
        }
        // Already cached or being decoded by somebody else: nothing to do.
        let Some(claim) = self.claim(path, &stamp, false) else {
            return;
        };
        // The user may move on while this decodes: the work stops at the next safe point.
        let _ = self.decode(path, &stamp, false, &|| !self.is_target(path));
        drop(claim);
    }

    // ---- thumbnail thread --------------------------------------------------------------------------------------------

    fn thumbnail_loop(self: Arc<Self>) {
        loop {
            let path = {
                let mut store = lock(&self.thumbs);
                loop {
                    if self.is_closed() {
                        return;
                    }
                    if let Some(path) = store.next_to_make() {
                        self.thumbnailing.store(1, Ordering::SeqCst);
                        break path;
                    }
                    store = self
                        .thumb_work
                        .wait(store)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            // Thumbnails are the lowest priority: wait while the window loads something or the prefetch decodes.
            while self.busy() && !self.is_closed() {
                std::thread::sleep(POLL);
            }
            self.make_thumbnail(&path);
            self.thumbnailing.store(0, Ordering::SeqCst);
        }
    }

    fn busy(&self) -> bool {
        self.explicit.load(Ordering::SeqCst) > 0
            || self.prefetching.load(Ordering::SeqCst) > 0
            || !lock(&self.state).queue.is_empty()
    }

    fn make_thumbnail(&self, path: &Path) {
        let stamp = FileStamp::of(path).ok();
        if lock(&self.thumbs).is_current(path, stamp.as_ref()) {
            return;
        }
        let result = match &stamp {
            None => Err(ThumbFailure {
                message: "The file could not be read.".to_owned(),
                transient: true,
            }),
            Some(stamp) => self.thumbnail_of(path, stamp).map_err(|e| ThumbFailure {
                message: e.to_string(),
                transient: matches!(e, SessionError::Read(show_io::Error::Io(_))),
            }),
        };
        let failed = result.is_err();
        lock(&self.thumbs).put(path, stamp, result);
        self.notify(path, failed);
    }

    /// Uses the cached image when there is one; otherwise decodes, makes the preview and lets the image go again.
    fn thumbnail_of(&self, path: &Path, stamp: &FileStamp) -> Result<Thumb, SessionError> {
        let cached = lock(&self.cache).default_of(path, stamp, false);
        if let Some(loaded) = cached {
            return thumbs::render(&loaded, self.config.thumbnail_edge);
        }
        if let Some(message) = lock(&self.errors).get(path, stamp) {
            return Err(SessionError::Remembered(message));
        }
        // One background decode at a time, and the image is gone again when this returns.
        let _bg = lock(&self.bg);
        self.decodes.fetch_add(1, Ordering::SeqCst);
        (self.thumb_loader)(path, self.config.thumbnail_edge)
    }

    fn notify(&self, path: &Path, failed: bool) {
        let place = {
            let state = lock(&self.state);
            state
                .folder
                .iter()
                .position(|p| p == path)
                .map(|index| (index, state.generation))
        };
        let listener = lock(&self.listener).clone();
        if let (Some((index, generation)), Some(listener)) = (place, listener) {
            listener(ThumbEvent {
                index,
                failed,
                generation,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SIMPLE, TempDir, broken_fits, cube_fits, hdu, u16_fits};
    use show_core::ViewRequest;
    use std::sync::atomic::AtomicBool;

    const WAIT: Duration = Duration::from_secs(20);

    fn config() -> LibraryConfig {
        LibraryConfig::default()
    }

    fn no_prefetch() -> LibraryConfig {
        LibraryConfig {
            prefetch: false,
            ..LibraryConfig::default()
        }
    }

    /// `count` small files `img_00.fits` ...; file `i` is `20 + i` pixels wide so every one is told apart by its size.
    fn make_folder(dir: &TempDir, count: usize) -> Vec<PathBuf> {
        (0..count)
            .map(|i| {
                dir.write(
                    &format!("img_{i:02}.fits"),
                    &u16_fits(20 + i, 10, |x, y| (200 + x * 3 + y) as u16),
                )
            })
            .collect()
    }

    fn generation(library: &Library) -> u64 {
        library.folder().generation
    }

    /// The value of the pixel in the top left corner (the test images are flat or cubes of flat planes).
    fn first_sample(loaded: &Loaded) -> f32 {
        loaded.image().planes[0][0]
    }

    fn width(loaded: &Loaded) -> usize {
        loaded.summary().width
    }

    /// A loader that records which files it decoded and can hold one file back until `gate` opens.
    struct Probe {
        calls: Mutex<Vec<PathBuf>>,
        gated: Mutex<Option<PathBuf>>,
        open: Mutex<bool>,
        opened: Condvar,
        entered: AtomicBool,
    }

    impl Probe {
        fn new(gated: Option<PathBuf>) -> Arc<Probe> {
            Arc::new(Probe {
                calls: Mutex::new(Vec::new()),
                gated: Mutex::new(gated),
                open: Mutex::new(false),
                opened: Condvar::new(),
                entered: AtomicBool::new(false),
            })
        }

        /// Records the call and holds it back while its file is the gated one.
        fn enter(&self, path: &Path) {
            lock(&self.calls).push(path.to_path_buf());
            if lock(&self.gated).as_deref() == Some(path) {
                self.entered.store(true, Ordering::SeqCst);
                let mut open = lock(&self.open);
                while !*open {
                    open = self
                        .opened
                        .wait(open)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }

        fn loader(self: &Arc<Self>) -> Box<Loader> {
            let probe = Arc::clone(self);
            Box::new(move |path| {
                probe.enter(path);
                Loaded::load(path)
            })
        }

        fn thumb_loader(self: &Arc<Self>) -> Box<ThumbLoader> {
            let probe = Arc::clone(self);
            Box::new(move |path, edge| {
                probe.enter(path);
                thumbs::decode(path, edge)
            })
        }

        fn release(&self) {
            *lock(&self.open) = true;
            self.opened.notify_all();
        }

        fn calls_for(&self, path: &Path) -> usize {
            lock(&self.calls).iter().filter(|p| *p == path).count()
        }

        fn wait_entered(&self) {
            assert!(wait_until(WAIT, || self.entered.load(Ordering::SeqCst)));
        }
    }

    // ---- folder ------------------------------------------------------------------------------------------------------

    #[test]
    fn opening_a_file_lists_its_folder_in_natural_order() {
        let dir = TempDir::new();
        for n in [10, 2, 1] {
            dir.write(&format!("Light_{n}.fits"), &u16_fits(4, 4, |_, _| 9));
        }
        dir.write("readme.txt", b"x");
        let library = Library::new(no_prefetch());
        library.open(&dir.path("Light_2.fits")).unwrap();
        let folder = library.folder();
        let names: Vec<_> = folder
            .paths
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Light_1.fits", "Light_2.fits", "Light_10.fits"]);
        assert_eq!(folder.index, 1);
    }

    #[test]
    fn next_and_prev_stop_at_the_ends() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        assert_eq!(library.prev(), None);
        assert_eq!(library.next(), Some(files[1].clone()));
        library.open(&files[2]).unwrap();
        assert_eq!(library.next(), None);
        assert_eq!(library.prev(), Some(files[1].clone()));
    }

    #[test]
    fn open_index_opens_that_file_and_moves_the_position() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 4);
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        let (path, loaded) = library.open_index(3).unwrap();
        assert_eq!(path, files[3]);
        assert_eq!(width(&loaded), 23);
        assert_eq!(library.folder().index, 3);
        assert!(library.open_index(4).is_err());
        assert_eq!(library.folder().index, 3, "a missing index changes nothing");
    }

    #[test]
    fn a_file_the_listing_does_not_know_is_added_at_its_place() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 2);
        let odd = dir.write("img_00b.dat", &u16_fits(5, 5, |_, _| 1));
        let library = Library::new(no_prefetch());
        library.open(&odd).unwrap();
        let folder = library.folder();
        assert!(folder.paths.contains(&odd));
        assert_eq!(folder.paths[folder.index], odd);
        assert!(folder.paths.contains(&files[1]));
    }

    #[test]
    fn opening_a_file_of_another_folder_replaces_the_list() {
        let a = TempDir::new();
        let b = TempDir::new();
        make_folder(&a, 3);
        let in_b = make_folder(&b, 2);
        let library = Library::new(no_prefetch());
        library.open(&a.path("img_01.fits")).unwrap();
        assert_eq!(library.folder().paths.len(), 3);
        library.open(&in_b[1]).unwrap();
        let folder = library.folder();
        assert_eq!(folder.paths, in_b);
        assert_eq!(folder.index, 1);
    }

    #[test]
    fn a_failed_open_still_moves_the_position_so_browsing_goes_on() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 4);
        std::fs::write(&files[2], broken_fits()).unwrap();
        let library = Library::new(no_prefetch());
        library.open(&files[1]).unwrap();
        assert!(library.open_index(2).is_err());
        assert_eq!(library.folder().index, 2);
        assert_eq!(library.next(), Some(files[3].clone()));
        assert_eq!(width(&library.open_index(3).unwrap().1), 23);
    }

    // ---- cache -------------------------------------------------------------------------------------------------------

    #[test]
    fn a_cached_file_opens_without_decoding_again() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let library = Library::new(no_prefetch());
        let first = library.open(&files[0]).unwrap();
        library.open(&files[1]).unwrap();
        assert_eq!(library.decode_count(), 2);
        let again = library.open(&files[0]).unwrap();
        assert_eq!(library.decode_count(), 2, "served from the cache");
        assert!(Arc::ptr_eq(&first, &again));
    }

    #[test]
    fn the_cache_holds_three_images_by_default_and_drops_the_oldest() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 4);
        let library = Library::new(no_prefetch());
        for file in &files {
            library.open(file).unwrap();
        }
        assert_eq!(library.cache_usage().0, 3);
        assert!(!library.is_cached(&files[0]));
        assert!(library.is_cached(&files[3]));
        let before = library.decode_count();
        library.open(&files[0]).unwrap();
        assert_eq!(library.decode_count(), before + 1, "the oldest was dropped");
    }

    #[test]
    fn the_capacity_is_configurable() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let library = Library::new(LibraryConfig {
            cache_capacity: 1,
            ..no_prefetch()
        });
        for file in &files {
            library.open(file).unwrap();
        }
        assert_eq!(library.cache_usage().0, 1);
        assert!(library.is_cached(&files[2]));
    }

    #[test]
    fn the_cache_stays_within_its_byte_budget() {
        let dir = TempDir::new();
        let files: Vec<_> = (0..3)
            .map(|i| {
                dir.write(
                    &format!("big_{i}.fits"),
                    &u16_fits(64, 64, |x, y| (x * y) as u16),
                )
            })
            .collect();
        let each = Loaded::load(&files[0]).unwrap().bytes();
        let library = Library::new(LibraryConfig {
            byte_budget: each * 2 + each / 2,
            ..no_prefetch()
        });
        for file in &files {
            library.open(file).unwrap();
        }
        let (count, bytes) = library.cache_usage();
        assert_eq!(count, 2);
        assert!(bytes <= each * 2 + each / 2);
    }

    #[test]
    fn a_file_that_changed_on_disk_is_decoded_again() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(8, 8, |_, _| 100));
        let library = Library::new(no_prefetch());
        assert_eq!(width(&library.open(&path).unwrap()), 8);
        std::fs::write(&path, u16_fits(12, 8, |_, _| 100)).unwrap();
        assert_eq!(width(&library.open(&path).unwrap()), 12);
        assert_eq!(library.decode_count(), 2);
    }

    #[test]
    fn switching_the_hdu_is_cached_too() {
        let dir = TempDir::new();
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
        let path = dir.write("cube.fits", &[hdu(SIMPLE, 16, &[], &[], &[]), ext].concat());
        let library = Library::new(no_prefetch());
        let base = library.open(&path).unwrap();
        let before = library.decode_count();
        let plane1 = library.select(&base, 1, 1, &|| false).unwrap();
        assert_eq!(plane1.image().planes[0][0], 1100.0);
        assert_eq!(library.decode_count(), before + 1);
        let again = library.select(&base, 1, 1, &|| false).unwrap();
        assert_eq!(
            library.decode_count(),
            before + 1,
            "second switch is cached"
        );
        assert!(Arc::ptr_eq(&plane1, &again));
        // The plain open is the same image as HDU 1, plane 0.
        let plane0 = library.select(&base, 1, 0, &|| false).unwrap();
        assert!(Arc::ptr_eq(&plane0, &base));
    }

    // ---- prefetch ----------------------------------------------------------------------------------------------------

    #[test]
    fn the_neighbours_are_decoded_in_the_background_and_cached() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 5);
        let library = Library::new(config());
        library.open(&files[2]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.is_cached(&files[1]));
        assert!(library.is_cached(&files[3]));
        assert!(!library.is_cached(&files[0]));
        assert!(!library.is_cached(&files[4]));
        assert_eq!(library.decode_count(), 3);
        // The prefetch only fills the cache: the position stays where the user is.
        assert_eq!(library.folder().index, 2);
        // Moving on is instant: no decode, and the next neighbour is prefetched.
        library.open_index(3).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert_eq!(
            library.decode_count(),
            4,
            "only file 4 was decoded, file 3 came from the cache"
        );
        assert!(library.is_cached(&files[4]));
        assert!(library.is_cached(&files[2]), "the one just left stays");
    }

    #[test]
    fn prefetch_can_be_switched_off() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let library = Library::new(no_prefetch());
        library.open(&files[1]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert_eq!(library.decode_count(), 1);
    }

    #[test]
    fn prefetch_never_evicts_the_current_image() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 5);
        let library = Library::new(LibraryConfig {
            cache_capacity: 2,
            ..config()
        });
        library.open(&files[2]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.is_cached(&files[2]));
        assert_eq!(library.cache_usage().0, 2);
    }

    // ---- comparison (SIDSHOW-20) -------------------------------------------------------------------------------------

    #[test]
    fn the_compared_image_stays_in_the_cache_while_the_user_browses_on() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 9);
        let library = Library::new(config());
        library.open(&files[0]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        let second = library.load(&files[6]).unwrap();
        library.mark_compare(&second);
        let decodes = library.decode_count();
        for file in &files[1..5] {
            library.open(file).unwrap();
            assert!(library.wait_prefetch_idle(WAIT));
        }
        assert!(
            library.is_cached(&files[6]),
            "the compared image was dropped"
        );
        // Loading it again is a cache hit, not a decode.
        let before = library.decode_count();
        let again = library.load(&files[6]).unwrap();
        assert_eq!(library.decode_count(), before);
        assert!(Arc::ptr_eq(&again, &second));
        assert!(before > decodes, "browsing decoded the neighbours");
    }

    #[test]
    fn the_compared_image_counts_in_the_cache_and_goes_when_the_comparison_ends() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 9);
        let library = Library::new(LibraryConfig {
            cache_capacity: 2,
            ..no_prefetch()
        });
        library.open(&files[0]).unwrap();
        let second = library.load(&files[6]).unwrap();
        library.mark_compare(&second);
        let (count, bytes) = library.cache_usage();
        assert_eq!(count, 2);
        assert!(bytes >= second.bytes(), "B is part of the budget");
        // A third image does not push out the shown one or the compared one: the cache is one over until the comparison ends.
        library.load(&files[3]).unwrap();
        assert_eq!(library.cache_usage().0, 3);
        assert!(library.is_cached(&files[6]) && library.is_cached(&files[0]));
        library.clear_compare();
        assert!(
            !library.is_cached(&files[6]),
            "the cache is trimmed at once"
        );
        assert!(library.is_cached(&files[0]));
        assert_eq!(library.cache_usage().0, 2);
    }

    #[test]
    fn marking_another_image_as_compared_frees_the_first() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 9);
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        let first = library.load(&files[5]).unwrap();
        library.mark_compare(&first);
        let second = library.load(&files[7]).unwrap();
        library.mark_compare(&second);
        library.open(&files[1]).unwrap();
        library.open(&files[2]).unwrap();
        assert!(library.is_cached(&files[7]));
        assert!(!library.is_cached(&files[5]));
    }

    #[test]
    fn a_decode_for_a_file_the_user_moved_away_from_is_dropped() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 8);
        // Opening 2 prefetches 3 first, then 1; 3 is held back inside the decoder.
        let probe = Probe::new(Some(files[3].clone()));
        // Room for everything, so a late result could only be missing because it was thrown away.
        let roomy = LibraryConfig {
            cache_capacity: 10,
            ..config()
        };
        let library = Library::with_loader(roomy, probe.loader());
        library.open(&files[2]).unwrap();
        probe.wait_entered();
        // The user jumps to 6 while 3 is still being decoded.
        library.open(&files[6]).unwrap();
        probe.release();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(
            !library.is_cached(&files[3]),
            "the late result is thrown away"
        );
        assert_eq!(
            probe.calls_for(&files[1]),
            0,
            "the queued neighbour never started"
        );
        assert!(library.is_cached(&files[5]) && library.is_cached(&files[7]));
    }

    #[test]
    fn opening_a_file_that_is_being_prefetched_waits_for_it_instead_of_decoding_twice() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 5);
        let probe = Probe::new(Some(files[3].clone()));
        let library = Arc::new(Library::with_loader(config(), probe.loader()));
        library.open(&files[2]).unwrap();
        probe.wait_entered();
        let waiter = {
            let library = Arc::clone(&library);
            let target = files[3].clone();
            std::thread::spawn(move || library.load(&target).map(|l| width(&l)))
        };
        // Let the decode finish only once the second request is really waiting for it.
        assert!(wait_until(WAIT, || library.waiting_for(&files[3]) == 1));
        probe.release();
        assert_eq!(waiter.join().unwrap().unwrap(), 23);
        assert_eq!(probe.calls_for(&files[3]), 1);
    }

    #[test]
    fn a_broken_neighbour_is_remembered_as_an_error_and_not_retried() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 5);
        std::fs::write(&files[3], broken_fits()).unwrap();
        let probe = Probe::new(None);
        let library = Library::with_loader(config(), probe.loader());
        library.open(&files[2]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        let message = library.remembered_error(&files[3]).unwrap();
        assert!(!message.is_empty());
        assert_eq!(probe.calls_for(&files[3]), 1);

        // Browsing onto it shows the error at once, without reading the file again.
        let error = library.open_index(3).unwrap_err();
        assert!(matches!(error, SessionError::Remembered(_)), "{error}");
        assert_eq!(error.to_string(), message);
        // Moving back and forth around it does not retry either.
        library.open_index(2).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        library.open_index(1).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        library.open_index(2).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert_eq!(probe.calls_for(&files[3]), 1);

        // A repaired file (new size and time) is read again.
        std::fs::write(&files[3], u16_fits(30, 10, |_, _| 5)).unwrap();
        assert_eq!(width(&library.open_index(3).unwrap().1), 30);
    }

    // ---- thumbnails --------------------------------------------------------------------------------------------------

    #[test]
    fn thumbnails_are_made_in_the_background_with_the_right_size() {
        let dir = TempDir::new();
        let wide = dir.write(
            "a_wide.fits",
            &u16_fits(400, 200, |x, y| (100 + x + y) as u16),
        );
        dir.write(
            "b_tall.fits",
            &u16_fits(100, 300, |x, y| (100 + x + y) as u16),
        );
        let library = Library::new(no_prefetch());
        library.open(&wide).unwrap();
        assert!(
            library.thumbnail(0, generation(&library)).is_none(),
            "nothing is made before it is asked for"
        );
        library.request_thumbnails(0..2, generation(&library));
        assert!(library.wait_thumbnails_idle(WAIT));
        let a = library.thumbnail(0, generation(&library)).unwrap();
        let b = library.thumbnail(1, generation(&library)).unwrap();
        assert_eq!((a.width, a.height), (160, 80));
        assert_eq!((b.width, b.height), (53, 160));
        assert_eq!(a.rgba.len(), 160 * 80 * 4);
    }

    #[test]
    fn a_thumbnail_reuses_the_cached_image_and_does_not_cache_a_new_one() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        library.request_thumbnails(0..1, generation(&library));
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(0, generation(&library)).is_some());
        assert_eq!(
            library.decode_count(),
            1,
            "the cached image served the thumbnail"
        );

        library.request_thumbnails(2..3, generation(&library));
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(2, generation(&library)).is_some());
        assert_eq!(library.decode_count(), 2);
        assert!(
            !library.is_cached(&files[2]),
            "decoded for the thumbnail only, then dropped"
        );
        assert_eq!(library.cache_usage().0, 1);
    }

    #[test]
    fn a_broken_file_gets_an_error_marker_instead_of_a_thumbnail() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        std::fs::write(&files[1], broken_fits()).unwrap();
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        library.request_thumbnails(0..3, generation(&library));
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(0, generation(&library)).is_some());
        assert!(library.thumbnail(1, generation(&library)).is_none());
        assert!(
            matches!(library.thumbnail_status(1, generation(&library)), ThumbStatus::Failed(m) if !m.is_empty())
        );
        assert!(
            library.thumbnail(2, generation(&library)).is_some(),
            "the broken one does not stop the queue"
        );
    }

    #[test]
    fn the_listener_hears_about_every_finished_thumbnail() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        std::fs::write(&files[2], broken_fits()).unwrap();
        let library = Library::new(no_prefetch());
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        library.set_thumbnail_listener(move |event| lock(&sink).push(event));
        library.open(&files[0]).unwrap();
        let generation = generation(&library);
        library.request_thumbnails(1..3, generation);
        assert!(library.wait_thumbnails_idle(WAIT));
        let mut heard = lock(&events).clone();
        heard.sort_by_key(|e| e.index);
        assert_eq!(
            heard,
            [
                ThumbEvent {
                    index: 1,
                    failed: false,
                    generation
                },
                ThumbEvent {
                    index: 2,
                    failed: true,
                    generation
                },
            ]
        );
    }

    #[test]
    fn at_most_the_configured_number_of_thumbnails_is_kept() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 4);
        let library = Library::new(LibraryConfig {
            thumbnail_capacity: 2,
            ..no_prefetch()
        });
        library.open(&files[0]).unwrap();
        library.request_thumbnails(0..4, generation(&library));
        assert!(library.wait_thumbnails_idle(WAIT));
        let ready = (0..4)
            .filter(|i| library.thumbnail(*i, generation(&library)).is_some())
            .count();
        assert_eq!(ready, 2);
    }

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn a_range_beyond_the_folder_is_clipped() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 2);
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        library.request_thumbnails(1..500, generation(&library));
        library.request_thumbnails(7..3, generation(&library));
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(1, generation(&library)).is_some());
        assert!(library.thumbnail(5, generation(&library)).is_none());
    }

    // ---- read-only and the many-files case --------------------------------------------------------------------------

    /// Name, size and modification time of every entry of a folder.
    fn fingerprint(dir: &Path) -> Vec<(String, u64, Option<std::time::SystemTime>)> {
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                let meta = e.metadata().unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    meta.len(),
                    meta.modified().ok(),
                )
            })
            .collect();
        all.sort();
        all
    }

    #[test]
    fn browsing_prefetching_and_thumbnails_never_write_into_the_folder() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 6);
        std::fs::write(&files[4], broken_fits()).unwrap();
        let before = fingerprint(&dir.0);
        let library = Library::new(config());
        library.open(&files[2]).unwrap();
        library.request_thumbnails(0..6, generation(&library));
        let _ = library.open_index(3);
        let _ = library.open_index(4);
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.wait_thumbnails_idle(WAIT));
        assert_eq!(fingerprint(&dir.0), before);
    }

    #[test]
    fn three_hundred_files_with_one_broken_list_fast_and_browse_across_the_broken_one() {
        let dir = TempDir::new();
        let files: Vec<_> = (0..301)
            .map(|i| {
                dir.write(
                    &format!("Light_{i}.fits"),
                    &u16_fits(6, 4, |x, y| (100 + x * y) as u16),
                )
            })
            .collect();
        // Natural order puts Light_150 at index 150; make that one the broken file.
        std::fs::write(&files[150], broken_fits()).unwrap();

        let start = Instant::now();
        let listing = Library::scan(&files[0]).unwrap();
        let listed_in = start.elapsed();
        assert_eq!(listing.len(), 301);
        assert!(
            listed_in < Duration::from_millis(500),
            "listing took {listed_in:?}"
        );
        assert_eq!(
            listing[2], files[2],
            "natural order: Light_2 before Light_10"
        );
        assert_eq!(listing[150], files[150]);

        let library = Library::new(config());
        library.open(&files[149]).unwrap();
        // The neighbours are looked at in the background: the broken one is learnt, the good one cached.
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.remembered_error(&files[150]).is_some());
        assert!(library.is_cached(&files[148]));

        let start = Instant::now();
        let error = library.open_index(150).unwrap_err();
        assert!(!error.to_string().is_empty());
        assert_eq!(library.folder().index, 150);
        assert_eq!(library.next(), Some(files[151].clone()));
        let (path, loaded) = library.open_index(151).unwrap();
        assert_eq!(path, files[151]);
        assert_eq!(width(&loaded), 6);
        assert_eq!(library.prev(), Some(files[150].clone()));
        assert!(library.open_index(149).is_ok());
        assert!(start.elapsed() < Duration::from_secs(5), "browsing froze");
    }

    /// Real master flats (26 MP): after the prefetch, moving on must not decode and must take under 150 ms. Skipped without
    /// `SIDEREA_SHOW_SAMPLES` (a folder of sample files).
    #[test]
    fn with_real_samples_the_next_file_is_instant_after_the_prefetch() {
        let Some(folder) = std::env::var_os("SIDEREA_SHOW_SAMPLES") else {
            eprintln!("SIDEREA_SHOW_SAMPLES is not set: skipping");
            return;
        };
        let Some(files) = Library::scan(&PathBuf::from(folder).join("x.fits")) else {
            return;
        };
        let Some(start) = files.iter().position(|p| {
            p.to_string_lossy().contains("master-flat") || p.to_string_lossy().contains("CL-FILTER")
        }) else {
            eprintln!("no master flats among the samples: skipping");
            return;
        };
        if start + 1 >= files.len() {
            return;
        }
        let library = Library::new(config());
        let opened = Instant::now();
        library.open(&files[start]).unwrap();
        eprintln!("first open: {:?}", opened.elapsed());
        assert!(library.wait_prefetch_idle(Duration::from_secs(120)));
        let decodes = library.decode_count();
        let moved = Instant::now();
        library.open_index(start + 1).unwrap();
        let took = moved.elapsed();
        eprintln!("next after prefetch: {took:?}");
        assert_eq!(library.decode_count(), decodes, "served from the cache");
        assert!(took < Duration::from_millis(150), "next took {took:?}");
    }

    /// The whole step of the arrow keys on real 26 MP master flats (Bayer GBRG, 6248 x 4176): the library hands over the prefetched
    /// image, the session shows it (debayered, stretched) and the window's tile is drawn at 2560 x 1440 (a 1280 x 800 window on a
    /// Retina display). Prints the timings; they are the numbers in `docs/rendering.md`. Skipped without `SIDEREA_SHOW_SAMPLES`.
    #[test]
    fn with_real_samples_a_step_with_the_prefetch_takes_under_150_ms_in_colour() {
        let Some(folder) = std::env::var_os("SIDEREA_SHOW_SAMPLES") else {
            eprintln!("SIDEREA_SHOW_SAMPLES is not set: skipping");
            return;
        };
        let Some(files) = Library::scan(&PathBuf::from(folder).join("x.fits")) else {
            return;
        };
        let flats: Vec<&PathBuf> = files
            .iter()
            .filter(|p| p.to_string_lossy().contains("CL-FILTER"))
            .collect();
        if flats.len() < 4 {
            eprintln!("fewer than four master flats among the samples: skipping");
            return;
        }
        let library = Library::new(config());
        let session = crate::Session::new();
        let request = ViewRequest {
            x0: 0.0,
            y0: 0.0,
            scale: 2560.0 / 6248.0,
            out_w: 2560,
            out_h: 1440,
            channel: show_core::ChannelView::Rgb,
        };
        let first = Instant::now();
        let loaded = library.open(flats[0]).unwrap();
        session.show(loaded, || true).unwrap();
        session.render(&request).unwrap();
        eprintln!("cold open, shown and drawn: {:?}", first.elapsed());
        let index = files.iter().position(|p| p == flats[0]).unwrap();
        // Forward three times, then back twice: each step waits for the prefetch of the neighbours first, as a user who looks
        // at each frame for a moment does.
        let mut worst = Duration::ZERO;
        for target in [index + 1, index + 2, index + 3, index + 2, index + 1] {
            assert!(library.wait_prefetch_idle(Duration::from_secs(300)));
            let step = Instant::now();
            let (_, loaded) = library.open_index(target).unwrap();
            let handed = step.elapsed();
            let shown = session.show(loaded, || true).unwrap();
            let installed = step.elapsed();
            let drawn = shown.render(&request).unwrap();
            let total = step.elapsed();
            eprintln!(
                "step to {target}: handed over {handed:?}, installed {installed:?}, drawn {total:?} ({} bytes)",
                drawn.len()
            );
            // A decode would take hundreds of milliseconds: the image came from the cache.
            assert!(
                handed < Duration::from_millis(50),
                "handing over took {handed:?}"
            );
            worst = worst.max(total);
        }
        assert!(
            worst < Duration::from_millis(150),
            "the slowest step took {worst:?}"
        );
    }

    // ---- fix round 1 -------------------------------------------------------------------------------------------------

    #[test]
    fn stepping_through_the_planes_of_a_cube_does_not_pile_them_up_in_the_cache() {
        let dir = TempDir::new();
        let path = dir.write("cube.fits", &cube_fits(6, 100));
        let library = Library::new(no_prefetch());
        let base = library.open(&path).unwrap();
        for plane in 0..6 {
            let shown = library.select(&base, 1, plane, &|| false).unwrap();
            assert_eq!(first_sample(&shown), 100.0 + 1000.0 * plane as f32);
            assert!(
                library.cache_usage().0 <= 3,
                "plane {plane} left {} cached",
                library.cache_usage().0
            );
        }
    }

    /// Dragging the plane slider: every plane decoded for a moment must not push the prefetched neighbours out of the cache.
    #[test]
    fn decoding_planes_of_a_cube_does_not_push_the_cached_neighbours_out() {
        let dir = TempDir::new();
        let before = dir.write("a.fits", &u16_fits(20, 10, |_, _| 100));
        let cube = dir.write("b_cube.fits", &cube_fits(6, 100));
        let after = dir.write("c.fits", &u16_fits(22, 10, |_, _| 100));
        let library = Library::new(config());
        let base = library.open(&cube).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.is_cached(&before) && library.is_cached(&after));
        for plane in 1..6 {
            let shown = library.select(&base, 1, plane, &|| false).unwrap();
            assert_eq!(first_sample(&shown), 100.0 + 1000.0 * plane as f32);
            assert!(
                library.is_cached(&before) && library.is_cached(&after),
                "plane {plane} pushed a neighbour out"
            );
        }
    }

    /// A newer request (the slider moved on) ends the decode of a plane at the next safe point and leaves nothing behind.
    #[test]
    fn a_plane_that_was_overtaken_gives_up_and_is_not_cached() {
        let dir = TempDir::new();
        let path = dir.write("cube.fits", &cube_fits(6, 100));
        let library = Library::new(no_prefetch());
        let base = library.open(&path).unwrap();
        let (decodes, cached) = (library.decode_count(), library.cache_usage().0);
        assert!(matches!(
            library.select(&base, 1, 2, &|| true),
            Err(SessionError::Cancelled)
        ));
        assert_eq!(library.cache_usage().0, cached, "the plane was cached");
        // Nothing is remembered: asking again decodes it.
        let again = library.select(&base, 1, 2, &|| false).unwrap();
        assert_eq!(first_sample(&again), 2100.0);
        assert_eq!(library.decode_count(), decodes + 2);
    }

    #[test]
    fn a_decode_somebody_waits_for_is_kept_even_when_there_is_no_room_next_to_the_shown_image() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 5);
        let each = Loaded::load(&files[2]).unwrap().bytes();
        let probe = Probe::new(Some(files[3].clone()));
        let roomy_in_count_not_in_bytes = LibraryConfig {
            cache_capacity: 10,
            byte_budget: each + each / 2,
            ..config()
        };
        let library = Arc::new(Library::with_loader(
            roomy_in_count_not_in_bytes,
            probe.loader(),
        ));
        library.open(&files[2]).unwrap();
        probe.wait_entered();
        let waiter = {
            let library = Arc::clone(&library);
            let target = files[3].clone();
            std::thread::spawn(move || library.load(&target).map(|l| width(&l)))
        };
        assert!(wait_until(WAIT, || library.waiting_for(&files[3]) == 1));
        probe.release();
        assert_eq!(waiter.join().unwrap().unwrap(), 23);
        assert_eq!(
            probe.calls_for(&files[3]),
            1,
            "the waiter must not decode it a second time"
        );
    }

    #[test]
    fn an_explicit_open_reads_a_file_again_that_the_prefetch_found_broken() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 5);
        std::fs::write(&files[3], broken_fits()).unwrap();
        let probe = Probe::new(None);
        let library = Library::with_loader(config(), probe.loader());
        library.open(&files[2]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert_eq!(probe.calls_for(&files[3]), 1);
        let error = library.load(&files[3]).unwrap_err();
        assert!(!matches!(error, SessionError::Remembered(_)), "{error}");
        assert_eq!(probe.calls_for(&files[3]), 2, "an explicit open retries");
        // Browsing onto it is still answered at once.
        assert!(matches!(
            library.open_index(3).unwrap_err(),
            SessionError::Remembered(_)
        ));
        assert_eq!(probe.calls_for(&files[3]), 2);
    }

    #[test]
    fn a_failure_to_read_a_file_is_not_remembered_and_the_next_open_succeeds() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 5);
        let flaky = files[3].clone();
        let failed_once = Arc::new(AtomicBool::new(false));
        let loader: Box<Loader> = Box::new(move |path| {
            if path == flaky && !failed_once.swap(true, Ordering::SeqCst) {
                return Err(SessionError::Read(show_io::Error::Io(
                    std::io::Error::other("the share went away"),
                )));
            }
            Loaded::load(path)
        });
        let library = Library::with_loader(config(), loader);
        library.open(&files[2]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.remembered_error(&files[3]).is_none());
        assert_eq!(width(&library.open_index(3).unwrap().1), 23);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_rewritten_with_the_same_size_and_the_old_mtime_is_decoded_again() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(8, 8, |_, _| 100));
        let library = Library::new(no_prefetch());
        let first = library.open(&path).unwrap();
        assert_eq!(first_sample(&first), 100.0);
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        // The change time moves with the clock of the filesystem (a jiffy on Linux, a second on some filesystems): rewrite until it did.
        let before = FileStamp::of(&path).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            std::fs::write(&path, u16_fits(8, 8, |_, _| 200)).unwrap();
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
            if FileStamp::of(&path).unwrap() != before || Instant::now() > deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let second = library.open(&path).unwrap();
        assert_eq!(first_sample(&second), 200.0);
        assert_eq!(library.decode_count(), 2);
    }

    #[test]
    fn switching_the_hdu_of_a_file_that_changed_reads_the_new_file() {
        let dir = TempDir::new();
        let path = dir.write("cube.fits", &cube_fits(3, 100));
        let library = Library::new(no_prefetch());
        let base = library.open(&path).unwrap();
        std::fs::write(&path, cube_fits(5, 500)).unwrap();
        let plane = library.select(&base, 1, 3, &|| false).unwrap();
        assert_eq!(first_sample(&plane), 3500.0);
        // The plain open of the changed file is the new file too, not something made from the old document.
        let plain = library.open(&path).unwrap();
        assert_eq!(first_sample(&plain), 500.0);
    }

    #[test]
    fn a_thumbnail_decode_and_a_prefetch_do_not_run_at_the_same_time() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 6);
        let probe = Probe::new(Some(files[4].clone()));
        let library = Library::with_loaders(config(), probe.loader(), probe.thumb_loader());
        library.open(&files[1]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        // The thumbnail thread starts decoding file 4 and is held inside the decoder.
        library.request_thumbnails(4..5, generation(&library));
        probe.wait_entered();
        // Moving to file 2 makes file 3 a prefetch target; it must wait for the thumbnail decode to end.
        library.open(&files[2]).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(
            probe.calls_for(&files[3]),
            0,
            "prefetch ran next to a thumbnail decode"
        );
        probe.release();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.wait_thumbnails_idle(WAIT));
        assert_eq!(probe.calls_for(&files[3]), 1);
        assert!(library.thumbnail(4, generation(&library)).is_some());
    }

    #[test]
    fn opening_another_folder_drops_the_thumbnails_still_to_be_made_for_the_old_one() {
        let a = TempDir::new();
        let b = TempDir::new();
        let in_a = make_folder(&a, 6);
        let in_b = make_folder(&b, 2);
        let probe = Probe::new(Some(in_a[0].clone()));
        let library = Library::with_loaders(no_prefetch(), probe.loader(), probe.thumb_loader());
        library.open(&in_a[3]).unwrap();
        library.request_thumbnails(0..6, generation(&library));
        probe.wait_entered();
        library.open(&in_b[0]).unwrap();
        probe.release();
        assert!(library.wait_thumbnails_idle(WAIT));
        for file in [&in_a[1], &in_a[2], &in_a[4], &in_a[5]] {
            assert_eq!(
                probe.calls_for(file),
                0,
                "{file:?} was decoded for a folder that was left"
            );
        }
    }

    #[test]
    fn a_window_load_goes_before_thumbnails() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let probe = Probe::new(Some(files[2].clone()));
        let library = Arc::new(Library::with_loaders(
            no_prefetch(),
            probe.loader(),
            probe.thumb_loader(),
        ));
        library.arrive(&files[0], Library::scan(&files[0]));
        let loading = {
            let library = Arc::clone(&library);
            let target = files[2].clone();
            std::thread::spawn(move || library.load(&target).map(|l| width(&l)))
        };
        probe.wait_entered();
        library.request_thumbnails(0..2, generation(&library));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(
            probe.calls_for(&files[0]) + probe.calls_for(&files[1]),
            0,
            "thumbnails ran during a window load"
        );
        probe.release();
        assert_eq!(loading.join().unwrap().unwrap(), 22);
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(1, generation(&library)).is_some());
    }

    #[test]
    fn the_folder_generation_changes_with_the_list_and_ties_thumbnails_to_it() {
        let a = TempDir::new();
        let b = TempDir::new();
        let in_a = make_folder(&a, 3);
        let in_b = make_folder(&b, 2);
        let library = Library::new(no_prefetch());
        library.open(&in_a[0]).unwrap();
        let first = generation(&library);
        library.open(&in_a[1]).unwrap();
        assert_eq!(
            generation(&library),
            first,
            "the same list keeps its generation"
        );
        assert!(library.request_thumbnails(0..3, first));
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(0, first).is_some());

        library.open(&in_b[0]).unwrap();
        let second = generation(&library);
        assert!(second > first);
        assert_eq!(library.thumbnail_status(0, first), ThumbStatus::Stale);
        assert!(library.thumbnail(0, first).is_none());
        assert!(
            !library.request_thumbnails(0..2, first),
            "a request for the old list is refused"
        );
        assert_eq!(library.thumbnail_status(0, second), ThumbStatus::Pending);
        assert_eq!(
            library.thumbnail_status(9, second),
            ThumbStatus::Stale,
            "no such index"
        );

        // A file the listing did not have shifts the indices: that is a new generation as well.
        let odd = b.write("img_00b.dat", &u16_fits(5, 5, |_, _| 1));
        library.open(&odd).unwrap();
        assert!(generation(&library) > second);
    }

    #[test]
    fn the_thumbnail_event_carries_the_generation_of_the_folder() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 2);
        let library = Library::new(no_prefetch());
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        library.set_thumbnail_listener(move |event| lock(&sink).push(event));
        library.open(&files[0]).unwrap();
        let generation = generation(&library);
        assert!(generation > 0);
        library.request_thumbnails(1..2, generation);
        assert!(library.wait_thumbnails_idle(WAIT));
        assert_eq!(
            lock(&events)
                .iter()
                .map(|e| e.generation)
                .collect::<Vec<_>>(),
            [generation]
        );
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn a_path_spelled_with_other_letter_case_is_found_in_the_listing() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let library = Library::new(no_prefetch());
        let shouted = dir.path("IMG_01.FITS");
        library.arrive(&shouted, Some(files.clone()));
        let folder = library.folder();
        assert_eq!(folder.paths, files, "no second entry for the same file");
        assert_eq!(folder.index, 1);
    }

    #[test]
    fn a_decoder_that_panics_does_not_block_the_next_open_of_the_file() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(8, 8, |_, _| 100));
        let panicked = Arc::new(AtomicBool::new(false));
        let loader: Box<Loader> = Box::new(move |path| {
            assert!(
                panicked.swap(true, Ordering::SeqCst),
                "decoder failure on purpose"
            );
            Loaded::load(path)
        });
        let library = Arc::new(Library::with_loader(no_prefetch(), loader));
        let first = {
            let library = Arc::clone(&library);
            let path = path.clone();
            std::thread::spawn(move || library.load(&path).map(|_| ()))
        };
        assert!(first.join().is_err(), "the first decode panics");
        let done = Arc::new(AtomicBool::new(false));
        let second = {
            let (library, done, path) = (Arc::clone(&library), Arc::clone(&done), path.clone());
            std::thread::spawn(move || {
                let result = library.load(&path).map(|_| ());
                done.store(true, Ordering::SeqCst);
                result
            })
        };
        assert!(
            wait_until(WAIT, || done.load(Ordering::SeqCst)),
            "the second open hangs behind the dead decode"
        );
        assert!(second.join().unwrap().is_ok());
    }

    #[test]
    fn images_that_leave_the_cache_are_freed_in_the_background() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 2);
        let library = Library::new(LibraryConfig {
            cache_capacity: 1,
            ..no_prefetch()
        });
        let first = std::sync::Arc::downgrade(&library.open(&files[0]).unwrap());
        library.open(&files[1]).unwrap();
        assert!(
            wait_until(WAIT, || first.upgrade().is_none()),
            "the evicted image is still alive"
        );
    }

    // ---- SIDSHOW-10 re-review: what the window shows, and who waits for whom -----------------------------------------------

    #[test]
    fn a_load_that_is_never_installed_does_not_take_the_protection_of_the_image_on_screen() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 4);
        let probe = Probe::new(Some(files[0].clone()));
        let two = LibraryConfig {
            cache_capacity: 2,
            ..no_prefetch()
        };
        let library = Arc::new(Library::with_loader(two, probe.loader()));
        // A slow open of file 0 is overtaken by file 1, which is installed.
        let slow = {
            let library = Arc::clone(&library);
            let target = files[0].clone();
            std::thread::spawn(move || library.load(&target).map(|l| width(&l)))
        };
        probe.wait_entered();
        let on_screen = library.load(&files[1]).unwrap();
        library.mark_shown(&on_screen);
        library.arrive(&files[1], Library::scan(&files[1]));
        probe.release();
        // The slow one finishes and is rejected by the caller: it is not installed.
        slow.join().unwrap().unwrap();
        // The next load needs room: it must be the rejected image that goes, not the one on screen.
        library.load(&files[2]).unwrap();
        assert!(
            library.is_cached(&files[1]),
            "the image on screen was evicted"
        );
    }

    #[test]
    fn an_open_never_waits_behind_a_thumbnail_decode_for_a_file_the_prefetch_has_picked() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 6);
        let probe = Probe::new(Some(files[5].clone()));
        let library = Arc::new(Library::with_loaders(
            config(),
            probe.loader(),
            probe.thumb_loader(),
        ));
        library.open(&files[1]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        // The thumbnail thread is inside a decode and holds the background slot.
        library.request_thumbnails(5..6, generation(&library));
        probe.wait_entered();
        // Moving on makes file 3 a prefetch target; the prefetch has to wait for the slot.
        library.open(&files[2]).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        // Now the user opens that very file: it must not wait for the thumbnail, nor for a prefetch that has not started.
        let (sender, receiver) = std::sync::mpsc::channel();
        let opening = {
            let library = Arc::clone(&library);
            let target = files[3].clone();
            std::thread::spawn(move || {
                let _ = sender.send(library.load(&target).map(|l| width(&l)));
            })
        };
        let answered = receiver.recv_timeout(Duration::from_secs(3));
        probe.release();
        opening.join().unwrap();
        assert_eq!(
            answered
                .expect("the open waited behind the thumbnail")
                .unwrap(),
            23
        );
    }

    // ---- SIDSHOW-14: debayer ahead of time ---------------------------------------------------------------------------------

    const RGGB: &str = "BAYERPAT= 'RGGB    '";

    /// `count` colour-camera frames `bayer_00.fits` ...: red sites 3000, green 2000, blue 1000.
    fn make_bayer_folder(dir: &TempDir, count: usize) -> Vec<PathBuf> {
        (0..count)
            .map(|i| {
                dir.write(
                    &format!("bayer_{i:02}.fits"),
                    &crate::testutil::u16_fits_with(
                        32,
                        32,
                        |x, y| match (x % 2, y % 2) {
                            (0, 0) => 3000,
                            (1, 1) => 1000,
                            _ => 2000,
                        },
                        &[RGGB],
                    ),
                )
            })
            .collect()
    }

    #[test]
    fn the_prefetch_debayers_a_bayer_neighbour_ahead_of_time() {
        let dir = TempDir::new();
        let files = make_bayer_folder(&dir, 4);
        let library = Library::new(config());
        let shown = library.open(&files[1]).unwrap();
        assert!(
            !shown.has_debayered(),
            "an open shows the mosaic as decoded"
        );
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.load(&files[2]).unwrap().has_debayered());
        assert!(library.load(&files[0]).unwrap().has_debayered());
    }

    #[test]
    fn with_debayer_off_the_prefetch_keeps_the_raw_mosaic() {
        let dir = TempDir::new();
        let files = make_bayer_folder(&dir, 3);
        let library = Library::new(config());
        library.set_prefetch_debayer(false);
        library.open(&files[1]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.is_cached(&files[2]));
        assert!(!library.load(&files[2]).unwrap().has_debayered());
    }

    #[test]
    fn a_mono_neighbour_is_not_debayered() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let library = Library::new(config());
        library.open(&files[1]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(!library.load(&files[2]).unwrap().has_debayered());
    }

    #[test]
    fn the_debayered_image_counts_in_the_cache_budget() {
        let dir = TempDir::new();
        let files = make_bayer_folder(&dir, 3);
        let plain = Loaded::load(&files[0]).unwrap();
        let with = Loaded::load(&files[0]).unwrap().with_debayer();
        assert!(
            with.bytes() > plain.bytes() * 3,
            "three planes and their levels come on top of the mosaic"
        );
        // Room for the shown mosaic and one neighbour with its colour image (1 + 4 mosaics of bytes): the neighbour is kept in colour
        // and the cache counts all of it.
        let roomy = LibraryConfig {
            byte_budget: plain.bytes() * 5 + plain.bytes() / 2,
            cache_capacity: 10,
            ..LibraryConfig::default()
        };
        let library = Library::new(roomy);
        library.open(&files[0]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.load(&files[1]).unwrap().has_debayered());
        let (_, bytes) = library.cache_usage();
        assert!(bytes >= plain.bytes() + with.bytes(), "counted {bytes}");
    }

    #[test]
    fn the_cache_counts_what_a_prefetched_mosaic_really_holds() {
        let dir = TempDir::new();
        let files = make_bayer_folder(&dir, 3);
        let library = Library::new(config());
        let shown = library.open(&files[1]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        let neighbour = library.load(&files[2]).unwrap();
        let (count, bytes) = library.cache_usage();
        assert_eq!(count, 3);
        assert!(
            bytes >= shown.bytes() + neighbour.bytes(),
            "{bytes} < the images it holds"
        );
        assert!(neighbour.bytes() > shown.bytes());
    }

    // ---- SIDSHOW-14 review, fix round 1 ------------------------------------------------------------------------------------

    #[test]
    fn a_load_that_was_overtaken_while_it_decoded_is_dropped_and_cached_nowhere() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let probe = Probe::new(Some(files[1].clone()));
        let library = Arc::new(Library::with_loader(no_prefetch(), probe.loader()));
        let overtaken = Arc::new(AtomicBool::new(false));
        let loading = {
            let library = Arc::clone(&library);
            let overtaken = Arc::clone(&overtaken);
            let target = files[1].clone();
            std::thread::spawn(move || {
                library
                    .load_cancellable(&target, true, &|| overtaken.load(Ordering::SeqCst))
                    .map(|l| width(&l))
            })
        };
        probe.wait_entered();
        overtaken.store(true, Ordering::SeqCst);
        probe.release();
        assert!(matches!(
            loading.join().unwrap(),
            Err(SessionError::Cancelled)
        ));
        assert!(!library.is_cached(&files[1]));
        // Nothing is remembered about the file: the next open decodes it.
        assert_eq!(width(&library.load(&files[1]).unwrap()), 21);
    }

    #[test]
    fn a_file_is_found_by_its_position_only_with_the_generation_it_was_read_with() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        let generation = generation(&library);
        assert_eq!(
            library.path_in_generation(2, generation),
            Some(files[2].clone())
        );
        assert_eq!(
            library.path_in_generation(3, generation),
            None,
            "no such position"
        );
        assert_eq!(
            library.path_in_generation(1, generation + 1),
            None,
            "the folder is another one by now"
        );
    }

    #[test]
    fn a_step_for_an_old_folder_generation_is_refused() {
        let a = TempDir::new();
        let b = TempDir::new();
        let in_a = make_folder(&a, 3);
        let in_b = make_folder(&b, 3);
        let library = Library::new(no_prefetch());
        library.open(&in_a[0]).unwrap();
        let old = generation(&library);
        assert!(library.browse_load(1, old, &|| false).is_some());
        library.open(&in_b[0]).unwrap();
        assert!(
            library.browse_load(1, old, &|| false).is_none(),
            "an index of folder A must not open a file of folder B"
        );
        let (path, loaded) = library
            .browse_load(1, generation(&library), &|| false)
            .unwrap();
        assert_eq!(path, in_b[1]);
        assert_eq!(width(&loaded.unwrap()), 21);
    }

    #[test]
    fn a_step_onto_a_known_broken_file_answers_at_once() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 3);
        std::fs::write(&files[1], broken_fits()).unwrap();
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        let gen_now = generation(&library);
        assert!(
            library
                .browse_load(1, gen_now, &|| false)
                .unwrap()
                .1
                .is_err()
        );
        let decodes = library.decode_count();
        let again = library.browse_load(1, gen_now, &|| false).unwrap().1;
        assert!(matches!(again, Err(SessionError::Remembered(_))));
        assert_eq!(library.decode_count(), decodes);
    }

    #[test]
    fn a_prefetch_that_would_not_fit_with_its_colour_image_stays_raw() {
        let dir = TempDir::new();
        let files = make_bayer_folder(&dir, 3);
        let plain = Loaded::load(&files[0]).unwrap().bytes();
        // Room for the shown mosaic and one more mosaic, but not for a mosaic plus its colour image.
        let tight = LibraryConfig {
            byte_budget: plain * 2 + plain / 2,
            cache_capacity: 10,
            ..LibraryConfig::default()
        };
        let library = Library::new(tight);
        library.open(&files[0]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(library.is_cached(&files[1]), "the neighbour was dropped");
        assert!(!library.load(&files[1]).unwrap().has_debayered());
    }

    #[test]
    fn a_prefetch_does_not_push_out_the_neighbour_that_fits() {
        let dir = TempDir::new();
        let files = make_bayer_folder(&dir, 3);
        let plain = Loaded::load(&files[0]).unwrap().bytes();
        // Room for the shown mosaic and one neighbour, not for two.
        let tight = LibraryConfig {
            byte_budget: plain * 2 + plain / 2,
            cache_capacity: 10,
            ..LibraryConfig::default()
        };
        let library = Library::new(tight);
        library.set_prefetch_debayer(false);
        library.open(&files[1]).unwrap();
        assert!(library.wait_prefetch_idle(WAIT));
        assert!(
            library.is_cached(&files[2]),
            "the neighbour in the direction of browsing was pushed out by the other one"
        );
        assert!(!library.is_cached(&files[0]));
    }

    #[test]
    fn the_image_on_screen_is_protected_under_the_stamp_it_was_loaded_with() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &u16_fits(8, 8, |_, _| 100));
        let library = Library::new(no_prefetch());
        let first = library.load(&path).unwrap();
        let first_stamp = FileStamp::of(&path).unwrap();
        // The file is replaced and loaded again by a request that is then overtaken.
        std::fs::write(&path, u16_fits(9, 9, |_, _| 200)).unwrap();
        library.load(&path).unwrap();
        library.mark_shown(&first);
        let shown = lock(&library.inner.state).shown.clone().unwrap();
        assert_eq!(shown.stamp, first_stamp);
    }

    #[test]
    fn opening_a_file_the_listing_does_not_know_again_keeps_the_generation() {
        let dir = TempDir::new();
        dir.write("a.fits", &u16_fits(4, 4, |_, _| 9));
        let odd = dir.write("b.fit.part", &u16_fits(4, 4, |_, _| 9));
        let library = Library::new(no_prefetch());
        library.open(&odd).unwrap();
        let first = generation(&library);
        library.open(&odd).unwrap();
        assert_eq!(generation(&library), first, "the list did not change");
    }

    #[test]
    fn dropping_the_library_ends_its_threads() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 2);
        let library = Library::new(config());
        library.open(&files[0]).unwrap();
        // Let both threads go to sleep first: a thread that is busy would see the flag on its own.
        assert!(library.wait_prefetch_idle(WAIT));
        std::thread::sleep(Duration::from_millis(50));
        let inner = Arc::downgrade(&library.inner);
        drop(library);
        assert!(
            wait_until(WAIT, || inner.upgrade().is_none()),
            "a worker thread is still running"
        );
    }
}
