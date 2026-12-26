//! Results as the game and the pages see them.

use std::ops::Not;

use serde::Serialize;
use sqlx::FromRow;

use super::{
    best::Standing,
    input::{BestQuery, HistoryQuery, RankingQuery, offset},
    play::{Judge, Lamp, assist_grade},
};
use crate::rbms::{Rbms, dan::DisplayedDan, error::Result};

#[derive(Clone, Debug, Serialize)]
pub struct PlayerRef {
    /// The id that the player signs in with.
    pub id: String,
}

/// A result in a list. The game cannot read whole numbers with a point, and drops a list with a lamp that it does not know.
#[derive(Debug, Serialize)]
pub struct ScoreRecord {
    pub player: PlayerRef,
    pub player_name: String,
    pub clear: Lamp,
    pub assist_grade: i8,
    pub ex_score: i32,
    pub max_combo: i32,
    pub minbp: i32,
    /// Only results in rankings have a place.
    pub rank: Option<i64>,
    pub played_at: i64,
    pub lntype: i32,
    pub option: i64,
    pub total_notes: i32,
    pub judge: Judge,
    pub extra: RecordExtra,
}

#[derive(Debug, Default, Serialize)]
pub struct RecordExtra {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_id: Option<String>,
    #[serde(skip_serializing_if = "Not::not")]
    pub scratch_auto: bool,
    /// Only the ranking of a chart has these.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dans: Option<Vec<DisplayedDan>>,
}

#[derive(FromRow)]
struct StoredScore {
    login_id: String,
    player_name: String,
    clear: i8,
    gauge: i8,
    ex_score: i32,
    max_combo: i32,
    minbp: i32,
    played_at: i64,
    lntype: i32,
    option: i64,
    notes: i32,
    replay_id: Option<String>,
    scratch_auto: bool,
    #[sqlx(flatten)]
    judge: Judge,
}

#[derive(FromRow)]
struct RankedScore {
    account_id: String,
    place: u64,
    #[sqlx(flatten)]
    score: StoredScore,
}

/// The columns of a [`StoredScore`].
macro_rules! score_columns {
    () => {
        "account.login_id, account.name AS player_name, score.clear, score.gauge, score.ex_score, score.max_combo, score.minbp, \
         score.played_at, score.lntype, score.`option`, score.notes, score.replay_id, score.scratch_auto, \
         score.pgreat, score.great, score.good, score.bad, score.poor, score.miss, score.fast, score.slow, score.combobreak, \
         score.epg, score.lpg, score.egr, score.lgr, score.egd, score.lgd, score.ebd, score.lbd, score.epr, score.lpr, \
         score.ems, score.lms, score.avgjudge, score.empty_poor"
    };
}

/// Where the best results on a chart are. Of a player with two, the better one counts, or the normal one if they are equal.
macro_rules! best_of_chart {
    () => {
        " FROM rbms_chart_best best \
          JOIN rbms_score score ON score.id = best.score_id \
          JOIN rbms_account account ON account.id = best.account_id \
          WHERE best.chart_sha256 = ? \
            AND IF(?, NOT EXISTS ( \
                    SELECT 1 FROM rbms_chart_best other \
                    WHERE other.chart_sha256 = best.chart_sha256 AND other.account_id = best.account_id \
                      AND other.scratch_auto <> best.scratch_auto \
                      AND (other.clear, other.assist_grade, other.ex_score, best.minbp, best.scratch_auto) \
                          > (best.clear, best.assist_grade, best.ex_score, other.minbp, other.scratch_auto) \
                ), best.scratch_auto = FALSE) \
            AND (? IS NULL OR score.lntype = ?)"
    };
}

const SELECT_RANKING: &str = concat!(
    "SELECT best.account_id, \
         RANK() OVER (ORDER BY best.clear DESC, best.assist_grade DESC, best.ex_score DESC, best.minbp) AS place, ",
    score_columns!(),
    best_of_chart!(),
    " AND (? IS NULL OR best.account_id = ? OR EXISTS (
          SELECT 1 FROM rbms_rival rival WHERE rival.account_id = ? AND rival.rival_account_id = best.account_id)) \
      ORDER BY best.clear DESC, best.assist_grade DESC, best.ex_score DESC, best.minbp, best.updated_at, best.account_id \
      LIMIT ? OFFSET ?"
);

const SELECT_BEST: &str = concat!("SELECT ", score_columns!(), best_of_chart!(), " AND account.login_id = ? LIMIT 1");

const SELECT_HISTORY: &str = concat!(
    "SELECT ",
    score_columns!(),
    " FROM rbms_score score JOIN rbms_account account ON account.id = score.account_id \
      WHERE score.account_id = ? AND score.played_at >= ? AND (? IS NULL OR score.mode = ?) \
      ORDER BY score.played_at DESC LIMIT ? OFFSET ?"
);

impl From<StoredScore> for ScoreRecord {
    fn from(score: StoredScore) -> Self {
        Self {
            player: PlayerRef { id: score.login_id },
            player_name: score.player_name,
            clear: Lamp::from_id(score.clear),
            assist_grade: assist_grade(score.clear, score.gauge),
            ex_score: score.ex_score,
            max_combo: score.max_combo,
            minbp: score.minbp,
            rank: None,
            played_at: score.played_at,
            lntype: score.lntype,
            option: score.option,
            total_notes: score.notes,
            judge: score.judge.as_scored(),
            extra: RecordExtra {
                replay_id: score.replay_id.filter(|id| !id.is_empty()),
                scratch_auto: score.scratch_auto,
                dans: None,
            },
        }
    }
}

impl Rbms {
    /// Lists the best results on a chart. Equal ones share a place, and the one that was there first comes first.
    pub async fn chart_ranking(&self, chart_sha256: &str, query: &RankingQuery) -> Result<Vec<ScoreRecord>> {
        let owner = match query.rival_of.as_deref().filter(|id| !id.is_empty()) {
            Some(login_id) => match self.find_player(login_id).await? {
                Some(account) => Some(account.id),
                None => return Ok(Vec::new()),
            },
            None => None,
        };
        let scores: Vec<RankedScore> = sqlx::query_as(SELECT_RANKING)
            .bind(chart_sha256)
            .bind(query.include_scratch_auto)
            .bind(query.lnmode)
            .bind(query.lnmode)
            .bind(&owner)
            .bind(&owner)
            .bind(&owner)
            .bind(query.limit)
            .bind(offset(query.page, query.limit))
            .fetch_all(&self.services.database)
            .await?;
        if scores.is_empty() {
            return Ok(Vec::new());
        }
        let accounts: Vec<_> = scores.iter().map(|score| score.account_id.as_str()).collect();
        let mut dans = self.displayed_dans(&accounts).await?;
        let records = scores.into_iter().map(|RankedScore { account_id, place, score }| {
            let mut record = ScoreRecord::from(score);
            record.rank = i64::try_from(place).ok();
            record.extra.dans = Some(dans.remove(&account_id).unwrap_or_default());
            record
        });
        Ok(records.collect())
    }

    /// Shows the best result of a player on a chart, with its place among all others.
    pub async fn chart_best(&self, chart_sha256: &str, query: &BestQuery) -> Result<Option<ScoreRecord>> {
        let score: Option<StoredScore> = sqlx::query_as(SELECT_BEST)
            .bind(chart_sha256)
            .bind(query.include_scratch_auto)
            .bind(query.lnmode)
            .bind(query.lnmode)
            .bind(&query.player)
            .fetch_optional(&self.services.database)
            .await?;
        let Some(score) = score else {
            return Ok(None);
        };
        let standing = Standing {
            clear: score.clear,
            assist_grade: assist_grade(score.clear, score.gauge),
            ex_score: score.ex_score,
            minbp: score.minbp,
        };
        let rank = self
            .rank_of(chart_sha256, &standing, query.include_scratch_auto, query.lnmode)
            .await?;
        let mut record = ScoreRecord::from(score);
        record.rank = Some(rank);
        Ok(Some(record))
    }

    /// Lists what a player has played, also what does not count for the rankings. The latest comes first.
    pub async fn player_history(&self, account_id: &str, query: &HistoryQuery) -> Result<Vec<ScoreRecord>> {
        let mode = query.mode.as_deref().filter(|mode| !mode.is_empty());
        let scores: Vec<StoredScore> = sqlx::query_as(SELECT_HISTORY)
            .bind(account_id)
            .bind(query.since)
            .bind(mode)
            .bind(mode)
            .bind(query.limit)
            .bind(offset(query.page, query.limit))
            .fetch_all(&self.services.database)
            .await?;
        let records = scores.into_iter().map(|score| {
            let mut record = ScoreRecord::from(score);
            record.extra.replay_id = None;
            record
        });
        Ok(records.collect())
    }
}
