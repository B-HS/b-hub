//! What was played lately, by everybody, by a player, or by their rivals.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::first_page;
use crate::rbms::{
    Paged, Rbms,
    error::Result,
    score::{
        input::offset,
        play::{Lamp, assist_grade},
        record::PlayerRef,
        value::deserialize_text_integer,
    },
};

const DEFAULT_LIMIT: u32 = 20;

/// How much of the latest activity to list.
#[derive(Debug, Deserialize, Validate)]
pub struct ActivityQuery {
    #[serde(default = "default_limit", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 100))]
    pub limit: u32,
}

/// Which runs of a player to list.
#[derive(Debug, Deserialize, Validate)]
pub struct RecentQuery {
    #[serde(default = "default_limit", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 100))]
    pub limit: u32,
    #[serde(default = "first_page", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1))]
    pub page: u64,
}

const fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

/// A run in a list, together with who played what.
#[derive(Debug, Serialize)]
pub struct Activity {
    score_id: String,
    player: PlayerRef,
    player_name: String,
    clear: Lamp,
    assist_grade: i8,
    ex_score: i32,
    minbp: i32,
    max_combo: i32,
    /// In milliseconds.
    played_at: i64,
    scratch_auto: bool,
    chart: PlayedChart,
}

#[derive(Debug, Serialize)]
struct PlayedChart {
    md5: String,
    sha256: String,
    title: String,
    artist: String,
    level: Option<i32>,
}

#[derive(FromRow)]
struct ActivityRow {
    id: String,
    login_id: String,
    player_name: String,
    clear: i8,
    gauge: i8,
    ex_score: i32,
    minbp: i32,
    max_combo: i32,
    played_at: i64,
    scratch_auto: bool,
    chart_sha256: String,
    md5: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    level: Option<i32>,
}

/// Selects every [`ActivityRow`]. Runs of guests are left out.
macro_rules! select_activity {
    ($select:literal, $condition:literal) => {
        concat!(
            $select,
            " score.id, account.login_id, account.name AS player_name, score.clear, score.gauge, score.ex_score, score.minbp,
                    score.max_combo, score.played_at, score.scratch_auto, score.chart_sha256, chart.md5, chart.title, chart.artist, chart.level
             FROM rbms_score score JOIN rbms_account account ON account.id = score.account_id
             LEFT JOIN rbms_chart chart ON chart.sha256 = score.chart_sha256 ",
            $condition
        )
    };
}

/// Begins with the runs, of which only the latest are read. With many of them MySQL would rather begin with the accounts and read all.
const SELECT_LATEST: &str = select_activity!(
    "SELECT STRAIGHT_JOIN",
    "WHERE score.ranked = TRUE ORDER BY score.played_at DESC, score.id DESC LIMIT ?"
);
const SELECT_OF_PLAYER: &str = select_activity!(
    "SELECT",
    "WHERE score.account_id = ? ORDER BY score.played_at DESC, score.id DESC LIMIT ? OFFSET ?"
);
const SELECT_OF_RIVALS: &str = select_activity!(
    "SELECT",
    "WHERE score.account_id IN (SELECT rival_account_id FROM rbms_rival WHERE account_id = ?) AND score.ranked = TRUE
     ORDER BY score.played_at DESC, score.id DESC LIMIT ?"
);

impl Rbms {
    /// Lists the latest runs of everybody that count for the rankings.
    pub async fn latest_activity(&self, limit: u32) -> Result<Vec<Activity>> {
        let rows = sqlx::query_as(SELECT_LATEST).bind(limit);
        Ok(self.describe_activity(rows.fetch_all(&self.services.database).await?))
    }

    /// Lists all runs of a player, also those that do not count for the rankings.
    pub async fn player_activity(&self, account_id: &str, query: &RecentQuery) -> Result<Paged<Activity>> {
        let database = &self.services.database;
        let rows = sqlx::query_as(SELECT_OF_PLAYER)
            .bind(account_id)
            .bind(query.limit)
            .bind(offset(query.page, query.limit));
        let (rows, total) = tokio::try_join!(rows.fetch_all(database), self.count_runs(account_id))?;
        Ok(Paged {
            items: self.describe_activity(rows),
            page: query.page,
            limit: query.limit,
            total,
        })
    }

    /// Lists the latest runs of the rivals of a player that count for the rankings.
    pub async fn rival_activity(&self, account_id: &str, limit: u32) -> Result<Vec<Activity>> {
        let rows = sqlx::query_as(SELECT_OF_RIVALS).bind(account_id).bind(limit);
        Ok(self.describe_activity(rows.fetch_all(&self.services.database).await?))
    }

    pub(super) async fn count_runs(&self, account_id: &str) -> sqlx::Result<i64> {
        let runs = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_score WHERE account_id = ?", account_id);
        runs.fetch_one(&self.services.database).await
    }

    fn describe_activity(&self, rows: Vec<ActivityRow>) -> Vec<Activity> {
        let describe = |row: ActivityRow| {
            let md5 = row.md5.unwrap_or_default();
            let (title, artist) = self.fill_chart_text(&md5, row.title.unwrap_or_default(), row.artist.unwrap_or_default());
            Activity {
                score_id: row.id,
                player: PlayerRef { id: row.login_id },
                player_name: row.player_name,
                clear: Lamp::from_id(row.clear),
                assist_grade: assist_grade(row.clear, row.gauge),
                ex_score: row.ex_score,
                minbp: row.minbp,
                max_combo: row.max_combo,
                played_at: row.played_at,
                scratch_auto: row.scratch_auto,
                chart: PlayedChart {
                    md5,
                    sha256: row.chart_sha256,
                    title,
                    artist,
                    level: row.level,
                },
            }
        };
        rows.into_iter().map(describe).collect()
    }
}

#[cfg(test)]
mod tests;
