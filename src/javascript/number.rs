use serde::{Deserialize, Deserializer, de::Error};
use serde_json::Number;

/// Beyond this, not every integer has a number of its own.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
/// Numbers from here on are written with an exponent, and so are those with this many zeros after the point.
const MAX_PLAIN_DIGITS: i32 = 21;
const MAX_LEADING_ZEROS: i32 = 6;

/// Rounds like `Math.round`: what lies in the middle goes up, also below zero.
pub fn round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// Reads an integer like `Number.isSafeInteger`, for which `3.0` is one.
pub fn integer(number: &Number) -> Option<i64> {
    let is_safe = |integer: &i64| integer.unsigned_abs() <= MAX_SAFE_INTEGER;
    if let Some(integer) = number.as_i64() {
        return Some(integer).filter(is_safe);
    }
    let value = number.as_f64().filter(|value| value.fract() == 0.0)?;
    // Whole numbers have no point in this form.
    format!("{value:.0}").parse().ok().filter(is_safe)
}

/// Reads an integer that may be written with a point, as in `3.0`.
pub fn deserialize_integer<'de, D: Deserializer<'de>, T: TryFrom<i64>>(deserializer: D) -> Result<T, D::Error> {
    parse(&Number::deserialize(deserializer)?)
}

/// Like [`deserialize_integer`], for a field that may be `null`. One that may be missing also needs a default.
pub fn deserialize_optional_integer<'de, D: Deserializer<'de>, T: TryFrom<i64>>(deserializer: D) -> Result<Option<T>, D::Error> {
    Option::<Number>::deserialize(deserializer)?.as_ref().map(parse).transpose()
}

fn parse<T: TryFrom<i64>, E: Error>(number: &Number) -> Result<T, E> {
    integer(number)
        .and_then(|integer| T::try_from(integer).ok())
        .ok_or_else(|| E::custom("expected an integer in range"))
}

/// Writes a number like `String(value)`. The value has to be finite.
pub fn to_string(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let size = value.abs();
    let shortest = format!("{size:e}");
    let precision = shortest.split_once('e').map_or(0, |(mantissa, _)| mantissa.len().saturating_sub(2));
    // Of two texts that are as short and as close, JavaScript takes the one whose last digit is even, and so does this form.
    // Rounding can also lead to a text that stands for another number, next to a power of two.
    let closest = Some(format!("{size:.precision$e}")).filter(|text| text.parse() == Ok(size));
    let (mantissa, exponent) = closest
        .as_ref()
        .unwrap_or(&shortest)
        .split_once('e')
        .expect("this form has an exponent");
    let digits = mantissa.replace('.', "");
    let exponent: i32 = exponent.parse().expect("the exponent is an integer");
    let count = i32::try_from(digits.len()).expect("a number has few digits");
    // How many digits come before the point.
    let point = exponent + 1;
    let zeros = |count: i32| "0".repeat(usize::try_from(count).unwrap_or_default());
    let text = if point > MAX_PLAIN_DIGITS || point <= -MAX_LEADING_ZEROS {
        let sign = if exponent < 0 { '-' } else { '+' };
        let (first, rest) = digits.split_at(1);
        let separator = if rest.is_empty() { "" } else { "." };
        format!("{first}{separator}{rest}e{sign}{}", exponent.abs())
    } else if point <= 0 {
        format!("0.{}{digits}", zeros(-point))
    } else if point >= count {
        format!("{digits}{}", zeros(point - count))
    } else {
        let (whole, fraction) = digits.split_at(usize::try_from(point).unwrap_or_default());
        format!("{whole}.{fraction}")
    };
    if value < 0.0 { format!("-{text}") } else { text }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::golden;

    #[derive(Deserialize)]
    struct Stay {
        #[serde(deserialize_with = "deserialize_integer")]
        nights: u8,
        #[serde(default, deserialize_with = "deserialize_optional_integer")]
        minutes: Option<i32>,
    }

    #[test]
    fn rounds_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/shared/round.json")) {
            assert_eq!(input.as_f64().map(round), output.as_f64(), "{input}");
        }
    }

    #[test]
    fn reads_integers_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/shared/integer.json")) {
            let number: Number = serde_json::from_str(input.as_str().unwrap()).unwrap();
            assert_eq!(json!(integer(&number)), output, "{input}");
        }
    }

    #[test]
    fn reads_fields_that_hold_integers() {
        let read = |value: Value| serde_json::from_value::<Stay>(value).map(|stay| (stay.nights, stay.minutes)).ok();
        assert_eq!(read(json!({ "nights": 3.0, "minutes": -5.0 })), Some((3, Some(-5))));
        assert_eq!(read(json!({ "nights": 3, "minutes": null })), Some((3, None)));
        assert_eq!(read(json!({ "nights": 3 })), Some((3, None)));
        for refused in [
            json!({ "nights": 3.5 }),
            json!({ "nights": 256.0 }),
            json!({ "nights": -1 }),
            json!({ "nights": "3" }),
        ] {
            assert_eq!(read(refused), None);
        }
    }
}
