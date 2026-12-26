use chrono::TimeDelta;
use serde::Serialize;
use tokio::time::Instant;

use super::{Logs, Severity};
use crate::time::Timestamp;

const INFO_RETENTION: TimeDelta = TimeDelta::days(7);
const WARN_RETENTION: TimeDelta = TimeDelta::days(30);
const ERROR_RETENTION: TimeDelta = TimeDelta::days(180);
const REQUEST_RETENTION: TimeDelta = TimeDelta::days(90);
const SYNC_SESSION_RETENTION: TimeDelta = TimeDelta::days(30);
const BATCH_SIZE: u64 = 1000;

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

/// What to do with rows that are no longer needed.
#[derive(Clone, Copy, Debug)]
pub enum Purge {
    /// Deletes until this time. What is left of a kind is deleted by the next purge.
    Delete { until: Instant },
    /// Tells how many there are, however many of them one purge can delete.
    Count,
}

/// Deletes in batches so that a purge never holds locks on many rows at once.
macro_rules! purge {
    ($purge:expr, $database:expr, $rows:literal, $($argument:expr),+) => {
        match $purge {
            Purge::Delete { until } => {
                let mut deleted = 0;
                loop {
                    let batch = sqlx::query!("DELETE FROM " + $rows + " LIMIT ?", $($argument,)+ BATCH_SIZE)
                        .execute($database)
                        .await?
                        .rows_affected();
                    deleted += batch;
                    if batch < BATCH_SIZE || Instant::now() >= until {
                        break;
                    }
                }
                deleted
            }
            Purge::Count => sqlx::query_scalar!("SELECT COUNT(*) FROM " + $rows, $($argument),+)
                .fetch_one($database)
                .await?
                .unsigned_abs(),
        }
    };
}

impl Purge {
    /// Whether there was no time to look for more, so that some may be left.
    pub fn is_out_of_time(self) -> bool {
        matches!(self, Self::Delete { until } if Instant::now() >= until)
    }
}

impl Logs {
    /// Deletes events that outlived the retention of their severity.
    pub async fn purge_events(&self, purge: Purge) -> sqlx::Result<PurgedEvents> {
        let now = Timestamp::now();
        let (warn, error) = (Severity::Warn as i16, Severity::Error as i16);
        Ok(PurgedEvents {
            info_deleted: self.purge_severities(purge, now - INFO_RETENTION, i16::MIN, warn - 1).await?,
            warn_deleted: self.purge_severities(purge, now - WARN_RETENTION, warn, error - 1).await?,
            error_deleted: self.purge_severities(purge, now - ERROR_RETENTION, error, i16::MAX).await?,
        })
    }

    /// Deletes request logs and finished synchronization records that are no longer needed.
    pub async fn purge_records(&self, purge: Purge) -> sqlx::Result<PurgedRecords> {
        let now = Timestamp::now();
        let requests_before = now - REQUEST_RETENTION;
        Ok(PurgedRecords {
            request_log_deleted: purge!(purge, &self.database, "api_request_log WHERE created_at < ?", requests_before),
            weather_api_log_deleted: purge!(purge, &self.database, "weather_api_log WHERE created_at < ?", requests_before),
            mail_sync_log_deleted: purge!(purge, &self.database, "mail_sync_logs WHERE created_at < ?", requests_before),
            mail_sync_session_deleted: purge!(
                purge,
                &self.database,
                "mail_sync_sessions WHERE completed_at < ?",
                now - SYNC_SESSION_RETENTION
            ),
        })
    }

    async fn purge_severities(&self, purge: Purge, before: Timestamp, min: i16, max: i16) -> sqlx::Result<u64> {
        Ok(purge!(
            purge,
            &self.database,
            "log_events WHERE created_at < ? AND severity BETWEEN ? AND ?",
            before,
            min,
            max
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::testing::TestServer;

    #[tokio::test]
    async fn deletes_everything_unless_time_runs_out() {
        let server = TestServer::start("logs_purge").await;
        let rows = "
            INSERT INTO api_request_log (method, path, status_code, created_at)
            WITH RECURSIVE n AS (SELECT 1 AS i UNION ALL SELECT i + 1 FROM n WHERE i < 60)
            SELECT 'GET', '/', 200, NOW() - INTERVAL 91 DAY FROM n AS a, n AS b
        ";
        sqlx::query(rows).execute(&server.database).await.unwrap();
        let late = Purge::Delete { until: Instant::now() };
        assert_eq!(server.state.logs.purge_records(late).await.unwrap().request_log_deleted, BATCH_SIZE);
        assert!(late.is_out_of_time());
        let purge = Purge::Delete {
            until: Instant::now() + Duration::from_mins(1),
        };
        assert_eq!(server.state.logs.purge_records(purge).await.unwrap().request_log_deleted, 2600);
        assert!(!purge.is_out_of_time());
        server.stop().await;
    }
}
