//! The charts that an administrator has excluded, as a table, so that players can see which of theirs these are.

use std::{cmp::Ordering, collections::HashSet};

use icu_collator::{Collator, CollatorBorrowed, options::CollatorOptions, preferences::CollationNumericOrdering};
use serde::{Deserialize, Serialize};
use sqlx::{MySqlPool, query_as};

use super::{Table, TableEntry, all_levels, sha256};
use crate::time::Timestamp;

const ID: &str = "blocked";
const NAME: &str = "R-BMS Blocked Charts";
/// The charts of this level get a folder of their own in front of the others.
const SP12: &str = include_str!("../../../assets/rbms/tables/blocked-sp12.json");

/// What changes whenever a chart is added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockedVersion {
    pub charts: i64,
    pub last_added_at: Option<Timestamp>,
}

#[derive(Debug)]
pub struct BlockedChart {
    pub md5: String,
    pub source_id: String,
    pub source_label: String,
    pub path: String,
}

#[derive(Deserialize)]
struct ExtraLevel {
    label: String,
    charts: Vec<ExtraChart>,
}

#[derive(Deserialize)]
struct ExtraChart {
    md5: String,
    title: String,
}

/// An entry with everything that other tables have, in this order.
#[derive(Serialize)]
struct StandardEntry<'a> {
    md5: &'a str,
    level: &'a str,
    title: &'a str,
    artist: &'static str,
    url: &'static str,
    url_diff: &'static str,
    name_diff: &'static str,
    comment: &'static str,
    lr2_bmsid: &'static str,
}

pub async fn version(database: &MySqlPool) -> sqlx::Result<BlockedVersion> {
    query_as!(
        BlockedVersion,
        r#"SELECT COUNT(*) AS charts, MAX(created_at) AS "last_added_at: Timestamp" FROM rbms_chart_blocklist"#
    )
    .fetch_one(database)
    .await
}

pub async fn list(database: &MySqlPool) -> sqlx::Result<Vec<BlockedChart>> {
    query_as!(BlockedChart, "SELECT md5, source_id, source_label, path FROM rbms_chart_blocklist")
        .fetch_all(database)
        .await
}

/// Makes a table with a level for each source, or none if there are no charts.
pub fn table_of(mut charts: Vec<BlockedChart>, version: BlockedVersion) -> Option<Table> {
    if charts.is_empty() {
        return None;
    }
    let collator = collator();
    charts.sort_by(|left, right| compare(&collator, left, right));
    let listed: HashSet<&str> = charts.iter().map(|chart| chart.md5.as_str()).collect();
    let extra: ExtraLevel = serde_json::from_str(SP12).expect("the charts are valid");
    let entry = |md5: String, level: &str, title: &str| TableEntry {
        md5,
        level: level.to_owned(),
        title: title.to_owned(),
        ..TableEntry::default()
    };
    let extra_charts = extra.charts.into_iter().filter(|chart| listed.contains(chart.md5.as_str()));
    let mut entries: Vec<_> = extra_charts.map(|chart| entry(chart.md5, &extra.label, &chart.title)).collect();
    let by_source = charts.iter();
    entries.extend(by_source.map(|chart| entry(chart.md5.clone(), &chart.source_label, title_of(&chart.path))));

    let standard: Vec<_> = entries.iter().map(StandardEntry::from).collect();
    let data = serde_json::to_string(&standard).expect("texts can be written");
    let levels = all_levels(&[], &entries);
    let last_added_at = version.last_added_at.or_else(|| Timestamp::from_millis(0))?;
    Some(Table {
        id: ID.to_owned(),
        name: NAME.to_owned(),
        symbol: String::new(),
        levels: levels.clone(),
        entries,
        level_order: levels,
        last_update: last_added_at.utc().date_naive().to_string(),
        course: None,
        data_sha256: sha256(data.as_bytes()),
        data: data.into(),
        origin: None,
    })
}

/// Compares texts like `localeCompare` in JavaScript does for English, with numbers as numbers.
fn collator() -> CollatorBorrowed<'static> {
    let mut preferences = icu_collator::CollatorPreferences::default();
    preferences.numeric_ordering = Some(CollationNumericOrdering::True);
    Collator::try_new(preferences, CollatorOptions::default()).expect("the order comes with the program")
}

fn compare(collator: &CollatorBorrowed<'_>, left: &BlockedChart, right: &BlockedChart) -> Ordering {
    let sources = collator.compare(&left.source_id, &right.source_id);
    sources.then_with(|| collator.compare(&left.path, &right.path))
}

/// Only the path of these charts is known. The name of the file says what they are.
fn title_of(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((title, extension)) if !extension.is_empty() => title,
        _ => name,
    }
}

impl<'a> From<&'a TableEntry> for StandardEntry<'a> {
    fn from(entry: &'a TableEntry) -> Self {
        Self {
            md5: &entry.md5,
            level: &entry.level,
            title: &entry.title,
            artist: "",
            url: "",
            url_diff: "",
            name_diff: "",
            comment: "",
            lr2_bmsid: "",
        }
    }
}
