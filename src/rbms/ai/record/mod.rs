//! Features that read the scores of a player: recommendations, practice folders, goals, the summary of a week, and questions about the
//! records. The AI looks at no other difficulty table than the one that comes with the server.

pub mod goal;
pub mod practice_folder;
mod progress;
pub mod recommend;
pub mod record_query;
pub mod weekly;

use std::{
    cmp::Ordering,
    sync::{Arc, LazyLock},
};

use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences, options::CollatorOptions};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    extract::Reason,
    javascript::{number::round, text::trim},
    rbms::{
        Rbms,
        chart::ChartHashes,
        error::{Code, Result},
        folder::input::plain_hash,
        table::Table,
    },
};

/// Goes up when the numbers in the digest of one of these features mean something else.
const ANALYSIS_VERSION: i32 = 1;
const MAX_OUTPUT_TOKENS: u32 = 8000;
/// Longer sentences of a model are cut, and longer reasons are left out.
const MAX_SUMMARY_LENGTH: usize = 500;
const MAX_REASON_LENGTH: usize = 300;
const MAX_TABLE_ID_LENGTH: usize = 64;
const DAY_MS: i64 = 86_400_000;
const PERCENT: f64 = 100.0;
const PERCENT_DECIMALS: i32 = 2;

/// Why no model is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub need: &'static str,
}

impl Notice {
    const fn of(need: &'static str) -> Self {
        Self { need }
    }
}

/// Reads a value that may be missing, but not `null`.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// Reads a text without the white space around it.
fn line<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    String::deserialize(deserializer).map(|text| trim(&text).to_owned())
}

fn hash<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    String::deserialize(deserializer).map(|hash| plain_hash(&hash))
}

/// Counts characters, which the rules of the original do too. `javascript::text::length` counts more for some of them.
fn count_characters(text: &str) -> usize {
    text.chars().count()
}

fn require(is_valid: bool) -> garde::Result {
    if is_valid { Ok(()) } else { Err(Reason::InvalidFormat.into()) }
}

/// Accepts what can be the id of a table, whether there is one or not.
fn check_table_id(id: &str, (): &()) -> garde::Result {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let is_valid = id.bytes().all(|byte| is_plain(byte) || byte == b'-') && id.bytes().next().is_some_and(is_plain);
    require(is_valid && id.len() <= MAX_TABLE_ID_LENGTH)
}

fn check_md5(md5: &str, (): &()) -> garde::Result {
    require(ChartHashes::of(md5).md5.is_some())
}

/// Compares texts like `localeCompare` in JavaScript does for English.
fn compare_texts(left: &str, right: &str) -> Ordering {
    static COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
        Collator::try_new(CollatorPreferences::default(), CollatorOptions::default()).expect("the order comes with the program")
    });
    COLLATOR.compare(left, right)
}

fn compare_numbers(left: f64, right: f64) -> Ordering {
    left.partial_cmp(&right).unwrap_or(Ordering::Equal)
}

fn round_to(value: f64, decimals: i32) -> f64 {
    let scale = 10_f64.powi(decimals);
    round(value * scale) / scale
}

#[expect(clippy::cast_precision_loss, reason = "the original has no other numbers than these")]
fn float(value: i64) -> f64 {
    value as f64
}

impl Rbms {
    /// The table that the AI looks at, as long as nobody asks for another one.
    fn table_for_ai(&self, id: Option<&str>) -> Result<Arc<Table>> {
        let table = self.bundled_table()?;
        if id.is_some_and(|id| id != table.id) {
            return Err(Code::IrTableNotFound.into());
        }
        Ok(table)
    }
}

#[cfg(test)]
mod tests;
