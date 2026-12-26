//! What everybody sees on the pages: search, activity, the lists of players.

/// Tells of a row with a best result that it is the better one of the two that a player can have, with and without an automatic
/// turntable, or the one without if they are equal. Takes the table, the name of the row, and the column of what was played.
macro_rules! is_better_result {
    ($table:literal, $row:literal, $target:literal) => {
        concat!(
            "NOT EXISTS (SELECT 1 FROM ",
            $table,
            " other WHERE other.",
            $target,
            " = ",
            $row,
            ".",
            $target,
            " AND other.account_id = ",
            $row,
            ".account_id AND other.scratch_auto <> ",
            $row,
            ".scratch_auto AND (other.clear, other.assist_grade, other.ex_score, ",
            $row,
            ".minbp, ",
            $row,
            ".scratch_auto) > (",
            $row,
            ".clear, ",
            $row,
            ".assist_grade, ",
            $row,
            ".ex_score, other.minbp, other.scratch_auto))"
        )
    };
}

pub mod activity;
pub mod chart;
pub mod leaderboard;
pub mod play_days;
pub mod player;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;

pub(super) use is_better_result;

use serde::Serialize;

use super::{Rbms, error::Result, score::play::Lamp};

/// From here on, a chart counts as cleared.
pub const FIRST_CLEAR: Lamp = Lamp::AssistEasy;
pub const FIRST_PAGE: u64 = 1;

/// How much the server knows.
#[derive(Debug, Serialize)]
pub struct Totals {
    charts: i64,
    players: i64,
    scores: i64,
}

pub const fn first_page() -> u64 {
    FIRST_PAGE
}

impl Rbms {
    pub async fn totals(&self) -> Result<Totals> {
        let totals = sqlx::query_as!(
            Totals,
            r#"SELECT (SELECT COUNT(*) FROM rbms_chart) AS "charts!", (SELECT COUNT(*) FROM rbms_account) AS "players!",
                      (SELECT COUNT(*) FROM rbms_score) AS "scores!""#
        );
        Ok(totals.fetch_one(&self.services.database).await?)
    }
}
