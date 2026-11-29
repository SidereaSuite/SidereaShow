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

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use show_core::StretchMode;

use crate::cache::{Cache, CacheKey, ErrorMemo, FileStamp};
use crate::folder::{self, FolderInfo, folder_of, sort_naturally};
use crate::thumbs::{self, Thumb, ThumbStatus, ThumbStore};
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

/// A thumbnail finished (or failed) for the file at `index` of the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbEvent {
    pub index: usize,
    pub failed: bool,
}

type Loader = dyn Fn(&Path) -> Result<Loaded, SessionError> + Send + Sync;
type Listener = dyn Fn(ThumbEvent) + Send + Sync;

/// How often a waiting background thread looks at the clock; it is woken sooner when there is work.
const POLL: Duration = Duration::from_millis(10);
const IDLE_WAIT: Duration = Duration::from_millis(500);

#[derive(Default)]
struct State {
    /// The files of the folder in natural order.
    folder: Vec<PathBuf>,
    dir: Option<PathBuf>,
    /// Position of the file last arrived at.
    index: usize,
    current: Option<PathBuf>,
    /// The neighbours the prefetch is for. A decode that finishes for a file that is no longer in here is thrown away.
    targets: Vec<PathBuf>,
    /// Targets not started yet.
    queue: VecDeque<PathBuf>,
    /// Files being decoded right now, with the number of callers waiting for the result.
    inflight: HashMap<PathBuf, usize>,
}

struct Inner {
    config: LibraryConfig,
    loader: Box<Loader>,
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
    /// Loads a caller is waiting for right now; the background threads give way to them.
    explicit: AtomicUsize,
    /// 1 while the prefetch thread decodes.
    prefetching: AtomicUsize,
    /// 1 while the thumbnail thread has a file in hand.
    thumbnailing: AtomicUsize,
    decodes: AtomicUsize,
    closed: AtomicBool,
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

pub struct Library {
    inner: Arc<Inner>,
}

impl Library {
    pub fn new(config: LibraryConfig) -> Library {
        Self::with_loader(config, Box::new(Loaded::load))
    }

    /// A library that decodes with `loader` (tests count and delay the decodes with it).
    pub(crate) fn with_loader(config: LibraryConfig, loader: Box<Loader>) -> Library {
        let inner = Arc::new(Inner {
            cache: Mutex::new(Cache::new(config.cache_capacity, config.byte_budget)),
            thumbs: Mutex::new(ThumbStore::new(config.thumbnail_capacity)),
            config,
            loader,
            state: Mutex::new(State::default()),
            work: Condvar::new(),
            finished: Condvar::new(),
            errors: Mutex::new(ErrorMemo::new()),
            thumb_work: Condvar::new(),
            listener: Mutex::new(None),
            explicit: AtomicUsize::new(0),
            prefetching: AtomicUsize::new(0),
            thumbnailing: AtomicUsize::new(0),
            decodes: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
        });
        // A thread that cannot be started leaves its feature off; opening files still works.
        let worker = Arc::clone(&inner);
        let _ = std::thread::Builder::new()
            .name("show-prefetch".into())
            .spawn(move || worker.prefetch_loop());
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

    /// The image a plain open of `path` shows: from the cache when the file is unchanged, otherwise decoded. A file that failed
    /// before and has not changed since fails again at once (`SessionError::Remembered`). Does not touch the folder position.
    pub fn load(&self, path: &Path) -> Result<Arc<Loaded>, SessionError> {
        let inner = &self.inner;
        let stamp = FileStamp::of(path).map_err(show_io::Error::from)?;
        lock(&inner.thumbs).drop_if_stale(path, &stamp);
        let _explicit = Explicit::start(&inner.explicit);
        // `claim` returns false when the file is cached (or was decoded by somebody else while we waited).
        while !inner.claim(path, &stamp, true)? {
            if let Some(loaded) = lock(&inner.cache).default_of(path, &stamp, true) {
                return Ok(loaded);
            }
        }
        let result = inner.decode(path, &stamp, true);
        inner.release(path);
        result
    }

    /// Another HDU or cube plane of the document `base` is from. Cached like a file, so going back and forth does not decode again.
    pub fn select(
        &self,
        base: &Arc<Loaded>,
        hdu: usize,
        plane: usize,
    ) -> Result<Arc<Loaded>, SessionError> {
        let inner = &self.inner;
        let path = base.document().path.clone();
        let stamp = FileStamp::of(&path).map_err(show_io::Error::from)?;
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
                let loaded = Arc::new(base.select(hdu, plane)?);
                let current = lock(&inner.state).current.clone();
                let key = CacheKey::of(&path, &loaded, &stamp);
                lock(&inner.cache).insert(key, Arc::clone(&loaded), current.as_deref(), true);
                loaded
            }
        };
        // The stretch mode the window has chosen carries over to the other HDU, as it does without the cache.
        let mode = base.stretch().mode;
        Ok(
            if mode != StretchMode::AutoStf && loaded.stretch().mode != mode {
                Arc::new(loaded.with_stretch_mode(mode))
            } else {
                loaded
            },
        )
    }

    // ---- folder ------------------------------------------------------------------------------------------------------

    /// Lists the folder of `path` (see [`folder::scan`]). Reads the directory only; do it outside any lock.
    pub fn scan(path: &Path) -> Option<Vec<PathBuf>> {
        folder::scan(path).ok()
    }

    /// Records that the window now shows (or tried to show) `path`: sets the folder position, replaces the folder list by `listing`
    /// when one is given, and starts the prefetch of the neighbours. Cheap and in memory only. Call it also when the load failed:
    /// browsing continues from a broken file.
    pub fn arrive(&self, path: &Path, listing: Option<Vec<PathBuf>>) {
        let inner = &self.inner;
        let mut state = lock(&inner.state);
        let dir = folder_of(path);
        match listing {
            Some(list) => state.folder = list,
            // Without a fresh listing the old one stays if it is the same folder.
            None if state.dir.as_deref() != Some(dir.as_path()) => state.folder = Vec::new(),
            None => {}
        }
        if !state.folder.iter().any(|p| p == path) {
            // Opened by a name the listing does not have (an odd extension, a file that just appeared).
            state.folder.push(path.to_path_buf());
            sort_naturally(&mut state.folder);
        }
        let index = state.folder.iter().position(|p| p == path).unwrap_or(0);
        let forward = index >= state.index || state.dir.as_deref() != Some(dir.as_path());
        state.dir = Some(dir);
        state.index = index;
        state.current = Some(path.to_path_buf());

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
        let prefetch = inner.config.prefetch && inner.config.cache_capacity >= 2;
        state.targets = if prefetch { targets } else { Vec::new() };
        state.queue = state.targets.iter().cloned().collect();
        drop(state);
        // The file just left is no longer protected; the cache may be one image over its limit until now.
        lock(&inner.cache).trim(Some(path));
        inner.work.notify_all();
    }

    /// Opens a file: lists its folder, loads it and moves the folder position to it (also when loading fails).
    pub fn open(&self, path: &Path) -> Result<Arc<Loaded>, SessionError> {
        let listing = Self::scan(path);
        let result = self.load(path);
        self.arrive(path, listing);
        result
    }

    /// Opens the file at `index` of the folder list. The position moves there also when the file is broken.
    pub fn open_index(&self, index: usize) -> Result<(PathBuf, Arc<Loaded>), SessionError> {
        let path = self.path_at(index).ok_or_else(|| {
            SessionError::Read(show_io::Error::Malformed(
                "There is no file at that position of the folder.".to_owned(),
            ))
        })?;
        let result = self.load(&path);
        self.arrive(&path, None);
        result.map(|loaded| (path, loaded))
    }

    pub fn folder(&self) -> FolderInfo {
        let state = lock(&self.inner.state);
        FolderInfo {
            paths: state.folder.clone(),
            index: state.index,
        }
    }

    pub fn path_at(&self, index: usize) -> Option<PathBuf> {
        lock(&self.inner.state).folder.get(index).cloned()
    }

    /// The file after the current one; `None` at the end (no wrap-around).
    pub fn next(&self) -> Option<PathBuf> {
        let state = lock(&self.inner.state);
        state.folder.get(state.index + 1).cloned()
    }

    /// The file before the current one; `None` at the start (no wrap-around).
    pub fn prev(&self) -> Option<PathBuf> {
        let state = lock(&self.inner.state);
        state
            .index
            .checked_sub(1)
            .and_then(|i| state.folder.get(i))
            .cloned()
    }

    // ---- thumbnails --------------------------------------------------------------------------------------------------

    /// Asks for the thumbnails of the files at `range` (clipped to the folder). They go in front of everything requested before,
    /// in the order of the range, so what the window shows now is made first.
    pub fn request_thumbnails(&self, range: Range<usize>) {
        let paths: Vec<PathBuf> = {
            let state = lock(&self.inner.state);
            let end = range.end.min(state.folder.len());
            let start = range.start.min(end);
            state.folder[start..end].to_vec()
        };
        lock(&self.inner.thumbs).request(paths);
        self.inner.thumb_work.notify_all();
    }

    /// The thumbnail of the file at `index`, once it is made.
    pub fn thumbnail(&self, index: usize) -> Option<Arc<Thumb>> {
        match self.thumbnail_status(index) {
            ThumbStatus::Ready(thumb) => Some(thumb),
            ThumbStatus::Pending | ThumbStatus::Failed(_) => None,
        }
    }

    /// Whether the thumbnail of the file at `index` is made, failed or still to come.
    pub fn thumbnail_status(&self, index: usize) -> ThumbStatus {
        match self.path_at(index) {
            Some(path) => lock(&self.inner.thumbs).status(&path),
            None => ThumbStatus::Pending,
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

    /// The remembered error of a file that failed to open and has not changed since.
    pub fn remembered_error(&self, path: &Path) -> Option<String> {
        let stamp = FileStamp::of(path).ok()?;
        lock(&self.inner.errors).get(path, &stamp)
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
        self.inner.closed.store(true, Ordering::SeqCst);
        self.inner.work.notify_all();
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

    /// Makes the caller the one that decodes `path`. Returns `Ok(false)` when the file was decoded by somebody else while the
    /// caller waited (or is already served), `Err` for a remembered failure. With `wait` false a file that is being decoded
    /// returns `Ok(false)` at once instead of waiting.
    fn claim(&self, path: &Path, stamp: &FileStamp, wait: bool) -> Result<bool, SessionError> {
        loop {
            if let Some(message) = lock(&self.errors).get(path, stamp) {
                return Err(SessionError::Remembered(message));
            }
            if lock(&self.cache).contains_default(path, stamp) {
                return Ok(false);
            }
            let mut state = lock(&self.state);
            match state.inflight.get_mut(path) {
                None => {
                    state.inflight.insert(path.to_path_buf(), 0);
                    return Ok(true);
                }
                Some(_) if !wait => return Ok(false),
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

    fn release(&self, path: &Path) {
        lock(&self.state).inflight.remove(path);
        self.finished.notify_all();
    }

    /// Decodes a file that `claim` handed over and caches the result (`explicit`: somebody waits for it; otherwise it is a prefetch
    /// that is thrown away when it is no longer wanted). A failure of a prefetch is remembered; a failure of an explicit open is
    /// returned but not remembered, so a second try reads the file again.
    fn decode(
        &self,
        path: &Path,
        stamp: &FileStamp,
        explicit: bool,
    ) -> Result<Arc<Loaded>, SessionError> {
        self.decodes.fetch_add(1, Ordering::SeqCst);
        let result = (self.loader)(path).map(Arc::new);
        match &result {
            Ok(loaded) => {
                let (current, keep) = {
                    let state = lock(&self.state);
                    let waiting = state.inflight.get(path).copied().unwrap_or(0) > 0;
                    (
                        state.current.clone(),
                        explicit || waiting || state.targets.iter().any(|t| t == path),
                    )
                };
                if keep {
                    let key = CacheKey::of(path, loaded, stamp);
                    lock(&self.cache).insert(key, Arc::clone(loaded), current.as_deref(), explicit);
                }
            }
            Err(error) if !explicit => {
                lock(&self.errors).insert(path, stamp, error.to_string());
            }
            Err(_) => {}
        }
        result
    }

    // ---- prefetch thread ---------------------------------------------------------------------------------------------

    fn prefetch_loop(self: Arc<Self>) {
        loop {
            let path = {
                let mut state = lock(&self.state);
                loop {
                    if self.is_closed() {
                        return;
                    }
                    if let Some(path) = state.queue.pop_front() {
                        // Set under the lock, so "queue empty and not prefetching" never shows a file in hand as idle.
                        self.prefetching.store(1, Ordering::SeqCst);
                        break path;
                    }
                    state = self
                        .work
                        .wait_timeout(state, IDLE_WAIT)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            };
            // The window comes first: a file somebody waits for is decoded before the neighbours.
            while self.explicit.load(Ordering::SeqCst) > 0 && !self.is_closed() {
                std::thread::sleep(POLL);
            }
            self.prefetch_one(&path);
            self.prefetching.store(0, Ordering::SeqCst);
        }
    }

    fn prefetch_one(&self, path: &Path) {
        // The user may have moved on while this waited in the queue.
        if !lock(&self.state).targets.iter().any(|t| t == path) {
            return;
        }
        let Ok(stamp) = FileStamp::of(path) else {
            return;
        };
        // Already cached, remembered as broken or being decoded by somebody else: nothing to do.
        if let Ok(true) = self.claim(path, &stamp, false) {
            let _ = self.decode(path, &stamp, false);
            self.release(path);
        }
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
                        .wait_timeout(store, IDLE_WAIT)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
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
        let result = stamp
            .as_ref()
            .ok_or_else(|| "The file could not be read.".to_owned())
            .and_then(|stamp| self.thumbnail_of(path, stamp).map_err(|e| e.to_string()));
        let failed = result.is_err();
        lock(&self.thumbs).put(path, stamp, result);
        self.notify(path, failed);
    }

    /// Uses the cached image when there is one; otherwise decodes, makes the preview and lets the image go again.
    fn thumbnail_of(&self, path: &Path, stamp: &FileStamp) -> Result<Thumb, SessionError> {
        let cached = lock(&self.cache).default_of(path, stamp, false);
        let loaded = match cached {
            Some(loaded) => loaded,
            None => {
                if let Some(message) = lock(&self.errors).get(path, stamp) {
                    return Err(SessionError::Remembered(message));
                }
                self.decodes.fetch_add(1, Ordering::SeqCst);
                Arc::new((self.loader)(path)?)
            }
        };
        thumbs::render(&loaded, self.config.thumbnail_edge)
    }

    fn notify(&self, path: &Path, failed: bool) {
        let index = lock(&self.state).folder.iter().position(|p| p == path);
        let listener = lock(&self.listener).clone();
        if let (Some(index), Some(listener)) = (index, listener) {
            listener(ThumbEvent { index, failed });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SIMPLE, TempDir, broken_fits, hdu, u16_fits};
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

        fn loader(self: &Arc<Self>) -> Box<Loader> {
            let probe = Arc::clone(self);
            Box::new(move |path| {
                lock(&probe.calls).push(path.to_path_buf());
                if lock(&probe.gated).as_deref() == Some(path) {
                    probe.entered.store(true, Ordering::SeqCst);
                    let mut open = lock(&probe.open);
                    while !*open {
                        open = probe
                            .opened
                            .wait(open)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                }
                Loaded::load(path)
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
        let plane1 = library.select(&base, 1, 1).unwrap();
        assert_eq!(plane1.pixel_at(0.0, 0.0).unwrap().raw, vec![1100.0]);
        assert_eq!(library.decode_count(), before + 1);
        let again = library.select(&base, 1, 1).unwrap();
        assert_eq!(
            library.decode_count(),
            before + 1,
            "second switch is cached"
        );
        assert!(Arc::ptr_eq(&plane1, &again));
        // The plain open is the same image as HDU 1, plane 0.
        let plane0 = library.select(&base, 1, 0).unwrap();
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
        assert_eq!(library.decode_count(), 3);
        assert!(library.wait_prefetch_idle(WAIT));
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
        // Give the second request time to arrive at the claim, then let the decode finish.
        std::thread::sleep(Duration::from_millis(100));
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
            library.thumbnail(0).is_none(),
            "nothing is made before it is asked for"
        );
        library.request_thumbnails(0..2);
        assert!(library.wait_thumbnails_idle(WAIT));
        let a = library.thumbnail(0).unwrap();
        let b = library.thumbnail(1).unwrap();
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
        library.request_thumbnails(0..1);
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(0).is_some());
        assert_eq!(
            library.decode_count(),
            1,
            "the cached image served the thumbnail"
        );

        library.request_thumbnails(2..3);
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(2).is_some());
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
        library.request_thumbnails(0..3);
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(0).is_some());
        assert!(library.thumbnail(1).is_none());
        assert!(matches!(library.thumbnail_status(1), ThumbStatus::Failed(m) if !m.is_empty()));
        assert!(
            library.thumbnail(2).is_some(),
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
        library.request_thumbnails(1..3);
        assert!(library.wait_thumbnails_idle(WAIT));
        let mut heard = lock(&events).clone();
        heard.sort_by_key(|e| e.index);
        assert_eq!(
            heard,
            [
                ThumbEvent {
                    index: 1,
                    failed: false
                },
                ThumbEvent {
                    index: 2,
                    failed: true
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
        library.request_thumbnails(0..4);
        assert!(library.wait_thumbnails_idle(WAIT));
        let ready = (0..4).filter(|i| library.thumbnail(*i).is_some()).count();
        assert_eq!(ready, 2);
    }

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn a_range_beyond_the_folder_is_clipped() {
        let dir = TempDir::new();
        let files = make_folder(&dir, 2);
        let library = Library::new(no_prefetch());
        library.open(&files[0]).unwrap();
        library.request_thumbnails(1..500);
        library.request_thumbnails(7..3);
        assert!(library.wait_thumbnails_idle(WAIT));
        assert!(library.thumbnail(1).is_some());
        assert!(library.thumbnail(5).is_none());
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
        library.request_thumbnails(0..6);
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
            listed_in < Duration::from_millis(50),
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
}
