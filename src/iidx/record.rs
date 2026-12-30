//! What people achieved on the charts and what they noted about them.

use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::MySqlConnection;

use super::{
    Iidx,
    account::lock_account,
    chart_title::is_chart_id,
    error::{IidxError, Result},
    text::{deserialize_name, deserialize_optional_name},
};
use crate::{
    error::retry_locked,
    extract::{Patch, Reason, present},
    time::Timestamp,
};

const MAX_MEMO_LENGTH: usize = 500;

/// How a chart was cleared, from the worst to the best.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, sqlx::Type)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[sqlx(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Lamp {
    NoPlay,
    Failed,
    Assist,
    Easy,
    Clear,
    Hard,
    ExHard,
    FullCombo,
}

/// The rank that the game gives for a score.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, sqlx::Type)]
#[serde(rename_all = "UPPERCASE")]
#[sqlx(rename_all = "UPPERCASE")]
pub enum ScoreGrade {
    F,
    E,
    D,
    C,
    B,
    A,
    Aa,
    Aaa,
}

/// Where the result of a record is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Source {
    Manual,
    Eamusement,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub chart_id: String,
    pub lamp: Lamp,
    pub score_grade: Option<ScoreGrade>,
    pub ex_score: Option<i64>,
    pub miss_count: Option<i64>,
    pub source: Source,
    /// Only its owner may see this.
    pub memo: String,
    pub updated_at: Timestamp,
}

/// Everything that somebody recorded.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checker {
    user_id: String,
    records: Vec<Record>,
}

/// What somebody enters about a chart. The rest of the record stays as it is.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct RecordInput {
    #[garde(custom(check_chart_id))]
    chart_id: String,
    #[serde(deserialize_with = "deserialize_name")]
    #[garde(skip)]
    lamp: Lamp,
    #[serde(default, deserialize_with = "score_grade")]
    #[garde(skip)]
    score_grade: Patch<ScoreGrade>,
    #[serde(default, deserialize_with = "present")]
    #[garde(inner(length(chars, max = MAX_MEMO_LENGTH)))]
    memo: Option<String>,
}

fn score_grade<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Patch<ScoreGrade>, D::Error> {
    Ok(deserialize_optional_name(deserializer)?.map_or(Patch::Clear, Patch::Set))
}

pub fn check_chart_id(id: &str, (): &()) -> garde::Result {
    if is_chart_id(id) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

impl Iidx {
    pub async fn records(&self, account_id: &str) -> Result<Checker> {
        let records = sqlx::query_as!(
            Record,
            r#"SELECT chart_id, lamp AS "lamp: Lamp", score_grade AS "score_grade: ScoreGrade", ex_score, miss_count,
                      source AS "source: Source", memo, updated_at
               FROM iidx_record WHERE account_id = ? ORDER BY chart_id"#,
            account_id
        );
        Ok(Checker {
            user_id: account_id.to_owned(),
            records: records.fetch_all(&self.services.database).await?,
        })
    }

    /// Stores what somebody entered. The history only grows when the result is another one, and not with every note.
    pub async fn save_record(&self, account_id: &str, input: &RecordInput) -> Result<Record> {
        retry_locked(|| self.try_save_record(account_id, input)).await?
    }

    async fn try_save_record(&self, account_id: &str, input: &RecordInput) -> sqlx::Result<Result<Record>> {
        let mut transaction = self.services.database.begin().await?;
        if !lock_account(&mut transaction, account_id).await? {
            return Ok(Err(IidxError::AuthRequired));
        }
        let chart = sqlx::query_scalar!("SELECT id FROM iidx_chart WHERE id = ? AND is_active", input.chart_id);
        if chart.fetch_optional(&mut *transaction).await?.is_none() {
            return Ok(Err(IidxError::ChartUnavailable));
        }
        let current = sqlx::query_as!(
            Record,
            r#"SELECT chart_id, lamp AS "lamp: Lamp", score_grade AS "score_grade: ScoreGrade", ex_score, miss_count,
                      source AS "source: Source", memo, updated_at
               FROM iidx_record WHERE account_id = ? AND chart_id = ?"#,
            account_id,
            input.chart_id
        );
        let current = current.fetch_optional(&mut *transaction).await?;
        let now = Timestamp::now();
        let current = current.unwrap_or_else(|| Record {
            chart_id: input.chart_id.clone(),
            lamp: Lamp::NoPlay,
            score_grade: None,
            ex_score: None,
            miss_count: None,
            source: Source::Manual,
            memo: String::new(),
            updated_at: now,
        });
        let score_grade = input.score_grade.or_keep(current.score_grade);
        let is_result_changed = (current.lamp, current.score_grade) != (input.lamp, score_grade);
        let record = Record {
            lamp: input.lamp,
            score_grade,
            source: if is_result_changed { Source::Manual } else { current.source },
            memo: input.memo.clone().unwrap_or(current.memo),
            updated_at: now,
            ..current
        };
        sqlx::query!(
            "INSERT INTO iidx_record (account_id, chart_id, lamp, score_grade, source, memo, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE lamp = new.lamp, score_grade = new.score_grade, source = new.source, memo = new.memo,
                 updated_at = new.updated_at",
            account_id,
            record.chart_id,
            record.lamp,
            record.score_grade,
            record.source,
            record.memo,
            now
        )
        .execute(&mut *transaction)
        .await?;
        if is_result_changed {
            sqlx::query!(
                "INSERT INTO iidx_record_history (account_id, chart_id, lamp, score_grade, ex_score, miss_count, source, recorded_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                account_id,
                record.chart_id,
                record.lamp,
                record.score_grade,
                record.ex_score,
                record.miss_count,
                record.source,
                now
            )
            .execute(&mut *transaction)
            .await?;
        }
        note_change(&mut transaction, account_id, now).await?;
        transaction.commit().await?;
        Ok(Ok(record))
    }
}

/// Remembers when somebody last recorded something. The list of users is in that order.
pub async fn note_change(connection: &mut MySqlConnection, account_id: &str, now: Timestamp) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO iidx_record_revision (account_id, revision, updated_at) VALUES (?, 1, ?) AS new
         ON DUPLICATE KEY UPDATE revision = iidx_record_revision.revision + 1, updated_at = new.updated_at",
        account_id,
        now
    )
    .execute(connection)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::assert_agreed;

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("iidx.memoLength", MAX_MEMO_LENGTH);
    }
}
