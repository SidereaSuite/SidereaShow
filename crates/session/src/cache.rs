//! What the session remembers between opens: decoded images (LRU, bounded by count and by bytes) and files that failed to open.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::lru::Lru;
use crate::{Loaded, first_image_hdu};

/// Identity of a file as it is on disk: size, modification time and, where the platform has it, a change time or id that a
/// same-size rewrite cannot hide. A cached image or error is valid only for the stamp it was made under, so a file that is replaced
/// or grows (a capture still writing) is read again.
///
/// Size and mtime alone miss a new file of the same length whose mtime is equal: capture tools that overwrite one name, `cp -p` /
/// `rsync -t`, and FAT/exFAT cards with a 2 s mtime resolution. So the stamp adds, on Unix, inode, device and the change time
/// (`ctime`, which a program cannot set and which moves with every write or replace, also with a metadata-only change such as an
/// extended attribute, which only costs one more decode); on Windows the creation time. That one is weaker: NTFS gives a file that
/// is created or renamed onto a name just freed the old creation time (file system tunneling), so on Windows only size and mtime
/// do the work until the file index or change time is added. On a filesystem whose change time has a granularity of a second (ext3,
/// HFS+, some network shares) a same-size rewrite within the same second as the first read stays undetected. All of it comes from the
/// one `metadata()` call that reads the size; no file content is read.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileStamp {
    mtime: Option<SystemTime>,
    len: u64,
    identity: [i64; 4],
}

#[cfg(unix)]
fn identity(meta: &std::fs::Metadata) -> [i64; 4] {
    use std::os::unix::fs::MetadataExt;
    [
        meta.ino() as i64,
        meta.dev() as i64,
        meta.ctime(),
        meta.ctime_nsec(),
    ]
}

#[cfg(windows)]
fn identity(meta: &std::fs::Metadata) -> [i64; 4] {
    use std::os::windows::fs::MetadataExt;
    [meta.creation_time() as i64, 0, 0, 0]
}

#[cfg(not(any(unix, windows)))]
fn identity(_meta: &std::fs::Metadata) -> [i64; 4] {
    [0; 4]
}

impl FileStamp {
    pub fn of(path: &Path) -> io::Result<FileStamp> {
        let meta = std::fs::metadata(path)?;
        Ok(FileStamp {
            mtime: meta.modified().ok(),
            len: meta.len(),
            identity: identity(&meta),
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
    /// The second image of a comparison (SIDSHOW-20): protected from eviction like the image on screen while it is shown.
    compared: Option<CacheKey>,
}

impl Cache {
    pub fn new(capacity: usize, budget: usize) -> Cache {
        Cache {
            lru: Lru::new(),
            capacity,
            budget,
            bytes: 0,
            compared: None,
        }
    }

    /// Protects the image `compared` (the second one of a comparison) from eviction, or lifts the protection with `None`. The image
    /// counts in the budget like any other; a prefetch makes room next to it as it does next to the image on screen.
    pub fn set_compared(&mut self, compared: Option<CacheKey>) {
        self.compared = compared;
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

    /// Adds an image and drops the least recently used ones until count and bytes fit again. The image `shown` is on screen and is
    /// never dropped (other planes or HDUs of the same file are ordinary entries), and neither is the new image, unless it is only
    /// a prefetch (`keep_new` false): a neighbour that does not fit next to the shown image is not worth evicting anything for, so
    /// it is dropped again. Returns whether the new image is in the cache afterwards, and the images that left it: the caller drops
    /// them after releasing its locks (freeing a large image is not instant).
    #[must_use]
    pub fn insert(
        &mut self,
        key: CacheKey,
        loaded: Arc<Loaded>,
        shown: Option<&CacheKey>,
        keep_new: bool,
    ) -> (bool, Vec<Arc<Loaded>>) {
        let bytes = loaded.bytes();
        let mut victims = Vec::new();
        if let Some(old) = self.lru.insert(key.clone(), Entry { loaded, bytes }) {
            self.bytes -= old.bytes;
            victims.push(old.loaded);
        }
        self.bytes += bytes;
        self.evict(Some(&key), shown, &[], &mut victims);
        if !keep_new && self.over_limit() {
            if let Some(entry) = self.lru.remove(&key) {
                self.bytes -= entry.bytes;
                victims.push(entry.loaded);
            }
            return (false, victims);
        }
        (true, victims)
    }

    /// Whether an image of `extra` bytes fits next to what a prefetch must not push out: the `shown` image, the compared one and the
    /// cached images of the other prefetch `targets`. `own` is the file of the new image (an older entry of it is replaced, so it does not count).
    pub fn fits_next_to(
        &self,
        extra: usize,
        shown: Option<&CacheKey>,
        targets: &[PathBuf],
        own: &Path,
    ) -> bool {
        let (bytes, count) = self
            .lru
            .iter()
            .filter(|(key, _)| {
                key.path != own
                    && (Some(*key) == shown
                        || Some(*key) == self.compared.as_ref()
                        || targets.contains(&key.path))
            })
            .fold((0_usize, 0_usize), |(b, n), (_, entry)| {
                (b + entry.bytes, n + 1)
            });
        bytes.saturating_add(extra) <= self.budget && count < self.capacity
    }

    /// Adds a prefetched image. Unlike [`Cache::insert`] it never pushes out the shown image or the cached image of another target:
    /// when it does not fit next to those, it is not added at all (and nothing is evicted for it). It returns whether it was added,
    /// and the images that left (the new one among them when it was refused).
    #[must_use]
    pub fn insert_prefetch(
        &mut self,
        key: CacheKey,
        loaded: Arc<Loaded>,
        shown: Option<&CacheKey>,
        targets: &[PathBuf],
    ) -> (bool, Vec<Arc<Loaded>>) {
        if !self.fits_next_to(loaded.bytes(), shown, targets, &key.path) {
            return (false, vec![loaded]);
        }
        let bytes = loaded.bytes();
        let mut victims = Vec::new();
        if let Some(old) = self.lru.insert(key.clone(), Entry { loaded, bytes }) {
            self.bytes -= old.bytes;
            victims.push(old.loaded);
        }
        self.bytes += bytes;
        self.evict(Some(&key), shown, targets, &mut victims);
        (true, victims)
    }

    /// Marks every cached image of these files as recently used.
    pub fn touch_paths(&mut self, paths: &[PathBuf]) {
        let keys: Vec<CacheKey> = self
            .lru
            .iter()
            .filter(|(key, _)| paths.contains(&key.path))
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            self.lru.touch(&key);
        }
    }

    /// Drops the least recently used images until the limits hold, keeping only the `shown` one. Called when the file on screen
    /// changes: until then the one just left was protected, and the cache may hold one image too many.
    #[must_use]
    pub fn trim(&mut self, shown: Option<&CacheKey>) -> Vec<Arc<Loaded>> {
        let mut victims = Vec::new();
        self.evict(None, shown, &[], &mut victims);
        victims
    }

    fn over_limit(&self) -> bool {
        self.lru.len() > self.capacity || self.bytes > self.budget
    }

    /// Drops the least recently used images that are neither `newest` nor `shown` nor of a file in `keep`, until the limits hold.
    fn evict(
        &mut self,
        newest: Option<&CacheKey>,
        shown: Option<&CacheKey>,
        keep: &[PathBuf],
        victims: &mut Vec<Arc<Loaded>>,
    ) {
        while self.over_limit() {
            let victim = self.lru.oldest_where(|key, _| {
                Some(key) != newest
                    && Some(key) != shown
                    && Some(key) != self.compared.as_ref()
                    && !keep.contains(&key.path)
            });
            let Some(entry) = victim.and_then(|key| self.lru.remove(&key)) else {
                break;
            };
            self.bytes -= entry.bytes;
            victims.push(entry.loaded);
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

    /// Forgets a failure: the file opened this time.
    pub fn remove(&mut self, path: &Path, stamp: &FileStamp) {
        self.lru.remove(&(path.to_path_buf(), stamp.clone()));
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

    type Item = (PathBuf, FileStamp, Arc<Loaded>);

    fn key_of(item: &Item) -> CacheKey {
        CacheKey::of(&item.0, &item.2, &item.1)
    }

    fn add(cache: &mut Cache, item: &Item, shown: Option<&CacheKey>) {
        let (_, victims) = cache.insert(key_of(item), Arc::clone(&item.2), shown, true);
        drop(victims);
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
    fn the_image_on_screen_is_never_evicted() {
        let dir = TempDir::new();
        let items: Vec<_> = (0..3)
            .map(|i| load(&dir, &format!("{i}.fits"), 8))
            .collect();
        let mut cache = Cache::new(2, usize::MAX);
        let shown = key_of(&items[0]);
        add(&mut cache, &items[0], None);
        add(&mut cache, &items[1], Some(&shown));
        add(&mut cache, &items[2], Some(&shown));
        assert!(cache.contains_default(&items[0].0, &items[0].1));
        assert!(!cache.contains_default(&items[1].0, &items[1].1));
        assert!(cache.contains_default(&items[2].0, &items[2].1));
    }

    #[test]
    fn the_image_compared_with_the_one_on_screen_is_never_evicted() {
        let dir = TempDir::new();
        let items: Vec<_> = (0..4)
            .map(|i| load(&dir, &format!("{i}.fits"), 8))
            .collect();
        let mut cache = Cache::new(2, usize::MAX);
        let shown = key_of(&items[0]);
        add(&mut cache, &items[0], None);
        add(&mut cache, &items[1], Some(&shown));
        cache.set_compared(Some(key_of(&items[1])));
        add(&mut cache, &items[2], Some(&shown));
        add(&mut cache, &items[3], Some(&shown));
        assert!(
            cache.contains_default(&items[0].0, &items[0].1),
            "on screen"
        );
        assert!(cache.contains_default(&items[1].0, &items[1].1), "compared");
        assert!(!cache.contains_default(&items[2].0, &items[2].1));
        assert!(cache.contains_default(&items[3].0, &items[3].1), "newest");
        // Lifting the protection lets the next trim bring the cache back within its count.
        cache.set_compared(None);
        let victims = cache.trim(Some(&shown));
        assert_eq!(cache.len(), 2);
        assert_eq!(victims.len(), 1);
        assert!(!cache.contains_default(&items[1].0, &items[1].1));
    }

    #[test]
    fn a_prefetch_does_not_fit_when_the_compared_image_takes_the_room() {
        let dir = TempDir::new();
        let items: Vec<_> = (0..4)
            .map(|i| load(&dir, &format!("{i}.fits"), 8))
            .collect();
        let mut cache = Cache::new(3, usize::MAX);
        let shown = key_of(&items[0]);
        let targets = vec![items[2].0.clone(), items[3].0.clone()];
        add(&mut cache, &items[0], Some(&shown));
        add(&mut cache, &items[1], Some(&shown));
        cache.set_compared(Some(key_of(&items[1])));
        let (first, _) = cache.insert_prefetch(
            key_of(&items[2]),
            Arc::clone(&items[2].2),
            Some(&shown),
            &targets,
        );
        assert!(
            first,
            "the shown, the compared and one neighbour fill three"
        );
        let (second, _) = cache.insert_prefetch(
            key_of(&items[3]),
            Arc::clone(&items[3].2),
            Some(&shown),
            &targets,
        );
        assert!(!second, "no room for the other neighbour next to both");
        assert_eq!(cache.len(), 3);
        assert!(cache.contains_default(&items[1].0, &items[1].1));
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
        let shown = key_of(&current);
        add(&mut cache, &current, Some(&shown));
        let (kept, _victims) = cache.insert(
            key_of(&neighbour),
            Arc::clone(&neighbour.2),
            Some(&shown),
            false,
        );
        assert!(!kept);
        assert!(cache.contains_default(&current.0, &current.1));
        assert!(!cache.contains_default(&neighbour.0, &neighbour.1));
    }

    #[test]
    fn evicted_images_are_handed_back_for_dropping_outside_the_lock() {
        let dir = TempDir::new();
        let items: Vec<_> = (0..3)
            .map(|i| load(&dir, &format!("{i}.fits"), 8))
            .collect();
        let mut cache = Cache::new(2, usize::MAX);
        add(&mut cache, &items[0], None);
        add(&mut cache, &items[1], None);
        let (_, victims) = cache.insert(key_of(&items[2]), Arc::clone(&items[2].2), None, true);
        assert_eq!(victims.len(), 1);
        assert!(Arc::ptr_eq(&victims[0], &items[0].2));
        assert!(cache.trim(None).is_empty());
    }

    /// A same-size rewrite with the old mtime put back (what `cp -p`, rsync -t and a coarse card clock produce) is still another file.
    #[cfg(unix)]
    #[test]
    fn a_rewrite_of_the_same_size_and_mtime_changes_the_stamp() {
        let dir = TempDir::new();
        let path = dir.write("a.fits", &[1_u8; 4096]);
        let before = FileStamp::of(&path).unwrap();
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        // The change time moves with the clock of the filesystem (a jiffy on Linux, a second on some filesystems): rewrite until it did.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let after = loop {
            std::fs::write(&path, [2_u8; 4096]).unwrap();
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
            let after = FileStamp::of(&path).unwrap();
            if after != before || std::time::Instant::now() > deadline {
                break after;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        assert_eq!(after.len, before.len);
        assert_eq!(after.mtime, before.mtime);
        assert_ne!(after, before);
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
        let _ = cache.insert(key, other, None, true);
        assert!(!cache.contains_default(&item.0, &item.1));
    }
}
