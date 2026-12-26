//! A session cache of what a dialog's hosted sources answered, shared by the Clone and
//! New/Init dialogs: one entry per service, one read per service at a time, and a generation
//! that drops replies that raced a connect or disconnect.

use std::collections::HashMap;

/// What each hosting service last answered with, kept for the whole session in memory. A failed
/// read is never kept (the caller decides what `finish` allows it to keep), so Refresh can try
/// that service again.
pub(in crate::app) struct HostedCache<T> {
    entries: HashMap<String, T>,
    /// The reads in flight, by service, so one service never reads twice at once.
    in_flight: HashMap<String, u64>,
    /// Counts the cache generations, so a read that raced a connect or disconnect cannot refill
    /// the cache with what the accounts showed before.
    generation: u64,
}

impl<T> Default for HostedCache<T> {
    fn default() -> Self {
        HostedCache { entries: HashMap::new(), in_flight: HashMap::new(), generation: 0 }
    }
}

impl<T> HostedCache<T> {
    /// What the service last answered with, as it was kept.
    pub(in crate::app) fn get(&self, service: &str) -> Option<&T> {
        self.entries.get(service)
    }

    /// Keep what the service answered with.
    pub(in crate::app) fn insert(&mut self, service: &str, value: T) {
        self.entries.insert(service.to_owned(), value);
    }

    /// Forget the service's answer, so the next look reads it again.
    pub(in crate::app) fn remove(&mut self, service: &str) {
        self.entries.remove(service);
    }

    /// Whether a read for the service is running.
    pub(in crate::app) fn reading(&self, service: &str) -> bool {
        self.in_flight.contains_key(service)
    }

    /// Mark the service's read of `request` as running.
    pub(in crate::app) fn begin(&mut self, service: &str, request: u64) {
        self.in_flight.insert(service.to_owned(), request);
    }

    /// The service's read of `request` finished: release its place, and say whether its result
    /// still fits this cache (a connect or disconnect overtook it otherwise).
    pub(in crate::app) fn finish(&mut self, service: &str, generation: u64, request: u64) -> bool {
        if self.in_flight.get(service).is_some_and(|&in_flight| in_flight == request) {
            self.in_flight.remove(service);
        }
        self.generation == generation
    }

    /// Which generation of the accounts the cache is on.
    pub(in crate::app) fn generation(&self) -> u64 {
        self.generation
    }

    /// The accounts changed: what is cached is out of date, and reads in flight are of an older
    /// generation, so they cannot refill the cache.
    pub(in crate::app) fn hosting_changed(&mut self) {
        self.entries.clear();
        self.generation = self.generation.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_releases_its_place_and_stale_replies_are_dropped() {
        let mut cache: HostedCache<u32> = HostedCache::default();
        assert!(!cache.reading("github"));
        cache.begin("github", 7);
        assert!(cache.reading("github"));
        assert!(cache.finish("github", cache.generation(), 7), "the reply fits the generation");
        assert!(!cache.reading("github"), "the read released its place");
        // A read that raced a connect or disconnect is dropped without a place left behind.
        let generation = cache.generation();
        cache.begin("gitlab", 8);
        cache.hosting_changed();
        assert!(cache.get("github").is_none() && cache.get("gitlab").is_none(), "the accounts changed");
        assert!(!cache.finish("gitlab", generation, 8), "the stale reply is dropped");
        assert!(!cache.reading("gitlab"), "the stale read released its place");
        cache.finish("gitlab", cache.generation(), 8);
        cache.insert("gitlab", 3);
        assert_eq!(cache.get("gitlab"), Some(&3));
        cache.remove("gitlab");
        assert!(cache.get("gitlab").is_none(), "forgetting the service reads it again");
    }
}
