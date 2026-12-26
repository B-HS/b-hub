use sqlx::query;

use crate::{
    time::Timestamp,
    trip::{Result, Trip, error::retry},
};

const WINDOW_MILLIS: i64 = 60 * MILLIS_PER_SECOND;
const MILLIS_PER_SECOND: i64 = 1000;
const MAX_READS: i32 = 60;
const MAX_WRITES: i32 = 20;

/// Requests that only read are counted apart from the others.
#[derive(Clone, Copy, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
enum Bucket {
    Read,
    Write,
}

/// How many requests a token has left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub limit: i32,
    pub remaining: i32,
    /// When counting begins anew, in seconds since the epoch.
    pub reset: i64,
    /// How many seconds a request that was one too many has to wait.
    pub retry_after: Option<i64>,
}

/// Counts parts of a second as a whole one.
fn seconds(millis: i64) -> i64 {
    (millis + MILLIS_PER_SECOND - 1).div_euclid(MILLIS_PER_SECOND)
}

impl Trip {
    /// Counts a request of a token. The numbers are in the database, so they also hold after the server was started again.
    pub async fn count_program_request(&self, token_id: &str, is_reading: bool) -> Result<Rate> {
        let (bucket, limit) = if is_reading {
            (Bucket::Read, MAX_READS)
        } else {
            (Bucket::Write, MAX_WRITES)
        };
        let now = Timestamp::now();
        retry(async || {
            let mut transaction = self.database().begin().await?;
            // Two first requests at once must not both begin to count, so the row is there before it is locked.
            query!(
                "INSERT INTO trip_developer_api_rate_limit (token_id, bucket, window_started_at, request_count, updated_at)
                 VALUES (?, ?, ?, 0, ?) ON DUPLICATE KEY UPDATE request_count = request_count",
                token_id,
                bucket,
                now,
                now
            )
            .execute(&mut *transaction)
            .await?;
            let row = query!(
                "SELECT window_started_at, request_count FROM trip_developer_api_rate_limit WHERE token_id = ? AND bucket = ? FOR UPDATE",
                token_id,
                bucket
            )
            .fetch_one(&mut *transaction)
            .await?;
            let is_over = now.millis() - row.window_started_at.millis() >= WINDOW_MILLIS;
            let (started_at, used) = if is_over {
                (now, 0)
            } else {
                (row.window_started_at, row.request_count)
            };
            let ends_at = started_at.millis() + WINDOW_MILLIS;
            let rate = Rate {
                limit,
                remaining: (limit - used - 1).max(0),
                reset: seconds(ends_at),
                retry_after: (used >= limit).then(|| seconds(ends_at - now.millis()).max(1)),
            };
            if rate.retry_after.is_none() {
                query!(
                    "UPDATE trip_developer_api_rate_limit SET window_started_at = ?, request_count = ?, updated_at = ?
                     WHERE token_id = ? AND bucket = ?",
                    started_at,
                    used + 1,
                    now,
                    token_id,
                    bucket
                )
                .execute(&mut *transaction)
                .await?;
            }
            transaction.commit().await?;
            Ok(rate)
        })
        .await
    }
}
