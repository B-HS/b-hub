//! How far a player has come in the difficulty table that comes with the server. The AI looks at no other table.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::{
    javascript::number::round,
    rbms::{
        Rbms,
        analysis::{constants::RATIO_DECIMALS, record::Record},
        browse::FIRST_CLEAR,
        error::Result,
        number::serialize_plain,
        score::play::Lamp,
        table::{Table, TableRecords},
    },
};

/// A level counts as cleared when at least this share of its charts is.
const FRONTIER_CLEAR_RATE: f64 = 0.5;

/// A level as the features tell the AI and the pages about it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LevelProgress {
    pub key: String,
    pub level: String,
    pub charts: u32,
    pub played: u32,
    pub cleared: u32,
    pub hard_or_better: u32,
    #[serde(serialize_with = "serialize_plain")]
    pub clear_rate: f64,
}

/// The levels that have charts, in the order of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelSummary {
    pub levels: Vec<LevelProgress>,
    /// The place of the level to challenge next.
    pub frontier: Option<usize>,
}

/// The share that every tag has in the notes of a chart.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartTags {
    pub shares: Record<String, f64>,
    /// Whether the chart was looked at by an older version of the analysis.
    pub is_stale: bool,
}

#[derive(Default)]
struct Counts {
    charts: u32,
    played: u32,
    cleared: u32,
    hard_or_better: u32,
}

impl Counts {
    fn add(&mut self, lamp: Lamp) {
        self.charts += 1;
        self.played += u32::from(lamp > Lamp::NoPlay);
        self.cleared += u32::from(lamp >= FIRST_CLEAR);
        self.hard_or_better += u32::from(lamp >= Lamp::Hard);
    }

    fn clear_rate(&self) -> f64 {
        let scale = 10_f64.powi(RATIO_DECIMALS);
        round(f64::from(self.cleared) / f64::from(self.charts) * scale) / scale
    }
}

impl LevelSummary {
    /// Counts every chart once, in the level that it is listed in first.
    pub(super) fn of(table: &Table, records: &TableRecords) -> Self {
        let mut counted: HashSet<&str> = HashSet::new();
        let mut counts: HashMap<&str, Counts> = HashMap::new();
        for entry in &table.entries {
            if !counted.insert(&entry.md5) {
                continue;
            }
            let record = records.records.get(&entry.md5);
            let lamp = record.and_then(|record| record.clear.parse().ok()).unwrap_or(Lamp::NoPlay);
            counts.entry(&entry.level).or_default().add(lamp);
        }
        let levels = table.levels.iter().filter_map(|level| {
            let counts = counts.get(level.as_str())?;
            Some(LevelProgress {
                key: format!("level.{level}"),
                level: level.clone(),
                charts: counts.charts,
                played: counts.played,
                cleared: counts.cleared,
                hard_or_better: counts.hard_or_better,
                clear_rate: counts.clear_rate(),
            })
        });
        let levels: Vec<_> = levels.collect();
        Self {
            frontier: find_frontier(&levels),
            levels,
        }
    }
}

/// The level after the highest one that counts as cleared. Lower levels that nobody bothered to play change nothing.
fn find_frontier(levels: &[LevelProgress]) -> Option<usize> {
    let last = levels.len().checked_sub(1)?;
    let cleared = levels.iter().rposition(|level| level.clear_rate >= FRONTIER_CLEAR_RATE);
    Some(cleared.map_or(0, |cleared| (cleared + 1).min(last)))
}

impl Rbms {
    pub async fn level_summary(&self, account_id: &str) -> Result<LevelSummary> {
        let table = self.bundled_table()?;
        let records = self.table_records(&table, account_id).await?;
        Ok(LevelSummary::of(&table, &records))
    }

    /// The tags of the charts that somebody has uploaded the pattern of, by their MD5.
    pub async fn chart_tags(&self, md5s: &[&str]) -> Result<HashMap<String, ChartTags>> {
        let features = self.chart_features(md5s).await?.into_iter();
        let tags = features.map(|(md5, features)| {
            let tags = ChartTags {
                shares: features.tag_shares(),
                is_stale: features.is_stale,
            };
            (md5, tags)
        });
        Ok(tags.collect())
    }

    /// The symbol of the table and the level that a chart has there, such as `★12`.
    pub fn level_label(&self, md5: &str) -> Result<Option<String>> {
        let table = self.bundled_table()?;
        let entry = table.entries.iter().find(|entry| entry.md5 == md5);
        Ok(entry.map(|entry| format!("{}{}", table.symbol, entry.level)))
    }
}
