use std::time::Duration;

use moka::sync::Cache;

const CAPACITY: u64 = 100_000;
/// Visitors who come back to a page within this time are not counted again.
const LIFETIME: Duration = Duration::from_mins(30);

/// Remembers who has just been to which page, so that reloading it does not count as another visit.
#[derive(Clone)]
pub struct Visits(Cache<(String, String), ()>);

impl Default for Visits {
    fn default() -> Self {
        Self(Cache::builder().max_capacity(CAPACITY).time_to_live(LIFETIME).build())
    }
}

impl Visits {
    /// Whether this visit counts.
    pub fn is_new(&self, page: &impl ToString, visitor: &str) -> bool {
        self.0.entry((page.to_string(), visitor.to_owned())).or_insert(()).is_fresh()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_everybody_once_for_every_page() {
        let visits = Visits::default();
        assert!(visits.is_new(&1, "203.0.113.1"));
        assert!(!visits.is_new(&1, "203.0.113.1"));
        assert!(visits.is_new(&2, "203.0.113.1"));
        assert!(visits.is_new(&1, "203.0.113.2"));
    }
}
