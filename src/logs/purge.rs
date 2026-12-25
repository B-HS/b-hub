use chrono::TimeDelta;
use serde::Serialize;

use super::{Logs, Severity};
use crate::time::Timestamp;

const INFO_RETENTION: TimeDelta = TimeDelta::days(7);
const WARN_RETENTION: TimeDelta = TimeDelta::days(30);
const ERROR_RETENTION: TimeDelta = TimeDelta::days(180);
const REQUEST_RETENTION: TimeDelta = TimeDelta::days(90);
const SYNC_SESSION_RETENTION: TimeDelta = TimeDelta::days(30);
const BATCH_SIZE: u64 = 1000;
const MAX_BATCHES: u32 = 50;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgedEvents {
    info_deleted: u64,
    warn_deleted: u64,
    error_deleted: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgedRecords {
    request_log_deleted: u64,
    weather_api_log_deleted: u64,
    mail_sync_log_deleted: u64,
    mail_sync_session_deleted: u64,
}

/// Deletes in batches so that a purge never holds locks on many rows at once.
macro_rules! delete_in_batches {
    ($database:expr, $query:literal, $($argument:expr),+) => {{
        let mut deleted = 0;
        for _ in 0..MAX_BATCHES {
            let batch = sqlx::query!($query, $($argument,)+ BATCH_SIZE).execute($database).await?.rows_affected();
            deleted += batch;
            if batch < BATCH_SIZE {
                break;
            }
        }
        deleted
    }};
}

impl Logs {
    /// Deletes events that outlived the retention of their severity.
    pub async fn purge_events(&self) -> sqlx::Result<PurgedEvents> {
        let now = Timestamp::now();
        let below = |severity: Severity| severity as i16 - 1;
        Ok(PurgedEvents {
            info_deleted: self.delete_events(now - INFO_RETENTION, below(Severity::Warn)).await?,
            warn_deleted: self.delete_events(now - WARN_RETENTION, below(Severity::Error)).await?,
            error_deleted: self.delete_events(now - ERROR_RETENTION, i16::MAX).await?,
        })
    }

    /// Deletes request logs and finished synchronization records that are no longer needed.
    pub async fn purge_records(&self) -> sqlx::Result<PurgedRecords> {
        let now = Timestamp::now();
        let requests_before = now - REQUEST_RETENTION;
        Ok(PurgedRecords {
            request_log_deleted: delete_in_batches!(
                &self.database,
                "DELETE FROM api_request_log WHERE created_at < ? LIMIT ?",
                requests_before
            ),
            weather_api_log_deleted: delete_in_batches!(
                &self.database,
                "DELETE FROM weather_api_log WHERE created_at < ? LIMIT ?",
                requests_before
            ),
            mail_sync_log_deleted: delete_in_batches!(
                &self.database,
                "DELETE FROM mail_sync_logs WHERE created_at < ? LIMIT ?",
                requests_before
            ),
            mail_sync_session_deleted: delete_in_batches!(
                &self.database,
                "DELETE FROM mail_sync_sessions WHERE completed_at < ? LIMIT ?",
                now - SYNC_SESSION_RETENTION
            ),
        })
    }

    async fn delete_events(&self, before: Timestamp, max_severity: i16) -> sqlx::Result<u64> {
        Ok(delete_in_batches!(
            &self.database,
            "DELETE FROM log_events WHERE created_at < ? AND severity <= ? LIMIT ?",
            before,
            max_severity
        ))
    }
}
