//! Thumbnails of the files of the folder: the finished ones (LRU) and the queue of those still to make.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use show_core::{ChannelView, ViewRequest};

use crate::cache::FileStamp;
use crate::lru::Lru;
use crate::{Loaded, SessionError, Shown, ViewState};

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
}

enum Made {
    Ready(Arc<Thumb>),
    Failed(String),
}

struct Entry {
    /// The file as it was when the thumbnail was made; `None` when it could not even be looked at.
    stamp: Option<FileStamp>,
    made: Made,
}

pub struct ThumbStore {
    done: Lru<PathBuf, Entry>,
    capacity: usize,
    /// Files to make, next one first.
    queue: VecDeque<PathBuf>,
}

/// Requests that are not served yet are kept, but not without bound.
const QUEUE_LIMIT: usize = 4096;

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
                made: Made::Failed(message),
                ..
            }) => ThumbStatus::Failed(message.clone()),
        }
    }

    /// True when a thumbnail (or its failure) of this file as it is now exists.
    pub fn is_current(&self, path: &Path, stamp: Option<&FileStamp>) -> bool {
        self.done
            .peek(&path.to_path_buf())
            .is_some_and(|e| e.stamp.is_some() && e.stamp.as_ref() == stamp)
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

    pub fn put(&mut self, path: &Path, stamp: Option<FileStamp>, result: Result<Thumb, String>) {
        let made = match result {
            Ok(thumb) => Made::Ready(Arc::new(thumb)),
            Err(message) => Made::Failed(message),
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

    /// Puts `paths` (in the given order) in front of everything already waiting. What is done already is not queued again.
    pub fn request(&mut self, paths: Vec<PathBuf>) {
        let wanted: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| self.done.peek(p).is_none())
            .collect();
        let mut queue: VecDeque<PathBuf> = wanted.iter().cloned().collect();
        queue.extend(self.queue.drain(..).filter(|p| !wanted.contains(p)));
        queue.truncate(QUEUE_LIMIT);
        self.queue = queue;
    }

    pub fn next_to_make(&mut self) -> Option<PathBuf> {
        self.queue.pop_front()
    }

    pub fn is_idle(&self) -> bool {
        self.queue.is_empty()
    }
}

/// The preview of an image: long edge `edge` (never enlarged beyond the image), aspect kept, drawn from the pyramid level nearest to
/// that size with the image's own stretch.
pub(crate) fn render(loaded: &Arc<Loaded>, edge: u32) -> Result<Thumb, SessionError> {
    let shown = Shown::derive(loaded, &ViewState::for_thumbnail(), None);
    let image = shown.image();
    let (w, h) = (image.width.max(1), image.height.max(1));
    let long = w.max(h);
    let edge = edge.max(1);
    let (out_w, out_h, scale) = if long <= edge as usize {
        (w as u32, h as u32, 1.0)
    } else {
        let scale = f64::from(edge) / long as f64;
        // The long side is exactly `edge`; the short one is rounded down so the last output pixel never reaches past the image.
        let short = |side: usize| ((side as f64 * scale).floor() as u32).max(1);
        if w >= h {
            (edge, short(h), scale)
        } else {
            (short(w), edge, scale)
        }
    };
    let rgba = shown.render(&ViewRequest {
        x0: 0.0,
        y0: 0.0,
        scale,
        out_w,
        out_h,
        channel: ChannelView::Rgb,
    })?;
    Ok(Thumb {
        width: out_w,
        height: out_h,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{TempDir, u16_fits};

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
        store.put(&p("a"), None, Err("Bad file.".into()));
        assert_eq!(
            store.status(&p("a")),
            ThumbStatus::Failed("Bad file.".into())
        );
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
}
