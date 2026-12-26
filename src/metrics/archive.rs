use std::{collections::HashSet, io::Write, time::Duration};

use chrono::{NaiveDate, NaiveTime, TimeDelta};
use flate2::{Compression, write::GzEncoder};
use futures_util::TryStreamExt;
use mongodb::bson::{Document, doc};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::{
    Metrics,
    log::{LogRecord, to_bson_date},
};
use crate::{error::Result, time::Timestamp};

/// Reports stay in the database this long before they move to object storage.
const HOT_RETENTION: TimeDelta = TimeDelta::days(7);
const MAX_DAYS_PER_RUN: usize = 3;
const TIME_BUDGET: Duration = Duration::from_secs(200);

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

#[derive(Deserialize)]
struct Day {
    #[serde(rename = "_id")]
    day: NaiveDate,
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
        let today = Timestamp::now().utc().date_naive();
        let cutoff = midnight(today) - HOT_RETENTION;

        let mut archived = Vec::new();
        for day in self.days_before(cutoff).await?.into_iter().take(MAX_DAYS_PER_RUN) {
            if started_at.elapsed() >= TIME_BUDGET {
                break;
            }
            archived.push(self.archive_day(day).await?);
        }
        Ok(Archived::new(cutoff, archived))
    }

    /// Tells what archiving comes to in the end. Nothing is moved.
    pub async fn preview_archive(&self) -> Result<Archived> {
        let cutoff = midnight(Timestamp::now().utc().date_naive()) - HOT_RETENTION;
        let mut archived = Vec::new();
        for day in self.days_before(cutoff).await? {
            let count = self.logs.count_documents(period(day)).await?;
            archived.push(ArchivedDay {
                day,
                count,
                deleted: count,
            });
        }
        Ok(Archived::new(cutoff, archived))
    }

    async fn days_before(&self, cutoff: Timestamp) -> mongodb::error::Result<Vec<NaiveDate>> {
        let pipeline = [
            doc! { "$match": { "receivedAt": { "$lt": to_bson_date(cutoff) } } },
            doc! { "$group": { "_id": { "$dateToString": { "format": "%Y-%m-%d", "date": "$receivedAt" } } } },
            doc! { "$sort": { "_id": 1 } },
        ];
        let days = self.logs.aggregate(pipeline).with_type::<Day>().await?;
        days.map_ok(|day| day.day).try_collect().await
    }

    async fn archive_day(&self, day: NaiveDate) -> Result<ArchivedDay> {
        let period = period(day);
        let (count, lines) = self.compressed_lines(period.clone()).await?;

        let prefix = format!("metrics-archive/{day}/");
        let used: HashSet<_> = self.storage.list_keys(&prefix).await?.into_iter().collect();
        let key = (0..=used.len())
            .map(|part| format!("{prefix}{part}.jsonl.gz"))
            .find(|key| !used.contains(key))
            .expect("there is one more part number than objects");
        self.storage.upload(&key, lines, "application/gzip").await?;

        let deleted = self.logs.delete_many(period).await?.deleted_count;
        if deleted != count {
            tracing::error!(%day, count, deleted, "deleted a different number of reports than were archived");
        }
        Ok(ArchivedDay { day, count, deleted })
    }

    /// Compresses reports while reading them, so that a whole day never has to fit in memory.
    async fn compressed_lines(&self, filter: Document) -> Result<(u64, Vec<u8>)> {
        let mut reports = self.logs.find(filter).sort(doc! { "receivedAt": 1 }).await?;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut count = 0;
        while let Some(report) = reports.try_next().await? {
            if count > 0 {
                encoder.write_all(b"\n")?;
            }
            serde_json::to_writer(&mut encoder, &LogRecord::from(report))?;
            count += 1;
        }
        Ok((count, encoder.finish()?))
    }
}

/// The reports of a day.
fn period(day: NaiveDate) -> Document {
    let start = midnight(day);
    doc! { "receivedAt": { "$gte": to_bson_date(start), "$lt": to_bson_date(start + TimeDelta::days(1)) } }
}

fn midnight(day: NaiveDate) -> Timestamp {
    day.and_time(NaiveTime::MIN).and_utc().into()
}
