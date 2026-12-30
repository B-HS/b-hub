//! Counts what users use of the AI services. All parts of the hub count in one table, each for itself. Days are those of UTC.

use serde::Serialize;
use sqlx::{MySqlExecutor, MySqlPool};

use crate::time::Timestamp;

/// Who asks a service for a user. The names are stored.
#[derive(Clone, Copy, Debug, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum Consumer {
    /// The hub itself, which answers in the mail, the memos and on the pages for managing it.
    Hub,
    Trip,
    Rbms,
}

/// How much text a service has read and written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    /// The part of the input that the service remembered.
    pub cached_input: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub calls: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
}

pub fn day_of(instant: Timestamp) -> String {
    instant.utc().format("%Y-%m-%d").to_string()
}

/// What a user has used through one part of the hub, from one day to another.
pub async fn totals(database: &MySqlPool, user_id: &str, consumer: Consumer, from: &str, to: &str) -> sqlx::Result<Totals> {
    let totals = sqlx::query_as!(
        Totals,
        r#"SELECT CAST(COALESCE(SUM(calls), 0) AS SIGNED) AS "calls!", CAST(COALESCE(SUM(input_tokens), 0) AS SIGNED) AS "input_tokens!",
                  CAST(COALESCE(SUM(output_tokens), 0) AS SIGNED) AS "output_tokens!",
                  CAST(COALESCE(SUM(cached_input_tokens), 0) AS SIGNED) AS "cached_input_tokens!"
           FROM ai_usage WHERE user_id = ? AND consumer = ? AND day BETWEEN ? AND ?"#,
        user_id,
        <&str>::from(consumer),
        from,
        to
    );
    totals.fetch_one(database).await
}

/// Counts a call before it is made, unless there were as many as allowed on that day.
pub async fn count_call(database: &MySqlPool, user_id: &str, consumer: Consumer, day: &str, limit: i32) -> sqlx::Result<bool> {
    let consumer = <&str>::from(consumer);
    let insert = sqlx::query!(
        "INSERT IGNORE INTO ai_usage (user_id, day, consumer) VALUES (?, ?, ?)",
        user_id,
        day,
        consumer
    );
    insert.execute(database).await?;
    let update = sqlx::query!(
        "UPDATE ai_usage SET calls = calls + 1 WHERE user_id = ? AND day = ? AND consumer = ? AND calls < ?",
        user_id,
        day,
        consumer,
        limit
    );
    Ok(update.execute(database).await?.rows_affected() > 0)
}

/// Adds the tokens of an answer, with its call unless that has been counted before.
pub async fn add(
    executor: impl MySqlExecutor<'_>,
    user_id: &str,
    consumer: Consumer,
    day: &str,
    calls: i32,
    tokens: Tokens,
) -> sqlx::Result<()> {
    let stored = sqlx::query!(
        "INSERT INTO ai_usage (user_id, day, consumer, calls, input_tokens, output_tokens, cached_input_tokens) VALUES (?, ?, ?, ?, ?, ?, ?) AS new
         ON DUPLICATE KEY UPDATE calls = ai_usage.calls + new.calls, input_tokens = ai_usage.input_tokens + new.input_tokens,
            output_tokens = ai_usage.output_tokens + new.output_tokens,
            cached_input_tokens = ai_usage.cached_input_tokens + new.cached_input_tokens",
        user_id,
        day,
        <&str>::from(consumer),
        calls,
        tokens.input,
        tokens.output,
        tokens.cached_input
    );
    stored.execute(executor).await?;
    Ok(())
}
