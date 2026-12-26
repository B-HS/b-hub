//! Counts what players use of the AI services, and keeps them from using more than they may. Everything is counted in the database,
//! because several servers may run. Days are those of UTC.

use std::time::Duration;

use chrono::TimeDelta;
use serde::Serialize;

use super::{Ai, provider::Tokens, setting::EffectiveLimits};
use crate::{
    error::error_number,
    rbms::{
        error::{Code, RbmsError, Result},
        new_id,
    },
    time::Timestamp,
};

/// How long a slot stays taken if nobody gives it back because the server was stopped. No answer may take that long.
pub const SLOT_LIFETIME: Duration = Duration::from_mins(5);

/// The names are shown on the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum Reached {
    DailyCalls,
    MonthlyTokens,
    ConcurrentRuns,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub calls: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
}

#[derive(Debug, Serialize)]
pub struct Summary {
    day: String,
    month: String,
    today: Totals,
    this_month: Totals,
    limits: EffectiveLimits,
}

/// The right to ask a service once.
#[derive(Debug)]
pub struct Hold {
    account_id: String,
    slot: i32,
    run_id: String,
    day: String,
}

impl From<Reached> for RbmsError {
    fn from(limit: Reached) -> Self {
        Self::from(Code::AiUsageLimit).with_reason(<&str>::from(limit))
    }
}

fn day_of(instant: Timestamp) -> String {
    instant.utc().format("%Y-%m-%d").to_string()
}

fn month_of(instant: Timestamp) -> String {
    instant.utc().format("%Y-%m").to_string()
}

impl Ai {
    pub async fn usage(&self, account_id: &str, limits: EffectiveLimits, now: Timestamp) -> Result<Summary> {
        let (day, month) = (day_of(now), month_of(now));
        Ok(Summary {
            today: self.totals(account_id, &day, &day).await?,
            this_month: self.totals_of_month(account_id, &month).await?,
            day,
            month,
            limits,
        })
    }

    async fn totals_of_month(&self, account_id: &str, month: &str) -> Result<Totals> {
        self.totals(account_id, &format!("{month}-01"), &format!("{month}-31")).await
    }

    async fn totals(&self, account_id: &str, from: &str, to: &str) -> Result<Totals> {
        let totals = sqlx::query_as!(
            Totals,
            r#"SELECT CAST(COALESCE(SUM(calls), 0) AS SIGNED) AS "calls!", CAST(COALESCE(SUM(input_tokens), 0) AS SIGNED) AS "input_tokens!",
                      CAST(COALESCE(SUM(output_tokens), 0) AS SIGNED) AS "output_tokens!",
                      CAST(COALESCE(SUM(cached_input_tokens), 0) AS SIGNED) AS "cached_input_tokens!"
               FROM rbms_ai_usage WHERE account_id = ? AND day BETWEEN ? AND ?"#,
            account_id,
            from,
            to
        );
        Ok(totals.fetch_one(&self.database).await?)
    }

    /// Takes one of the slots of a player and one of their calls for today, or tells which limit is reached. Nothing is used up then.
    pub(super) async fn reserve(&self, account_id: &str, limits: EffectiveLimits, now: Timestamp) -> Result<Hold> {
        if let Some(limit) = limits.monthly_token_limit {
            let month = self.totals_of_month(account_id, &month_of(now)).await?;
            if month.input_tokens + month.output_tokens >= limit {
                return Err(Reached::MonthlyTokens.into());
            }
        }
        let mut hold = Hold {
            account_id: account_id.to_owned(),
            slot: 0,
            run_id: new_id("run_"),
            day: day_of(now),
        };
        while !self.take_slot(&hold, now).await? {
            hold.slot += 1;
            if hold.slot >= limits.concurrent_runs {
                return Err(Reached::ConcurrentRuns.into());
            }
        }
        match self.count_call(&hold, limits.daily_calls).await {
            Ok(true) => Ok(hold),
            counted => {
                self.release(&hold).await;
                Err(counted.err().map_or_else(|| Reached::DailyCalls.into(), RbmsError::from))
            }
        }
    }

    /// Takes a slot that is free, or that somebody has kept for too long.
    async fn take_slot(&self, hold: &Hold, now: Timestamp) -> sqlx::Result<bool> {
        let lifetime = TimeDelta::from_std(SLOT_LIFETIME).expect("the time is short");
        let expires_at = (now + lifetime).millis();
        let insert = sqlx::query!(
            "INSERT IGNORE INTO rbms_ai_inflight (account_id, slot, run_id, expires_at) VALUES (?, ?, ?, ?)",
            hold.account_id,
            hold.slot,
            hold.run_id,
            expires_at
        );
        if insert.execute(&self.database).await?.rows_affected() > 0 {
            return Ok(true);
        }
        let update = sqlx::query!(
            "UPDATE rbms_ai_inflight SET run_id = ?, expires_at = ? WHERE account_id = ? AND slot = ? AND expires_at <= ?",
            hold.run_id,
            expires_at,
            hold.account_id,
            hold.slot,
            now.millis()
        );
        Ok(update.execute(&self.database).await?.rows_affected() > 0)
    }

    async fn count_call(&self, hold: &Hold, limit: i32) -> sqlx::Result<bool> {
        let insert = sqlx::query!(
            "INSERT IGNORE INTO rbms_ai_usage (account_id, day) VALUES (?, ?)",
            hold.account_id,
            hold.day
        );
        insert.execute(&self.database).await?;
        let update = sqlx::query!(
            "UPDATE rbms_ai_usage SET calls = calls + 1 WHERE account_id = ? AND day = ? AND calls < ?",
            hold.account_id,
            hold.day,
            limit
        );
        Ok(update.execute(&self.database).await?.rows_affected() > 0)
    }

    pub(super) async fn count_tokens(&self, hold: &Hold, tokens: Tokens) -> Result<()> {
        let stored = sqlx::query!(
            "INSERT INTO rbms_ai_usage (account_id, day, input_tokens, output_tokens, cached_input_tokens) VALUES (?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE input_tokens = rbms_ai_usage.input_tokens + new.input_tokens,
                output_tokens = rbms_ai_usage.output_tokens + new.output_tokens,
                cached_input_tokens = rbms_ai_usage.cached_input_tokens + new.cached_input_tokens",
            hold.account_id,
            hold.day,
            tokens.input,
            tokens.output,
            tokens.cached_input
        );
        stored.execute(&self.database).await?;
        Ok(())
    }

    /// Gives a slot back, unless somebody else has it by now. It becomes free on its own if this fails.
    pub(super) async fn release(&self, hold: &Hold) {
        let delete = sqlx::query!(
            "DELETE FROM rbms_ai_inflight WHERE account_id = ? AND slot = ? AND run_id = ?",
            hold.account_id,
            hold.slot,
            hold.run_id
        );
        if let Err(error) = delete.execute(&self.database).await {
            tracing::warn!(number = error_number(&error), "a slot for the AI could not be given back");
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::future::join_all;

    use super::*;
    use crate::rbms::testing::GameServer;

    const OWNER: &str = "rbms-user-owner";
    const LIMITS: EffectiveLimits = EffectiveLimits {
        daily_calls: 3,
        concurrent_runs: 1,
        monthly_token_limit: None,
    };

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn reason(result: Result<Hold>) -> String {
        format!("{:?}", result.unwrap_err())
    }

    async fn slots(server: &GameServer) -> i64 {
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_ai_inflight");
        count.fetch_one(server.database()).await.unwrap()
    }

    #[tokio::test]
    async fn counts_calls_and_tokens_for_each_day() {
        let server = GameServer::start("rbms_ai_usage").await;
        let ai = &server.rbms().ai;
        let evening = at("2026-09-30T23:59:00Z");
        for _ in 0..LIMITS.daily_calls {
            let hold = ai.reserve(OWNER, LIMITS, evening).await.unwrap();
            let tokens = Tokens {
                input: 120,
                output: 40,
                cached_input: 20,
            };
            ai.count_tokens(&hold, tokens).await.unwrap();
            ai.release(&hold).await;
        }
        assert!(reason(ai.reserve(OWNER, LIMITS, evening).await).contains("daily_calls"));
        assert_eq!(slots(&server).await, 0);

        let morning = at("2026-10-01T00:01:00Z");
        let hold = ai.reserve(OWNER, LIMITS, morning).await.unwrap();
        ai.release(&hold).await;
        let summary = ai.usage(OWNER, LIMITS, morning).await.unwrap();
        let expected = serde_json::json!({
            "day": "2026-10-01",
            "month": "2026-10",
            "today": { "calls": 1, "input_tokens": 0, "output_tokens": 0, "cached_input_tokens": 0 },
            "this_month": { "calls": 1, "input_tokens": 0, "output_tokens": 0, "cached_input_tokens": 0 },
            "limits": { "daily_calls": 3, "concurrent_runs": 1, "monthly_token_limit": null },
        });
        assert_eq!(serde_json::to_value(summary).unwrap(), expected);

        let limited = |limit| EffectiveLimits {
            daily_calls: 10,
            monthly_token_limit: Some(limit),
            ..LIMITS
        };
        // The part of the input that the service remembered counts only once.
        assert!(reason(ai.reserve(OWNER, limited(480), evening).await).contains("monthly_tokens"));
        assert!(ai.reserve(OWNER, limited(481), evening).await.is_ok());
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_to_the_limits_when_requests_arrive_together() {
        let server = GameServer::start("rbms_ai_race").await;
        let ai = &server.rbms().ai;
        let now = at("2026-10-19T12:00:00Z");
        let results = join_all((0..8).map(|_| ai.reserve(OWNER, LIMITS, now))).await;
        let (holds, refused): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
        assert_eq!((holds.len(), refused.len()), (1, 7));
        assert!(refused.into_iter().all(|result| reason(result).contains("concurrent_runs")));
        for hold in holds {
            ai.release(&hold.unwrap()).await;
        }

        let many = EffectiveLimits {
            concurrent_runs: 8,
            ..LIMITS
        };
        let results = join_all((0..8).map(|_| ai.reserve("rbms-user-free", many, now))).await;
        let holds: Vec<_> = results.into_iter().filter_map(Result::ok).collect();
        assert_eq!(holds.len(), 3);
        for hold in &holds {
            ai.release(hold).await;
        }
        assert_eq!(slots(&server).await, 0);
        assert_eq!(ai.usage("rbms-user-free", many, now).await.unwrap().today.calls, 3);
        server.stop().await;
    }

    #[tokio::test]
    async fn frees_a_slot_that_was_never_given_back() {
        let server = GameServer::start("rbms_ai_slot").await;
        let ai = &server.rbms().ai;
        let now = at("2026-10-19T12:00:00Z");
        let lifetime = TimeDelta::from_std(SLOT_LIFETIME).unwrap();
        let stale = ai.reserve(OWNER, LIMITS, now).await.unwrap();
        let almost = now + lifetime - TimeDelta::milliseconds(1);
        assert!(reason(ai.reserve(OWNER, LIMITS, almost).await).contains("concurrent_runs"));
        let fresh = ai.reserve(OWNER, LIMITS, now + lifetime).await.unwrap();
        // Whoever comes late does not free what is somebody else's by now.
        ai.release(&stale).await;
        assert_eq!(slots(&server).await, 1);
        ai.release(&fresh).await;
        assert_eq!(slots(&server).await, 0);
        server.stop().await;
    }
}
