//! Finds the plays and the best results of a player that pass some conditions. Every value is bound, and nobody else's records are read.

use sqlx::{FromRow, MySql, QueryBuilder};

use super::compile::{Condition, Op, SortDirection, SortField};
use crate::rbms::{
    Rbms, ai::record::progress::MIN_TAG_RATIO, browse::is_better_result, course::catalog::push_list, error::Result,
    trace::pattern::push_tag_condition,
};

/// The most points that a play can have. Older versions of the game did not send them.
macro_rules! max_ex_score {
    () => {
        "(CASE WHEN score.max_ex_score > 0 THEN score.max_ex_score ELSE score.notes * 2 END)"
    };
}

const FULL_BASIS_POINTS: i64 = 10_000;
/// The gauge decides which of the clears with an automatic turntable is better. The numbers are those of `score::play::assist_grade`.
const ASSIST_GRADE: &str =
    "(CASE WHEN score.clear = 3 THEN (CASE score.gauge WHEN 1 THEN 1 WHEN 2 THEN 2 WHEN 6 THEN 2 WHEN 3 THEN 3 WHEN 7 THEN 3
    WHEN 4 THEN 4 WHEN 5 THEN 4 WHEN 8 THEN 4 ELSE 0 END) ELSE 0 END)";

const SELECT_PLAYS: &str = concat!(
    "SELECT score.id AS score_id, score.chart_sha256, chart.md5 AS chart_md5, COALESCE(chart.title, '') AS title,
            COALESCE(chart.artist, '') AS artist, score.clear, score.ex_score, CAST(",
    max_ex_score!(),
    " AS SIGNED) AS max_ex_score, score.minbp, score.played_at, score.random, score.gauge, score.scratch_auto
     FROM rbms_score score LEFT JOIN rbms_chart chart ON chart.sha256 = score.chart_sha256 WHERE score.account_id = "
);
const SELECT_BESTS: &str = concat!(
    "SELECT score.id AS score_id, score.chart_sha256, chart.md5 AS chart_md5, chart.title, chart.artist, best.clear, best.ex_score, CAST(",
    max_ex_score!(),
    " AS SIGNED) AS max_ex_score, best.minbp, score.played_at, score.random, score.gauge, best.scratch_auto
     FROM rbms_chart_best best JOIN rbms_chart chart ON chart.sha256 = best.chart_sha256 JOIN rbms_score score ON score.id = best.score_id
     WHERE best.account_id = "
);
const IS_BETTER: &str = concat!(" AND ", is_better_result!("rbms_chart_best", "best", "chart_sha256"));

/// A play, or the best result on a chart.
#[derive(Clone, Debug, FromRow)]
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct RecordRow {
    pub score_id: String,
    pub chart_sha256: String,
    pub chart_md5: Option<String>,
    pub title: String,
    pub artist: String,
    pub clear: i8,
    pub ex_score: i32,
    pub max_ex_score: i64,
    pub minbp: i32,
    pub played_at: i64,
    pub random: String,
    pub gauge: i8,
    pub scratch_auto: bool,
}

/// Which of the two tables has the result itself.
#[derive(Clone, Copy)]
enum Results {
    Plays,
    Bests,
}

impl Results {
    const fn column(self, plays: &'static str, bests: &'static str) -> &'static str {
        match self {
            Self::Plays => plays,
            Self::Bests => bests,
        }
    }
}

const fn operator(op: Op) -> &'static str {
    match op {
        Op::Ne => " <> ",
        Op::Gte => " >= ",
        Op::Lte => " <= ",
        Op::Eq | Op::In | Op::Contains => " = ",
    }
}

/// Compares a column with one number, or with several of which one has to fit.
fn push_ids(query: &mut QueryBuilder<MySql>, column: &'static str, op: Op, values: &[i8]) {
    query.push(column);
    if op != Op::In {
        query.push(operator(op)).push_bind(values.first().copied().unwrap_or_default());
        return;
    }
    query.push(" IN (");
    let mut list = query.separated(", ");
    for value in values {
        list.push_bind(*value);
    }
    query.push(")");
}

/// Finds a text wherever it is, whatever signs it has.
fn pattern_for(text: &str) -> String {
    let mut pattern = String::from("%");
    for char in text.chars() {
        if matches!(char, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(char);
    }
    pattern + "%"
}

fn push_condition(query: &mut QueryBuilder<MySql>, condition: &Condition, results: Results) {
    query.push(" AND ");
    match condition {
        Condition::Lamp { op, values } => push_ids(query, results.column("score.clear", "best.clear"), *op, values),
        Condition::Gauge { op, values } => push_ids(query, "score.gauge", *op, values),
        Condition::Random { op, values } => {
            query.push(if *op == Op::Ne { "score.random NOT" } else { "score.random" });
            push_list(query, values.iter().copied());
        }
        Condition::ExRate { op, basis_points } => {
            query.push(concat!("(", max_ex_score!(), " > 0 AND "));
            query.push(results.column("score.ex_score", "best.ex_score"));
            query
                .push(" * ")
                .push_bind(FULL_BASIS_POINTS)
                .push(operator(*op))
                .push_bind(*basis_points);
            query.push(concat!(" * ", max_ex_score!(), ")"));
        }
        Condition::Bp { op, value } => {
            let column = results.column("score.minbp", "best.minbp");
            query.push(column).push(operator(*op)).push_bind(*value);
        }
        Condition::PlayedAt { op, at } => {
            query.push("score.played_at").push(operator(*op)).push_bind(*at);
        }
        Condition::ScratchAuto { value, .. } => {
            let column = results.column("score.scratch_auto", "best.scratch_auto");
            query.push(column).push(" = ").push_bind(*value);
        }
        Condition::Title { text, .. } => {
            query.push("chart.title LIKE ").push_bind(pattern_for(text));
        }
        Condition::Tag { tags, .. } => push_tag_condition(query, "chart.md5", tags, MIN_TAG_RATIO),
        Condition::Training { value, .. } => {
            query.push(if *value { "EXISTS" } else { "NOT EXISTS" });
            query.push(
                " (SELECT 1 FROM rbms_training_chart training
                   WHERE training.account_id = score.account_id AND training.sha256 = score.chart_sha256)",
            );
        }
    }
}

/// What plays are sorted by, one after the other.
const fn sort_columns(field: SortField) -> &'static [&'static str] {
    match field {
        SortField::PlayedAt => &["score.played_at"],
        SortField::ExRate => &[concat!("score.ex_score / NULLIF(", max_ex_score!(), ", 0)")],
        SortField::Bp => &["score.minbp"],
        SortField::Level => &["chart.level"],
        SortField::Lamp => &["score.clear", ASSIST_GRADE],
    }
}

impl Rbms {
    /// The plays that pass every condition, as many as there may be.
    pub(super) async fn find_plays(
        &self,
        account_id: &str,
        conditions: &[Condition],
        (field, direction): (SortField, SortDirection),
        limit: i64,
    ) -> Result<Vec<RecordRow>> {
        let mut query = QueryBuilder::new(SELECT_PLAYS);
        query.push_bind(account_id);
        for condition in conditions {
            push_condition(&mut query, condition, Results::Plays);
        }
        query.push(" ORDER BY ");
        for column in sort_columns(field) {
            query.push(column).push(match direction {
                SortDirection::Asc => " ASC, ",
                SortDirection::Desc => " DESC, ",
            });
        }
        query.push("score.played_at DESC, score.id DESC LIMIT ").push_bind(limit);
        let plays = query.build_query_as().persistent(false);
        Ok(plays.fetch_all(&self.services.database).await?)
    }

    /// The best result on each of these charts, if it passes every condition. Of the two that a player can have on a chart, with and
    /// without an automatic turntable, only the better one counts, unless a condition chooses one of them.
    pub(super) async fn find_bests(&self, account_id: &str, md5s: &[&str], conditions: &[Condition]) -> Result<Vec<RecordRow>> {
        if md5s.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new(SELECT_BESTS);
        query.push_bind(account_id);
        if !conditions
            .iter()
            .any(|condition| matches!(condition, Condition::ScratchAuto { .. }))
        {
            query.push(IS_BETTER);
        }
        query.push(" AND chart.md5");
        push_list(&mut query, md5s.iter().copied());
        for condition in conditions {
            push_condition(&mut query, condition, Results::Bests);
        }
        let bests = query.build_query_as().persistent(false);
        Ok(bests.fetch_all(&self.services.database).await?)
    }

    /// Those of the charts on which the player has a result.
    pub(super) async fn played_charts(&self, account_id: &str, md5s: &[&str]) -> Result<Vec<String>> {
        if md5s.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new(
            "SELECT DISTINCT chart.md5 FROM rbms_chart_best best JOIN rbms_chart chart ON chart.sha256 = best.chart_sha256
             WHERE best.account_id = ",
        );
        query.push_bind(account_id).push(" AND chart.md5");
        push_list(&mut query, md5s.iter().copied());
        let played = query.build_query_scalar().persistent(false);
        Ok(played.fetch_all(&self.services.database).await?)
    }
}
