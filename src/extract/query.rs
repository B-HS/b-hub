use std::{fmt::Display, str::FromStr};

use serde::{Deserialize, Deserializer, de::Error};

/// Reads a parameter that may be left out. An empty one counts as missing.
pub fn optional<'de, T: FromStr<Err: Display>, D: Deserializer<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text.is_empty() {
        return Ok(None);
    }
    text.parse().map(Some).map_err(D::Error::custom)
}

/// Reads identifiers that are joined with commas.
pub fn comma_separated<'de, T: FromStr<Err: Display>, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    String::deserialize(deserializer)?
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(|id| id.parse().map_err(D::Error::custom))
        .collect()
}

/// Reads a field that may be missing, but refuses `null`.
pub fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use serde::de::{IntoDeserializer, value};

    use super::*;

    #[test]
    fn treats_empty_values_as_missing() {
        let read = |text: &str| optional::<u8, value::StrDeserializer<value::Error>>(text.into_deserializer());
        assert_eq!(read("").unwrap(), None);
        assert_eq!(read("7").unwrap(), Some(7));
        for text in [" ", "a", "256"] {
            assert!(read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn reads_lists_of_identifiers() {
        let read = |text: &str| comma_separated::<i64, value::StrDeserializer<value::Error>>(text.into_deserializer());
        assert_eq!(read("").unwrap(), [] as [i64; 0]);
        assert_eq!(read("3, 1,,3").unwrap(), [3, 1, 3]);
        for text in ["a", "1,b", "1.5", "9223372036854775808"] {
            assert!(read(text).is_err(), "{text}");
        }
    }
}
