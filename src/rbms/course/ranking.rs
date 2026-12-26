//! Who played a course best.

use std::ops::RangeInclusive;

use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize, de::Error};

use super::input::PlayerId;
use crate::{
    javascript::text::trim,
    rbms::{
        Rbms,
        error::Result,
        score::{
            best::Standing,
            play::{Judge, Lamp},
        },
    },
};

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 500;
const MAX_PAGE: i64 = (1 << 53) - 1;
const LONG_NOTE_TYPES: RangeInclusive<i64> = 0..=2;

/// Which results somebody wants to see.
#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct RankingQuery {
    #[serde(default = "default_limit", deserialize_with = "whole")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    pub limit: i64,
    #[serde(default = "first_page", deserialize_with = "whole")]
    #[garde(range(min = 1, max = MAX_PAGE))]
    pub page: i64,
    /// Only shows this player and their rivals.
    #[serde(default)]
    pub rival_of: String,
    /// Lists of charts can be limited to a type of long notes. Courses always have the one that they ask for.
    #[serde(default, deserialize_with = "some_whole")]
    #[garde(inner(range(min = *LONG_NOTE_TYPES.start(), max = *LONG_NOTE_TYPES.end())))]
    lnmode: Option<i64>,
    /// Also counts what was played with an automatic turntable.
    #[serde(default, deserialize_with = "yes_or_no")]
    pub include_scratch_auto: bool,
}

/// A result as the game reads it, with everything that a chart has and a course does not at zero.
#[derive(Debug, Serialize)]
pub struct RankedRun {
    player: PlayerId,
    player_name: String,
    clear: Lamp,
    assist_grade: i8,
    ex_score: i32,
    max_combo: i32,
    minbp: i32,
    rank: i64,
    played_at: i64,
    lntype: i64,
    option: i64,
    total_notes: i64,
    judge: Judge,
    extra: RunExtra,
}

#[derive(Debug, Serialize)]
struct RunExtra {
    #[serde(skip_serializing_if = "Option::is_none")]
    scratch_auto: Option<bool>,
}

const fn default_limit() -> i64 {
    DEFAULT_LIMIT
}

const fn first_page() -> i64 {
    1
}

/// Reads a whole number like `Number` in JavaScript, for which nothing is zero.
fn whole<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let text = String::deserialize(deserializer)?;
    let text = trim(&text);
    let number: f64 = if text.is_empty() { Ok(0.0) } else { text.parse() }.map_err(D::Error::custom)?;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "only whole numbers are converted, and those beyond the range are refused later"
    )]
    if number.fract() == 0.0 {
        Ok(number as i64)
    } else {
        Err(D::Error::custom("expected a whole number"))
    }
}

fn some_whole<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    whole(deserializer).map(Some)
}

fn yes_or_no<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    match String::deserialize(deserializer)?.to_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(D::Error::custom("expected true or false")),
    }
}

impl Rbms {
    /// The place of a result, where equal ones share theirs. With an automatic turntable allowed, everybody counts once, with the better
    /// of their two best results.
    pub(super) async fn course_rank(&self, course_hash: &str, standing: &Standing, includes_scratch_auto: bool) -> Result<i64> {
        let ahead = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM rbms_course_best best
             WHERE best.course_hash = ? AND (? OR best.scratch_auto = FALSE)
                 AND (best.clear, best.assist_grade, best.ex_score, -best.minbp) > (?, ?, ?, ?)
                 AND NOT (? AND EXISTS (
                     SELECT 1 FROM rbms_course_best other
                     WHERE other.course_hash = best.course_hash AND other.account_id = best.account_id AND other.scratch_auto <> best.scratch_auto
                         AND (other.clear, other.assist_grade, other.ex_score, -other.minbp, -other.scratch_auto)
                             > (best.clear, best.assist_grade, best.ex_score, -best.minbp, -best.scratch_auto)
                 ))",
            course_hash,
            includes_scratch_auto,
            standing.clear,
            standing.assist_grade,
            standing.ex_score,
            -standing.minbp,
            includes_scratch_auto
        );
        Ok(ahead.fetch_one(&self.services.database).await? + 1)
    }

    /// The best results on a course. A course that nobody played has none, even if it does not exist.
    pub async fn course_ranking(&self, course_hash: &str, query: &RankingQuery) -> Result<Vec<RankedRun>> {
        let rival_of = Some(query.rival_of.as_str()).filter(|id| !id.is_empty());
        let rows = sqlx::query!(
            r#"SELECT account.login_id, account.name, best.assist_grade,
                      RANK() OVER (ORDER BY best.clear DESC, best.assist_grade DESC, best.ex_score DESC, best.minbp) AS "rank!: i64",
                      score.clear, score.ex_score, score.max_combo, score.minbp, score.played_at, score.scratch_auto AS "scratch_auto: bool",
                      score.epg, score.lpg, score.egr, score.lgr, score.egd, score.lgd, score.ebd, score.lbd, score.epr, score.lpr, score.ems,
                      score.lms, score.pgreat, score.great, score.good, score.bad, score.poor, score.miss, score.fast, score.slow,
                      score.combobreak, score.empty_poor
               FROM rbms_course_best best JOIN rbms_course_score score ON score.id = best.course_score_id
               JOIN rbms_account account ON account.id = best.account_id
               WHERE best.course_hash = ? AND (? OR best.scratch_auto = FALSE)
                   AND NOT (? AND EXISTS (
                       SELECT 1 FROM rbms_course_best other
                       WHERE other.course_hash = best.course_hash AND other.account_id = best.account_id AND other.scratch_auto <> best.scratch_auto
                           AND (other.clear, other.assist_grade, other.ex_score, -other.minbp, -other.scratch_auto)
                               > (best.clear, best.assist_grade, best.ex_score, -best.minbp, -best.scratch_auto)
                   ))
                   AND (? IS NULL OR account.login_id = ? OR EXISTS (
                       SELECT 1 FROM rbms_rival rival JOIN rbms_account owner ON owner.id = rival.account_id
                       WHERE owner.login_id = ? AND rival.rival_account_id = best.account_id
                   ))
               ORDER BY best.clear DESC, best.assist_grade DESC, best.ex_score DESC, best.minbp, best.updated_at, best.account_id
               LIMIT ? OFFSET ?"#,
            course_hash,
            query.include_scratch_auto,
            query.include_scratch_auto,
            rival_of,
            rival_of,
            rival_of,
            query.limit,
            (query.page - 1) * query.limit
        );
        let rows = rows.fetch_all(&self.services.database).await?.into_iter();
        let runs = rows.map(|row| RankedRun {
            player: PlayerId { id: row.login_id },
            player_name: row.name,
            clear: Lamp::from_id(row.clear),
            assist_grade: row.assist_grade,
            ex_score: row.ex_score,
            max_combo: row.max_combo,
            minbp: row.minbp,
            rank: row.rank,
            played_at: row.played_at,
            lntype: 0,
            option: 0,
            total_notes: 0,
            judge: Judge {
                pgreat: row.pgreat.into(),
                great: row.great.into(),
                good: row.good.into(),
                bad: row.bad.into(),
                poor: row.poor.into(),
                miss: row.miss.into(),
                fast: row.fast.into(),
                slow: row.slow.into(),
                combobreak: row.combobreak.into(),
                epg: row.epg.into(),
                lpg: row.lpg.into(),
                egr: row.egr.into(),
                lgr: row.lgr.into(),
                egd: row.egd.into(),
                lgd: row.lgd.into(),
                ebd: row.ebd.into(),
                lbd: row.lbd.into(),
                epr: row.epr.into(),
                lpr: row.lpr.into(),
                ems: row.ems.into(),
                lms: row.lms.into(),
                avgjudge: 0,
                empty_poor: row.empty_poor.into(),
            }
            .as_scored(),
            extra: RunExtra {
                scratch_auto: row.scratch_auto.then_some(true),
            },
        });
        Ok(runs.collect())
    }
}
