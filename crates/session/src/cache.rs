//! What the session remembers between opens: decoded images (LRU, bounded by count and by bytes) and files that failed to open.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::lru::Lru;
use crate::{Loaded, first_image_hdu};

/// Size and modification time of a file. A cached image or error is valid only for the stamp it was made under, so a file that
/// is replaced or grows (a capture still writing) is read again.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileStamp {
    mtime: Option<SystemTime>,
    len: u64,
}

impl FileStamp {
    pub fn of(path: &Path) -> io::Result<FileStamp> {
        let meta = std::fs::metadata(path)?;
        Ok(FileStamp {
            mtime: meta.modified().ok(),
            len: meta.len(),
        })
    }
}

/// Which decoded image: the file as it was, and the HDU and cube plane within it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub path: PathBuf,
    pub hdu: usize,
    pub plane: usize,
    pub stamp: FileStamp,
}

impl CacheKey {
    pub fn of(path: &Path, loaded: &Loaded, stamp: &FileStamp) -> CacheKey {
        let summary = loaded.summary();
        CacheKey {
            path: path.to_path_buf(),
            hdu: summary.hdu,
            plane: summary.plane,
            stamp: stamp.clone(),
        }
    }
}

struct Entry {
    loaded: Arc<Loaded>,
    bytes: usize,
}

/// Decoded images, least recently used first out. Holds at most `capacity` images and `budget` bytes of samples.
pub struct Cache {
    lru: Lru<CacheKey, Entry>,
    capacity: usize,
    budget: usize,
    bytes: usize,
}

impl Cache {
    pub fn new(capacity: usize, budget: usize) -> Cache {
        Cache {
            lru: Lru::new(),
            capacity,
            budget,
            bytes: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.lru.len()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn get(&mut self, key: &CacheKey) -> Option<Arc<Loaded>> {
        self.lru.get(key).map(|e| Arc::clone(&e.loaded))
    }

    /// The image a plain open of the file shows (first image HDU, plane 0), if it is cached. `touch` marks it recently used.
    pub fn default_of(
        &mut self,
        path: &Path,
        stamp: &FileStamp,
        touch: bool,
    ) -> Option<Arc<Loaded>> {
        let key = self
            .lru
            .iter()
            .find(|(k, e)| {
                k.path == path
                    && k.stamp == *stamp
                    && k.plane == 0
                    && first_image_hdu(e.loaded.document()) == Some(k.hdu)
            })
            .map(|(k, _)| k.clone())?;
        if touch {
            self.lru.touch(&key);
        }
        self.lru.peek(&key).map(|e| Arc::clone(&e.loaded))
    }

    pub fn contains_default(&mut self, path: &Path, stamp: &FileStamp) -> bool {
        self.default_of(path, stamp, false).is_some()
    }

    /// Adds an image and drops the least recently used ones until count and bytes fit again. Nothing of the file `current` is
    /// dropped (it is on screen), and neither is the new image, unless it is only a prefetch (`keep_new` false): a neighbour that
    /// does not fit next to the current image is not worth evicting anything for, so it is dropped again. Returns whether the new
    /// image is in the cache afterwards.
    pub fn insert(
        &mut self,
        key: CacheKey,
        loaded: Arc<Loaded>,
        current: Option<&Path>,
        keep_new: bool,
    ) -> bool {
        let bytes = loaded.bytes();
        if let Some(old) = self.lru.insert(key.clone(), Entry { loaded, bytes }) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        self.evict(&key, current);
        if !keep_new && self.over_limit() {
            if let Some(entry) = self.lru.remove(&key) {
                self.bytes -= entry.bytes;
            }
            return false;
        }
        true
    }

    /// Drops the least recently used images until the limits hold, keeping only the images of the `current` file. Called when the
    /// current file changes: until then the file just left was protected, and the cache may hold one image too many.
    pub fn trim(&mut self, current: Option<&Path>) {
        while self.over_limit() {
            let victim = self
                .lru
                .oldest_where(|key, _| current != Some(key.path.as_path()));
            let Some(entry) = victim.and_then(|key| self.lru.remove(&key)) else {
                break;
            };
            self.bytes -= entry.bytes;
        }
    }

    fn over_limit(&self) -> bool {
        self.lru.len() > self.capacity || self.bytes > self.budget
    }

    /// Drops the least recently used images that are neither `newest` nor of the `current` file, until the limits hold.
    fn evict(&mut self, newest: &CacheKey, current: Option<&Path>) {
        while self.over_limit() {
            let victim = self
                .lru
                .oldest_where(|key, _| key != newest && current != Some(key.path.as_path()));
            let Some(entry) = victim.and_then(|key| self.lru.remove(&key)) else {
                break;
            };
            self.bytes -= entry.bytes;
        }
    }
}

/// Files that failed to open, by name and stamp: browsing back onto a broken file shows its error at once, and a neighbour that
/// was found broken while prefetching is not decoded again and again.
pub struct ErrorMemo {
    lru: Lru<(PathBuf, FileStamp), String>,
}

const ERROR_MEMO_CAPACITY: usize = 1024;

impl ErrorMemo {
    pub fn new() -> ErrorMemo {
        ErrorMemo { lru: Lru::new() }
    }

    pub fn get(&mut self, path: &Path, stamp: &FileStamp) -> Option<String> {
        self.lru.get(&(path.to_path_buf(), stamp.clone())).cloned()
    }

    pub fn insert(&mut self, path: &Path, stamp: &FileStamp, message: String) {
        self.lru
            .insert((path.to_path_buf(), stamp.clone()), message);
        while self.lru.len() > ERROR_MEMO_CAPACITY {
            match self.lru.oldest_where(|_, _| true) {
                Some(oldest) => {
                    self.lru.remove(&oldest);
                }
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TempDir, u16_fits};

    fn load(dir: &TempDir, name: &str, edge: usize) -> (PathBuf, FileStamp, Arc<Loaded>) {
        let path = dir.write(name, &u16_fits(edge, edge, |x, y| (x * y) as u16));
        let stamp = FileStamp::of(&path).unwrap();
        let loaded = Arc::new(Loaded::load(&path).unwrap());
        (path, stamp, loaded)
    }

    fn add(cache: &mut Cache, item: &(PathBuf, FileStamp, Arc<Loaded>), current: Option<&Path>) {
        let key = CacheKey::of(&item.0, &item.2, &item.1);
        cache.insert(key, Arc::clone(&item.2), current, true);
    }

    #[test]
    fn the_least_recently_used_image_goes_when_the_count_is_exceeded() {
        let dir = TempDir::new();
        let items: Vec<_> = (0..4)
            .map(|i| load(&dir, &format!("{i}.fits"), 8))
            .collect();
        let mut cache = Cache::new(3, usize::MAX);
        for item in &items[..3] {
            add(&mut cache, item, None);
        }
        // Touch the oldest so the second one is the least recently used.
        assert!(cache.default_of(&items[0].0, &items[0].1, true).is_some());
        add(&mut cache, &items[3], None);
        assert_eq!(cache.len(), 3);
        assert!(cache.contains_default(&items[0].0, &items[0].1));
        assert!(!cache.contains_default(&items[1].0, &items[1].1));
        assert!(cache.contains_default(&items[3].0, &items[3].1));
    }

    #[test]
    fn images_go_when_the_byte_budget_is_exceeded_even_below_the_count() {
        let dir = TempDir::new();
        let items: Vec<_> = (0..3)
            .map(|i| load(&dir, &format!("{i}.fits"), 64))
            .collect();
        let each = items[0].2.bytes();
        let mut cache = Cache::new(10, each * 2 + each / 2);
        for item in &items {
            add(&mut cache, item, None);
        }
        assert_eq!(cache.len(), 2, "two images fit, three do not");
        assert!(cache.bytes() <= each * 2 + each / 2);
        assert!(!cache.contains_default(&items[0].0, &items[0].1));
    }

    #[test]
    fn the_image_of_the_current_file_is_never_evicted() {
        let dir = TempDir::new();
        let items: Vec<_> = (0..3)
            .map(|i| load(&dir, &format!("{i}.fits"), 8))
            .collect();
        let mut cache = Cache::new(2, usize::MAX);
        add(&mut cache, &items[0], None);
        add(&mut cache, &items[1], Some(&items[0].0));
        add(&mut cache, &items[2], Some(&items[0].0));
        assert!(cache.contains_default(&items[0].0, &items[0].1));
        assert!(!cache.contains_default(&items[1].0, &items[1].1));
        assert!(cache.contains_default(&items[2].0, &items[2].1));
    }

    #[test]
    fn a_single_image_over_the_budget_stays_because_it_is_on_screen_anyway() {
        let dir = TempDir::new();
        let item = load(&dir, "big.fits", 64);
        let mut cache = Cache::new(3, 100);
        add(&mut cache, &item, None);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn a_prefetched_neighbour_that_does_not_fit_is_dropped_instead_of_the_current_image() {
        let dir = TempDir::new();
        let current = load(&dir, "a.fits", 64);
        let neighbour = load(&dir, "b.fits", 64);
        let mut cache = Cache::new(3, current.2.bytes() + 10);
        add(&mut cache, &current, Some(&current.0));
        let key = CacheKey::of(&neighbour.0, &neighbour.2, &neighbour.1);
        let kept = cache.insert(key, Arc::clone(&neighbour.2), Some(&current.0), false);
        assert!(!kept);
        assert!(cache.contains_default(&current.0, &current.1));
        assert!(!cache.contains_default(&neighbour.0, &neighbour.1));
    }

    #[test]
    fn a_changed_file_is_not_a_cache_hit() {
        let dir = TempDir::new();
        let item = load(&dir, "a.fits", 8);
        let mut cache = Cache::new(3, usize::MAX);
        add(&mut cache, &item, None);
        std::fs::write(&item.0, u16_fits(9, 9, |_, _| 5)).unwrap();
        let changed = FileStamp::of(&item.0).unwrap();
        assert!(!cache.contains_default(&item.0, &changed));
    }

    #[test]
    fn a_selected_hdu_is_not_the_default_image() {
        let dir = TempDir::new();
        let item = load(&dir, "a.fits", 8);
        let mut cache = Cache::new(3, usize::MAX);
        let other = Arc::new(item.2.select(0, 0).unwrap());
        // Same file, but filed under another HDU number: not what a plain open shows.
        let mut key = CacheKey::of(&item.0, &other, &item.1);
        key.hdu = 7;
        cache.insert(key, other, None, true);
        assert!(!cache.contains_default(&item.0, &item.1));
    }
}
