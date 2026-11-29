//! A small least-recently-used map. Lookups touch the entry; eviction scans (the maps here hold a few hundred entries at most).

use std::collections::HashMap;
use std::hash::Hash;

pub struct Lru<K, V> {
    map: HashMap<K, (V, u64)>,
    tick: u64,
}

impl<K: Eq + Hash + Clone, V> Lru<K, V> {
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
            tick: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    fn next_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// The value, marked as most recently used.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let tick = self.next_tick();
        self.map.get_mut(key).map(|(value, used)| {
            *used = tick;
            &*value
        })
    }

    /// The value without changing the order.
    pub fn peek(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|(value, _)| value)
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let tick = self.next_tick();
        self.map.insert(key, (value, tick)).map(|(old, _)| old)
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        self.map.remove(key).map(|(value, _)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.map.iter().map(|(key, (value, _))| (key, value))
    }

    /// Marks an existing entry as most recently used.
    pub fn touch(&mut self, key: &K) {
        let tick = self.next_tick();
        if let Some((_, used)) = self.map.get_mut(key) {
            *used = tick;
        }
    }

    /// The least recently used key that `eligible` accepts.
    pub fn oldest_where(&self, mut eligible: impl FnMut(&K, &V) -> bool) -> Option<K> {
        self.map
            .iter()
            .filter(|(key, (value, _))| eligible(key, value))
            .min_by_key(|(_, (_, used))| *used)
            .map(|(key, _)| key.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_untouched_entry_goes_first() {
        let mut lru = Lru::new();
        lru.insert("a", 1);
        lru.insert("b", 2);
        lru.insert("c", 3);
        lru.get(&"a");
        assert_eq!(lru.oldest_where(|_, _| true), Some("b"));
        assert_eq!(lru.oldest_where(|k, _| *k != "b"), Some("c"));
    }

    #[test]
    fn peek_does_not_change_the_order() {
        let mut lru = Lru::new();
        lru.insert("a", 1);
        lru.insert("b", 2);
        assert_eq!(lru.peek(&"a"), Some(&1));
        assert_eq!(lru.oldest_where(|_, _| true), Some("a"));
    }
}
