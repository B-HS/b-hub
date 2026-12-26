use std::cmp::Ordering;

use serde::{Deserialize, Deserializer};

use super::constants::RATIO_DECIMALS;
use crate::javascript::number::{deserialize_integer, round};

#[derive(Deserialize)]
struct Integer<T: TryFrom<i64>>(#[serde(deserialize_with = "deserialize_integer")] T);

/// Like [`deserialize_integer`], for a list.
pub fn deserialize_integers<'de, D: Deserializer<'de>, T: TryFrom<i64>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    let integers = Vec::<Integer<T>>::deserialize(deserializer)?;
    Ok(integers.into_iter().map(|Integer(integer)| integer).collect())
}

#[expect(clippy::cast_precision_loss, reason = "the original has no other numbers than these")]
pub fn float(value: i64) -> f64 {
    value as f64
}

/// Takes a number without a fraction. What does not fit becomes the nearest number that does.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the fraction is gone, and a number that is too large stays the largest"
)]
pub fn whole(value: f64) -> i64 {
    value as i64
}

pub fn count(length: usize) -> i64 {
    i64::try_from(length).unwrap_or(i64::MAX)
}

/// The place in a list. What lies before the list becomes its start.
pub fn index(value: i64) -> usize {
    usize::try_from(value.max(0)).unwrap_or(usize::MAX)
}

pub fn round_to_decimals(value: f64, decimals: i32) -> f64 {
    let scale = 10_f64.powi(decimals);
    round(value * scale) / scale
}

/// Rounds a share or an average to the places that are stored.
pub fn round_ratio(value: f64) -> f64 {
    round_to_decimals(value, RATIO_DECIMALS)
}

#[expect(clippy::float_cmp, reason = "the original compares these exactly")]
pub fn is_same(left: f64, right: f64) -> bool {
    left == right
}

pub fn ascending(left: &f64, right: &f64) -> Ordering {
    left.partial_cmp(right).unwrap_or(Ordering::Equal)
}

/// Adds in the order of the list, which decides the last digits.
pub fn sum(values: impl IntoIterator<Item = f64>) -> f64 {
    values.into_iter().fold(0.0, |total, value| total + value)
}

/// The value that at least so many percent of the ascending values do not exceed.
pub fn nearest_rank(sorted: &[f64], percentile: f64) -> f64 {
    let rank = whole((percentile / 100.0 * float(count(sorted.len()))).ceil());
    sorted.get(index(rank - 1)).copied().unwrap_or_default()
}
