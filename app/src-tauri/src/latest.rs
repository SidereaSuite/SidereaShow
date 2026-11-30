//! "Only the newest request counts", per kind of request (render, open or select).
//!
//! The window numbers its requests with an `epoch` (handed out by `register_page`, a counter that only goes up, so a reload always starts a newer one) and an `id` that counts up
//! within it. A request is superseded when a newer one of the same epoch, or any request of a later epoch, has been registered.
//! Without the epoch a reloaded page, whose counter starts at zero again, would be refused for good.

use std::sync::{Mutex, PoisonError};

#[derive(Default)]
pub struct Latest(Mutex<(u64, u64)>);

impl Latest {
    fn newest(&self) -> (u64, u64) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that a request exists. An older epoch or a lower id changes nothing.
    pub fn register(&self, epoch: u64, id: u64) {
        let mut newest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if (epoch, id) > *newest {
            *newest = (epoch, id);
        }
    }

    /// True when a newer request has been registered since this one.
    pub fn is_superseded(&self, epoch: u64, id: u64) -> bool {
        self.newest() > (epoch, id)
    }
}

#[cfg(test)]
mod tests {
    use super::Latest;

    #[test]
    fn the_newest_id_of_an_epoch_supersedes_older_ones() {
        let latest = Latest::default();
        latest.register(1, 5);
        latest.register(1, 7);
        assert!(latest.is_superseded(1, 5));
        assert!(latest.is_superseded(1, 6));
    }

    #[test]
    fn the_newest_request_itself_and_a_newer_one_are_not_superseded() {
        let latest = Latest::default();
        latest.register(1, 7);
        assert!(!latest.is_superseded(1, 7));
        assert!(!latest.is_superseded(1, 8));
    }

    #[test]
    fn registering_an_older_id_does_not_lower_the_newest() {
        let latest = Latest::default();
        latest.register(1, 9);
        latest.register(1, 3);
        assert!(latest.is_superseded(1, 8));
        assert!(!latest.is_superseded(1, 9));
    }

    #[test]
    fn a_reloaded_page_starts_a_new_epoch_and_its_low_ids_are_rendered() {
        let latest = Latest::default();
        latest.register(1_000, 500);
        // The page reloaded: new epoch, counter back at 1.
        latest.register(2_000, 1);
        assert!(!latest.is_superseded(2_000, 1));
        // Requests of the old page that are still in flight are dropped.
        assert!(latest.is_superseded(1_000, 500));
        assert!(latest.is_superseded(1_000, 9_999));
    }
}
