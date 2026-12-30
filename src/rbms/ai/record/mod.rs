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
use serde::{Deserialize, Deserializer};

use crate::{
    extract::Reason,
    rbms::{
        Rbms,
        chart::ChartHashes,
        check::is_table_id,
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
const DAY_MS: i64 = 86_400_000;
const PERCENT: f64 = 100.0;
const PERCENT_DECIMALS: i32 = 2;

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
    require(is_table_id(id))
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
