//! Charts with everything that is known about them, and where they are listed.

use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};
use sqlx::{FromRow, MySql, QueryBuilder};
use strum::EnumString;

use super::first_page;
use crate::{
    javascript::json,
    like::containing,
    rbms::{
        Paged, Rbms,
        chart::ChartHashes,
        course::play::by_name,
        error::{Code, Result},
        number::serialize_plain,
        score::{
            input::{RankingQuery, check_length, offset},
            record::ScoreRecord,
            value::{deserialize_optional_text_integer, deserialize_text_flag, deserialize_text_integer},
        },
        table::Table,
    },
};

const DEFAULT_LIMIT: u32 = 50;
const MAX_QUERY_LENGTH: usize = 255;
const MAX_MODE_LENGTH: usize = 16;
/// How many results the page of a chart shows.
const RANKING_LIMIT: u32 = 50;

const SELECT_CHART: &str = "SELECT COALESCE(md5, '') AS md5, sha256, title, subtitle, genre, artist, subartist, level, total, mode, lntype,
        judge, minbpm, maxbpm, notes, has_ln, has_cn, has_hcn, has_mine, has_random, has_stop, url, appendurl,
        COALESCE(extra, JSON_OBJECT()) AS extra
     FROM rbms_chart WHERE TRUE";

#[derive(Clone, Copy, Debug, Default, EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum ChartSort {
    #[default]
    Title,
    Level,
    Notes,
    Recent,
}

/// Which charts to list.
#[derive(Debug, Deserialize, Validate)]
pub struct SearchQuery {
    #[garde(custom(check_query))]
    q: Option<String>,
    #[garde(custom(check_mode))]
    mode: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_text_integer")]
    #[garde(inner(range(min = 0)))]
    level: Option<i64>,
    #[serde(default, deserialize_with = "by_name")]
    #[garde(skip)]
    sort: ChartSort,
    #[serde(default = "first_page", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1))]
    page: u64,
    #[serde(default = "default_limit", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 100))]
    limit: u32,
}

/// Which results the page of a chart shows.
#[derive(Debug, Deserialize, Validate)]
pub struct ChartBoardQuery {
    #[serde(default, deserialize_with = "deserialize_text_flag")]
    #[garde(skip)]
    include_scratch_auto: bool,
}

/// Everything that is known about a chart.
#[derive(Debug, Serialize, FromRow)]
pub struct ChartMeta {
    md5: String,
    sha256: String,
    title: String,
    subtitle: String,
    genre: String,
    artist: String,
    subartist: String,
    level: Option<i32>,
    #[serde(serialize_with = "serialize_optional")]
    total: Option<f64>,
    mode: String,
    lntype: i32,
    judge: i32,
    minbpm: i32,
    maxbpm: i32,
    notes: i32,
    has_ln: bool,
    has_cn: bool,
    has_hcn: bool,
    has_mine: bool,
    has_random: bool,
    has_stop: bool,
    url: Option<String>,
    appendurl: Option<String>,
    extra: Value,
}

/// The page of a chart. One that nobody has played has no data of its own.
#[derive(Debug, Serialize)]
pub struct ChartBoard {
    chart: Option<ChartMeta>,
    ranking: Vec<ScoreRecord>,
    tables: Vec<TableListing>,
}

/// Where a difficulty table lists a chart.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct TableListing {
    pub table_id: String,
    pub name: String,
    pub symbol: String,
    pub level: String,
    /// The place of the level among those that the page of the table shows, which names its section if the level itself cannot.
    pub level_index: usize,
}

const fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

#[allow(clippy::ref_option, reason = "garde passes fields like this")]
fn check_query(query: &Option<String>, (): &()) -> garde::Result {
    check_length(query.as_deref(), MAX_QUERY_LENGTH)
}

#[allow(clippy::ref_option, reason = "garde passes fields like this")]
fn check_mode(mode: &Option<String>, (): &()) -> garde::Result {
    check_length(mode.as_deref(), MAX_MODE_LENGTH)
}

#[allow(clippy::ref_option, reason = "serde passes fields like this")]
fn serialize_optional<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => serialize_plain(value, serializer),
        None => serializer.serialize_none(),
    }
}

impl ChartSort {
    /// Charts that are equal otherwise have an order as well, so that no page repeats or skips one.
    const fn order(self) -> &'static str {
        match self {
            Self::Title => " ORDER BY title, sha256",
            Self::Level => " ORDER BY level, title, sha256",
            Self::Notes => " ORDER BY notes DESC, sha256",
            Self::Recent => " ORDER BY created_at DESC, sha256",
        }
    }
}

impl SearchQuery {
    fn push_conditions(&self, select: &mut QueryBuilder<MySql>, listed: &[&str]) {
        if let Some(text) = self.q.as_deref().filter(|text| !text.is_empty()) {
            let pattern = containing(text);
            for (separator, column) in [(" AND (", "title"), (" OR ", "artist"), (" OR ", "genre")] {
                select.push(separator).push(column).push(" LIKE ").push_bind(pattern.clone());
            }
            if !listed.is_empty() {
                select.push(" OR md5 IN (");
                let mut hashes = select.separated(", ");
                for md5 in listed {
                    hashes.push_bind((*md5).to_owned());
                }
                hashes.push_unseparated(")");
            }
            select.push(")");
        }
        if let Some(mode) = self.mode.as_deref().filter(|mode| !mode.is_empty()) {
            select.push(" AND mode = ").push_bind(mode.to_owned());
        }
        if let Some(level) = self.level {
            select.push(" AND level = ").push_bind(level);
        }
    }
}

impl TableListing {
    /// Finds a chart in a table, which can list it at several levels.
    pub fn find(table: &Table, md5: &str) -> Vec<Self> {
        let used: HashSet<&str> = table.entries.iter().map(|entry| entry.level.as_str()).collect();
        let shown: Vec<_> = table.levels.iter().filter(|level| used.contains(level.as_str())).collect();
        let entries = table.entries.iter().filter(|entry| entry.md5 == md5);
        let listings = entries.filter_map(|entry| {
            Some(Self {
                table_id: table.id.clone(),
                name: table.name.clone(),
                symbol: table.symbol.clone(),
                level: entry.level.clone(),
                level_index: shown.iter().position(|level| **level == entry.level)?,
            })
        });
        listings.collect()
    }
}

impl Rbms {
    /// Finds charts by their text. The tables that come with the server know some titles that nobody has sent.
    pub async fn search_charts(&self, query: &SearchQuery) -> Result<Paged<ChartMeta>> {
        let database = &self.services.database;
        let listed = query.q.as_deref().map_or_default(|text| self.search_tables(text));
        let mut select = QueryBuilder::new(SELECT_CHART);
        query.push_conditions(&mut select, &listed);
        select.push(query.sort.order()).push(" LIMIT ").push_bind(query.limit);
        select.push(" OFFSET ").push_bind(offset(query.page, query.limit));
        let mut count = QueryBuilder::new("SELECT COUNT(*) FROM rbms_chart WHERE TRUE");
        query.push_conditions(&mut count, &listed);
        let (charts, total) = tokio::try_join!(
            select.build_query_as::<ChartMeta>().fetch_all(database),
            count.build_query_scalar().fetch_one(database)
        )?;
        Ok(Paged {
            items: charts.into_iter().map(|chart| self.complete_chart(chart)).collect(),
            page: query.page,
            limit: query.limit,
            total,
        })
    }

    /// Everything that the page of a chart shows.
    pub async fn chart_board(&self, hash: &str, query: &ChartBoardQuery) -> Result<ChartBoard> {
        let hashes = ChartHashes::of(hash);
        let (condition, hash) = match (hashes.sha256, hashes.md5) {
            (Some(sha256), _) => (" AND sha256 = ", sha256),
            (None, Some(md5)) => (" AND md5 = ", md5),
            (None, None) => return Err(Code::IrChartNotFound.into()),
        };
        let mut select = QueryBuilder::new(SELECT_CHART);
        select.push(condition).push_bind(hash.to_owned());
        let chart: Option<ChartMeta> = select.build_query_as().fetch_optional(&self.services.database).await?;
        let ranking = match &chart {
            Some(chart) => {
                let query = RankingQuery {
                    limit: RANKING_LIMIT,
                    page: 1,
                    rival_of: None,
                    lnmode: None,
                    include_scratch_auto: query.include_scratch_auto,
                };
                self.chart_ranking(&chart.sha256, &query).await?
            }
            None => Vec::new(),
        };
        let chart = chart.map(|chart| self.complete_chart(chart));
        let md5 = chart
            .as_ref()
            .map(|chart| chart.md5.as_str())
            .filter(|md5| !md5.is_empty())
            .or(hashes.md5);
        let tables = match md5 {
            Some(md5) => TableListing::find(self.bundled_table()?.as_ref(), md5),
            None => Vec::new(),
        };
        Ok(ChartBoard { chart, ranking, tables })
    }

    fn complete_chart(&self, chart: ChartMeta) -> ChartMeta {
        let (title, artist) = self.fill_chart_text(&chart.md5, chart.title, chart.artist);
        let extra = match chart.extra {
            Value::Null => Value::Object(Map::new()),
            // Whole numbers lose their point here.
            extra => serde_json::from_str(&json::to_string(&extra)).unwrap_or(extra),
        };
        ChartMeta {
            title,
            artist,
            extra,
            ..chart
        }
    }
}
