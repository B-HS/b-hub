use std::{fmt::Display, str::FromStr};

use serde::{Deserialize, Deserializer, de::Error};

/// Reads identifiers that are joined with commas.
pub fn comma_separated<'de, T: FromStr<Err: Display>, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    String::deserialize(deserializer)?
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(|id| id.parse().map_err(D::Error::custom))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde::de::{IntoDeserializer, value};

    use super::*;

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
