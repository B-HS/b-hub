use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Deserializer, de::IntoDeserializer};

use crate::javascript::text::{WHITESPACE, is_whitespace, trim};

static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[{WHITESPACE}]+")).expect("the pattern is valid"));

/// Reads a text without the white space around it, which does not count towards its length either.
pub fn deserialize_trimmed<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    Ok(trim(&text).to_owned())
}

/// Reads one of the names of an enum. Without this, an object with the name as its only key would be taken for it too.
pub fn deserialize_name<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(deserializer)?.into_deserializer())
}

/// Like [`deserialize_name`], for a field that may be `null`. One that may be missing also needs a default.
pub fn deserialize_optional_name<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    let name = Option::<String>::deserialize(deserializer)?;
    name.map(|name| T::deserialize(name.into_deserializer())).transpose()
}

/// Puts the beginning of a text into a single line.
pub fn excerpt(text: &str, max_length: usize) -> String {
    let line = SPACES.replace_all(text, " ");
    let beginning: String = trim(&line).chars().take(max_length).collect();
    beginning.trim_end_matches(is_whitespace).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    const MAX_LENGTH: usize = 80;

    #[test]
    fn cuts_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/iidx/comment-excerpt.json")) {
            assert_eq!(output, excerpt(input.as_str().unwrap(), MAX_LENGTH), "{input}");
        }
    }
}
