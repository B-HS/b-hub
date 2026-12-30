use std::sync::LazyLock;

use regex::Regex;

static INSTANT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T(?:[01][0-9]|2[0-3]):[0-5][0-9]:[0-5][0-9](?:\.[0-9]+)?Z$").expect("the pattern is valid")
});

/// Whether a text is written like an instant in UTC. The original servers take no other notation, not even another offset. The day may
/// still not exist.
pub fn is_utc_instant(text: &str) -> bool {
    INSTANT.is_match(text)
}
