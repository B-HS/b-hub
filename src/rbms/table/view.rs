//! What the pages and other games see of a table.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
};

use axum::body::Bytes;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::query;

use super::{Table, TableEntry};
use crate::{
    javascript::json::to_string,
    rbms::{Rbms, error::Result, rating::lamp_name},
};

/// How much of the hash of its data names the version of a table.
const ETAG_LENGTH: usize = 32;

#[derive(Debug, Serialize)]
pub struct TableSummary {
    id: String,
    name: String,
    symbol: String,
    entry_count: usize,
    level_count: usize,
    last_update: String,
    levels: Vec<LevelCount>,
    standard_paths: StandardPaths,
    /// Missing for the tables of this server.
    source: Option<TableSource>,
}

#[derive(Debug, Serialize)]
struct LevelCount {
    level: String,
    count: usize,
}

/// Where other games find a table.
#[derive(Debug, Serialize)]
struct StandardPaths {
    page: String,
    header: String,
    data: String,
}

#[derive(Debug, Serialize)]
struct TableSource {
    name: &'static str,
    maker: &'static str,
    page_url: &'static str,
    fetched_at: i64,
    checked_at: i64,
    data_sha256: String,
}

#[derive(Debug, Serialize)]
pub struct TableDetail<'a> {
    table: TableSummary,
    levels: Vec<Level<'a>>,
}

#[derive(Debug, Serialize)]
struct Level<'a> {
    level: &'a str,
    entries: Vec<EntryView<'a>>,
}

#[derive(Debug, Serialize)]
struct EntryView<'a> {
    md5: &'a str,
    level: &'a str,
    title: &'a str,
    artist: &'a str,
    url: &'a str,
    url_diff: &'a str,
    name_diff: &'a str,
}

/// The best results of a player on the charts of a table.
#[derive(Debug, Serialize)]
pub struct TableRecords {
    pub table_id: String,
    /// By the MD5 of the chart.
    pub records: BTreeMap<String, TableRecord>,
}

#[derive(Debug, Serialize)]
pub struct TableRecord {
    pub clear: &'static str,
    pub assist_grade: i8,
    pub ex_score: i32,
    pub minbp: i32,
    pub max_combo: i32,
    pub total_notes: i32,
    pub played_at: i64,
    pub scratch_auto: bool,
}

impl StandardPaths {
    fn of(id: &str) -> Self {
        Self {
            page: format!("/tables/{id}"),
            header: format!("/tables/{id}/header.json"),
            data: format!("/tables/{id}/data.json"),
        }
    }
}

impl Table {
    pub fn summary(&self) -> TableSummary {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for entry in &self.entries {
            *counts.entry(&entry.level).or_default() += 1;
        }
        let levels = self.levels.iter().filter_map(|level| {
            let count = *counts.get(level.as_str())?;
            Some(LevelCount {
                level: level.clone(),
                count,
            })
        });
        let levels: Vec<_> = levels.collect();
        TableSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            symbol: self.symbol.clone(),
            entry_count: self.entries.len(),
            level_count: levels.len(),
            last_update: self.last_update.clone(),
            levels,
            standard_paths: StandardPaths::of(&self.id),
            source: self.origin.map(|origin| TableSource {
                name: origin.source.source_name,
                maker: origin.source.maker,
                page_url: origin.source.page_url,
                fetched_at: origin.fetched_at,
                checked_at: origin.checked_at,
                data_sha256: self.data_sha256.clone(),
            }),
        }
    }

    /// The entries of each level that has some.
    pub fn detail(&self) -> TableDetail<'_> {
        let mut entries: HashMap<&str, Vec<&TableEntry>> = HashMap::new();
        for entry in &self.entries {
            entries.entry(&entry.level).or_default().push(entry);
        }
        let levels = self.levels.iter().filter_map(|level| {
            let entries = entries.get(level.as_str())?.iter().copied().map(EntryView::from).collect();
            Some(Level { level, entries })
        });
        TableDetail {
            table: self.summary(),
            levels: levels.collect(),
        }
    }

    /// The header in the form that other games read, for a server at this address.
    pub fn standard_header(&self, server: &str) -> String {
        let mut header = json!({
            "name": self.name,
            "symbol": self.symbol,
            "data_url": format!("{server}{}", StandardPaths::of(&self.id).data),
            "level_order": self.level_order,
            "last_update": self.last_update,
        });
        if let (Value::Object(fields), Some(course)) = (&mut header, &self.course) {
            fields.insert("course".to_owned(), course.clone());
        }
        to_string(&header)
    }

    pub fn standard_data(&self) -> Bytes {
        self.data.clone()
    }

    pub fn etag(&self) -> String {
        format!("\"{}\"", self.data_sha256.get(..ETAG_LENGTH).unwrap_or(&self.data_sha256))
    }
}

impl<'a> From<&'a TableEntry> for EntryView<'a> {
    fn from(entry: &'a TableEntry) -> Self {
        Self {
            md5: &entry.md5,
            level: &entry.level,
            title: &entry.title,
            artist: &entry.artist,
            url: &entry.url,
            url_diff: &entry.url_diff,
            name_diff: &entry.name_diff,
        }
    }
}

impl Rbms {
    /// The best results of an account on the charts of a table. Of the two on a chart, with and without an automatic turntable, only
    /// the better one counts, and the one without if they are the same.
    pub async fn table_records(&self, table: &Table, account_id: &str) -> Result<TableRecords> {
        let bests = query!(
            r#"SELECT chart.md5 AS "md5!", best.clear, best.assist_grade, best.ex_score, best.minbp, best.max_combo,
                      best.scratch_auto AS "scratch_auto: bool", score.notes, score.played_at
               FROM rbms_chart_best best
               JOIN rbms_chart chart ON chart.sha256 = best.chart_sha256
               JOIN rbms_score score ON score.id = best.score_id
               WHERE best.account_id = ? AND chart.md5 IS NOT NULL"#,
            account_id
        );
        let mut bests = bests.fetch_all(&self.services.database).await?;
        // The last one of each chart stays.
        bests.sort_by_key(|best| {
            let is_normal = !best.scratch_auto;
            (best.clear, best.assist_grade, best.ex_score, Reverse(best.minbp), is_normal)
        });
        let charts: HashSet<&str> = table.entries.iter().map(|entry| entry.md5.as_str()).collect();
        let bests = bests.into_iter().filter(|best| charts.contains(best.md5.as_str()));
        let records = bests.map(|best| {
            let record = TableRecord {
                clear: lamp_name(best.clear),
                assist_grade: best.assist_grade,
                ex_score: best.ex_score,
                minbp: best.minbp,
                max_combo: best.max_combo,
                total_notes: best.notes,
                played_at: best.played_at,
                scratch_auto: best.scratch_auto,
            };
            (best.md5, record)
        });
        Ok(TableRecords {
            table_id: table.id.clone(),
            records: records.collect(),
        })
    }
}
