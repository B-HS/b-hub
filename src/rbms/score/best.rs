//! The best result of every player on every chart, with and without an automatic turntable.

use std::cmp::Reverse;

use crate::{
    error::retry_locked,
    rbms::{Rbms, error::Result},
    time::Timestamp,
};

/// What makes one result better than another, in this order. Only runs with the same lamp can have different grades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    pub clear: i8,
    pub assist_grade: i8,
    pub ex_score: i32,
    /// The only one of these that is better when it is lower.
    pub minbp: i32,
}

/// Which list of best results belongs to a run.
#[derive(Clone, Copy, Debug)]
pub struct BestKey<'a> {
    pub chart_sha256: &'a str,
    pub account_id: &'a str,
    pub is_scratch_auto: bool,
}

/// A run that may be the best one.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub score_id: &'a str,
    pub standing: Standing,
    pub max_combo: i32,
}

impl Standing {
    pub fn is_better_than(&self, other: &Self) -> bool {
        let key = |standing: &Self| {
            let Self {
                clear,
                assist_grade,
                ex_score,
                minbp,
            } = *standing;
            (clear, assist_grade, ex_score, Reverse(minbp))
        };
        key(self) > key(other)
    }
}

impl Rbms {
    pub(super) async fn best_of(&self, key: BestKey<'_>) -> Result<Option<Standing>> {
        let best = sqlx::query_as!(
            Standing,
            "SELECT clear, assist_grade, ex_score, minbp FROM rbms_chart_best WHERE chart_sha256 = ? AND account_id = ? AND scratch_auto = ?",
            key.chart_sha256,
            key.account_id,
            key.is_scratch_auto
        );
        Ok(best.fetch_optional(&self.services.database).await?)
    }

    /// Makes a run the best one if it is, and returns whether it was. Each of the two statements decides on its own, so that of two
    /// runs that arrive together the better one stays, whatever their order.
    pub(super) async fn improve_best(&self, key: BestKey<'_>, candidate: Candidate<'_>) -> Result<bool> {
        let Standing {
            clear,
            assist_grade,
            ex_score,
            minbp,
        } = candidate.standing;
        let is_improved = retry_locked(async || {
            let inserted = sqlx::query!(
                "INSERT IGNORE INTO rbms_chart_best
                     (chart_sha256, account_id, scratch_auto, score_id, clear, assist_grade, ex_score, minbp, max_combo)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                key.chart_sha256,
                key.account_id,
                key.is_scratch_auto,
                candidate.score_id,
                clear,
                assist_grade,
                ex_score,
                minbp,
                candidate.max_combo
            );
            if inserted.execute(&self.services.database).await?.rows_affected() > 0 {
                return Ok(true);
            }
            let replaced = sqlx::query!(
                "UPDATE rbms_chart_best
                 SET score_id = ?, clear = ?, assist_grade = ?, ex_score = ?, minbp = ?, max_combo = ?, updated_at = ?
                 WHERE chart_sha256 = ? AND account_id = ? AND scratch_auto = ?
                   AND (?, ?, ?, minbp) > (clear, assist_grade, ex_score, ?)",
                candidate.score_id,
                clear,
                assist_grade,
                ex_score,
                minbp,
                candidate.max_combo,
                Timestamp::now(),
                key.chart_sha256,
                key.account_id,
                key.is_scratch_auto,
                clear,
                assist_grade,
                ex_score,
                minbp
            );
            Ok(replaced.execute(&self.services.database).await?.rows_affected() > 0)
        });
        Ok(is_improved.await?)
    }

    /// The place of a result on a chart: one more than there are better ones, so that equal results share it. With runs of an automatic
    /// turntable, only the better one of the two results of a player counts, or the normal one if they are equal.
    pub(super) async fn rank_of(
        &self,
        chart_sha256: &str,
        standing: &Standing,
        with_scratch_auto: bool,
        lnmode: Option<i32>,
    ) -> Result<i64> {
        let better = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM rbms_chart_best best
             WHERE best.chart_sha256 = ?
               AND (best.clear, best.assist_grade, best.ex_score, ?) > (?, ?, ?, best.minbp)
               AND IF(?, NOT EXISTS (
                       SELECT 1 FROM rbms_chart_best other
                       WHERE other.chart_sha256 = best.chart_sha256 AND other.account_id = best.account_id
                         AND other.scratch_auto <> best.scratch_auto
                         AND (other.clear, other.assist_grade, other.ex_score, best.minbp, best.scratch_auto)
                             > (best.clear, best.assist_grade, best.ex_score, other.minbp, other.scratch_auto)
                   ), best.scratch_auto = FALSE)
               AND (? IS NULL OR EXISTS (SELECT 1 FROM rbms_score score WHERE score.id = best.score_id AND score.lntype = ?))",
            chart_sha256,
            standing.minbp,
            standing.clear,
            standing.assist_grade,
            standing.ex_score,
            with_scratch_auto,
            lnmode,
            lnmode
        );
        Ok(better.fetch_one(&self.services.database).await? + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_results_in_the_order_of_the_original() {
        let standing = |clear, assist_grade, ex_score, minbp| Standing {
            clear,
            assist_grade,
            ex_score,
            minbp,
        };
        // Each of these is better than the one after it.
        let results = [
            standing(6, 0, 1000, 50),
            standing(5, 0, 2000, 0),
            standing(5, 0, 1501, 30),
            standing(5, 0, 1500, 1),
            standing(5, 0, 1500, 4),
            standing(4, 0, 100, 99),
            standing(3, 4, 3000, 0),
            standing(3, 3, 900, 40),
            standing(3, 2, 2500, 0),
        ];
        for (place, better) in results.iter().enumerate() {
            for (other_place, other) in results.iter().enumerate() {
                assert_eq!(better.is_better_than(other), place < other_place, "{better:?} {other:?}");
            }
        }
    }
}
