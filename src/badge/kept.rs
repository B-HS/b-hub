use std::{
    hash::Hash,
    time::{Duration, Instant},
};

use moka::{Expiry, future::Cache};

const LIFETIME: Duration = Duration::from_hours(24);
/// How long something that went wrong is used before it is tried again.
pub const FAILURE_LIFETIME: Duration = Duration::from_mins(5);
/// What the cache itself needs for an entry, roughly.
const ENTRY_BYTES: usize = 512;

/// Something that was drawn or downloaded, or what is used in its place.
#[derive(Clone, Debug)]
pub struct Kept<T> {
    pub content: T,
    /// How much memory it takes, together with its key.
    pub size: usize,
    /// Whether it is what was asked for.
    pub is_complete: bool,
}

struct Lifetime;

impl<K, T> Expiry<K, Kept<T>> for Lifetime {
    fn expire_after_create(&self, _: &K, kept: &Kept<T>, _: Instant) -> Option<Duration> {
        Some(if kept.is_complete { LIFETIME } else { FAILURE_LIFETIME })
    }
}

/// Creates a cache that is limited by the memory it takes.
pub fn cache<K, T>(max_bytes: u64) -> Cache<K, Kept<T>>
where
    K: Hash + Eq + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
{
    Cache::builder()
        .max_capacity(max_bytes)
        .weigher(|_, kept: &Kept<T>| u32::try_from(kept.size + ENTRY_BYTES).unwrap_or(u32::MAX))
        .expire_after(Lifetime)
        .build()
}

/// Finds something in a cache, or loads it once for everyone who asks meanwhile.
pub async fn find_or_load<K, T>(cache: &Cache<K, Kept<T>>, key: K, load: impl Future<Output = Kept<T>>) -> Kept<T>
where
    K: Hash + Eq + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
{
    let entry = cache.entry(key).or_insert_with(Box::pin(load)).await;
    if entry.is_fresh() {
        // What had to make room would otherwise stay in memory until the cache is asked for something else.
        cache.run_pending_tasks().await;
    }
    entry.into_value()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(size: usize, is_complete: bool) -> Kept<()> {
        Kept {
            content: (),
            size,
            is_complete,
        }
    }

    #[test]
    fn forgets_failures_sooner() {
        let lifetime = |is_complete| Lifetime.expire_after_create(&(), &kept(1, is_complete), Instant::now());
        assert_eq!(lifetime(true), Some(LIFETIME));
        assert_eq!(lifetime(false), Some(FAILURE_LIFETIME));
    }

    #[tokio::test]
    async fn lets_go_of_what_has_no_room() {
        let cache = cache(100_000);
        for key in 0..100 {
            find_or_load(&cache, key, async { kept(9_000, true) }).await;
            assert!(cache.iter().count() <= 10, "{key}");
        }
    }

    #[tokio::test]
    async fn stays_within_its_memory() {
        let cache = cache(100_000);
        for key in 0..100 {
            cache.insert(key, kept(9_000, true)).await;
        }
        cache.insert(100, kept(200_000, true)).await;
        cache.run_pending_tasks().await;
        assert!((1..=100_000).contains(&cache.weighted_size()));
        assert!(!cache.contains_key(&100));
    }
}
