use std::{collections::HashSet, io::Write, time::Duration};

use chrono::{NaiveDate, NaiveTime, TimeDelta};
use flate2::{Compression, write::GzEncoder};
use futures_util::TryStreamExt;
use serde::Serialize;
use serde_json::Value;
use sqlx::types::Json;
use tokio::time::Instant;

use super::{Metrics, log::LogRecord};
use crate::{error::Result, time::Timestamp};

/// Reports stay in the database this long before they move to object storage.
const HOT_RETENTION: TimeDelta = TimeDelta::days(7);
const MAX_DAYS_PER_RUN: usize = 3;
const TIME_BUDGET: Duration = Duration::from_secs(200);
/// A deletion never holds locks on more rows than this.
const BATCH_SIZE: u64 = 1000;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Archived {
    cutoff: Timestamp,
    archived: Vec<ArchivedDay>,
    total_archived: u64,
    total_deleted: u64,
}

#[derive(Debug, Serialize)]
struct ArchivedDay {
    day: NaiveDate,
    count: u64,
    deleted: u64,
}

impl Archived {
    fn new(cutoff: Timestamp, archived: Vec<ArchivedDay>) -> Self {
        Self {
            cutoff,
            total_archived: archived.iter().map(|day| day.count).sum(),
            total_deleted: archived.iter().map(|day| day.deleted).sum(),
            archived,
        }
    }
}

impl Metrics {
    /// Moves the oldest days of reports to object storage, a few at a time.
    pub async fn archive(&self) -> Result<Archived> {
        let started_at = Instant::now();
        let cutoff = cutoff();
        let mut archived = Vec::new();
        for (day, _) in self.days_before(cutoff).await?.into_iter().take(MAX_DAYS_PER_RUN) {
            if started_at.elapsed() >= TIME_BUDGET {
                break;
            }
            archived.push(self.archive_day(day).await?);
        }
        Ok(Archived::new(cutoff, archived))
    }

    /// Tells what archiving comes to in the end. Nothing is moved.
    pub async fn preview_archive(&self) -> Result<Archived> {
        let cutoff = cutoff();
        let days = self.days_before(cutoff).await?.into_iter();
        let archived = days.map(|(day, count)| ArchivedDay {
            day,
            count,
            deleted: count,
        });
        Ok(Archived::new(cutoff, archived.collect()))
    }

    /// Every day that has reports from before the cutoff, and how many.
    async fn days_before(&self, cutoff: Timestamp) -> sqlx::Result<Vec<(NaiveDate, u64)>> {
        let days = sqlx::query!(
            r#"SELECT DATE(received_at) AS "day!: NaiveDate", COUNT(*) AS count FROM metrics_log WHERE received_at < ? GROUP BY 1 ORDER BY 1"#,
            cutoff
        )
        .fetch_all(&self.database)
        .await?;
        Ok(days.into_iter().map(|row| (row.day, row.count.unsigned_abs())).collect())
    }

    async fn archive_day(&self, day: NaiveDate) -> Result<ArchivedDay> {
        let (count, lines) = self.compressed_lines(day).await?;

        let prefix = format!("metrics-archive/{day}/");
        let used: HashSet<_> = self.storage.list_keys(&prefix).await?.into_iter().collect();
        let key = (0..=used.len())
            .map(|part| format!("{prefix}{part}.jsonl.gz"))
            .find(|key| !used.contains(key))
            .expect("there is one more part number than objects");
        self.storage.upload(&key, lines, "application/gzip").await?;

        let deleted = self.delete_day(day).await?;
        if deleted != count {
            tracing::error!(%day, count, deleted, "deleted a different number of reports than were archived");
        }
        Ok(ArchivedDay { day, count, deleted })
    }

    /// Compresses reports while reading them, so that a whole day never has to fit in memory.
    async fn compressed_lines(&self, day: NaiveDate) -> Result<(u64, Vec<u8>)> {
        let (start, end) = period(day);
        let mut reports = sqlx::query_as!(
            LogRecord,
            r#"SELECT token_id, token_alias, device_id, hostname, os, arch, agent_version, payload AS "payload: Json<Value>", received_at
               FROM metrics_log WHERE received_at >= ? AND received_at < ? ORDER BY received_at, id"#,
            start,
            end
        )
        .fetch(&self.database);
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut count = 0;
        while let Some(report) = reports.try_next().await? {
            if count > 0 {
                encoder.write_all(b"\n")?;
            }
            serde_json::to_writer(&mut encoder, &report)?;
            count += 1;
        }
        Ok((count, encoder.finish()?))
    }

    async fn delete_day(&self, day: NaiveDate) -> sqlx::Result<u64> {
        let (start, end) = period(day);
        let mut deleted = 0;
        loop {
            let batch = sqlx::query!(
                "DELETE FROM metrics_log WHERE received_at >= ? AND received_at < ? LIMIT ?",
                start,
                end,
                BATCH_SIZE
            )
            .execute(&self.database)
            .await?
            .rows_affected();
            deleted += batch;
            if batch < BATCH_SIZE {
                return Ok(deleted);
            }
        }
    }
}

/// Reports from before this day move to object storage.
fn cutoff() -> Timestamp {
    midnight(Timestamp::now().utc().date_naive()) - HOT_RETENTION
}

/// When a day begins and when the next one does.
fn period(day: NaiveDate) -> (Timestamp, Timestamp) {
    let start = midnight(day);
    (start, start + TimeDelta::days(1))
}

fn midnight(day: NaiveDate) -> Timestamp {
    day.and_time(NaiveTime::MIN).and_utc().into()
}
