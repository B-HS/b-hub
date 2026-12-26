//! How numbers are written for a game that reads whole numbers as nothing else.

use serde::Serializer;

/// From here on, not every whole number has a number of its own.
const MAX_WHOLE: f64 = 9_007_199_254_740_992.0;

/// Writes a number without a point when it is whole, as JavaScript does. For use with `#[serde(serialize_with)]`.
#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde passes values like this")]
pub fn serialize_plain<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    #[allow(clippy::cast_possible_truncation, reason = "only whole numbers that fit are converted")]
    if value.fract() == 0.0 && value.abs() < MAX_WHOLE {
        serializer.serialize_i64(*value as i64)
    } else {
        serializer.serialize_f64(*value)
    }
}

#[cfg(test)]
mod tests {
    use serde::Serialize;

    use super::*;

    #[test]
    fn writes_whole_numbers_without_a_point() {
        #[derive(Serialize)]
        struct Points(#[serde(serialize_with = "serialize_plain")] f64);

        for (value, expected) in [
            (0.0, "0"),
            (-0.0, "0"),
            (5.0, "5"),
            (56.7, "56.7"),
            (-3.0, "-3"),
            (0.1 + 0.2, "0.30000000000000004"),
        ] {
            assert_eq!(serde_json::to_string(&Points(value)).unwrap(), expected);
        }
    }
}
