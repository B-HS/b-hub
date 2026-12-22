use futures_util::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Metrics, MetricsToken};
use crate::time::Timestamp;

/// What an agent reports about its device.
pub struct Report {
    pub device_id: String,
    pub hostname: Option<String>,
    pub os: Option<String>,
    pub arch: Option<String>,
    pub agent_version: Option<String>,
    pub interval_seconds: Option<i32>,
    pub payload: Map<String, Value>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogDocument {
    token_id: i32,
    token_alias: String,
    device_id: String,
    hostname: Option<String>,
    os: Option<String>,
    arch: Option<String>,
    agent_version: Option<String>,
    payload: Document,
    received_at: DateTime,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRecord {
    token_id: i32,
    token_alias: String,
    device_id: String,
    hostname: Option<String>,
    os: Option<String>,
    arch: Option<String>,
    agent_version: Option<String>,
    payload: Value,
    received_at: Timestamp,
}

#[derive(Debug, Default)]
pub struct LogFilter {
    pub device_id: Option<String>,
    pub token_id: Option<i32>,
    pub from: Option<Timestamp>,
    pub to: Option<Timestamp>,
}

/// Asks for the history of one numeric field of the payload.
pub struct SeriesQuery {
    pub device_id: String,
    /// A path such as `cpu.cores.0.usage`.
    pub field: String,
    pub from: Option<Timestamp>,
    pub to: Option<Timestamp>,
    pub limit: u32,
}

#[derive(Debug, Serialize)]
pub struct Point {
    t: Timestamp,
    v: f64,
}

#[derive(Deserialize)]
struct PointDocument {
    t: DateTime,
    v: f64,
}

impl From<LogDocument> for LogRecord {
    fn from(document: LogDocument) -> Self {
        Self {
            token_id: document.token_id,
            token_alias: document.token_alias,
            device_id: document.device_id,
            hostname: document.hostname,
            os: document.os,
            arch: document.arch,
            agent_version: document.agent_version,
            payload: Bson::Document(document.payload).into_relaxed_extjson(),
            received_at: from_bson_date(document.received_at),
        }
    }
}

impl LogFilter {
    fn to_document(&self) -> Document {
        let mut filter = Document::new();
        if let Some(device_id) = self.device_id.as_ref().filter(|id| !id.is_empty()) {
            filter.insert("deviceId", device_id);
        }
        if let Some(token_id) = self.token_id {
            filter.insert("tokenId", token_id);
        }
        if let Some(period) = period(self.from, self.to) {
            filter.insert("receivedAt", period);
        }
        filter
    }
}

impl Metrics {
    /// Stores reports and returns how many there were.
    pub async fn ingest(&self, token: &MetricsToken, reports: Vec<Report>) -> mongodb::error::Result<usize> {
        let received_at = Timestamp::now();
        let documents = reports
            .iter()
            .map(|report| {
                Ok(LogDocument {
                    token_id: token.id,
                    token_alias: token.alias.clone(),
                    device_id: report.device_id.clone(),
                    hostname: report.hostname.clone(),
                    os: report.os.clone(),
                    arch: report.arch.clone(),
                    agent_version: report.agent_version.clone(),
                    payload: bson::to_document(&report.payload)?,
                    received_at: to_bson_date(received_at),
                })
            })
            .collect::<Result<Vec<_>, bson::ser::Error>>()?;

        let (inserted, ()) = tokio::try_join!(
            self.logs.insert_many(&documents).into_future(),
            self.update_devices(token, &reports, received_at)
        )?;
        Ok(inserted.inserted_ids.len())
    }

    pub async fn list(&self, filter: &LogFilter, limit: u32, offset: u32) -> mongodb::error::Result<(Vec<LogRecord>, u64)> {
        let filter = filter.to_document();
        let rows = async {
            let rows = self
                .logs
                .find(filter.clone())
                .sort(doc! { "receivedAt": -1 })
                .skip(u64::from(offset))
                .limit(i64::from(limit))
                .await?;
            rows.map_ok(LogRecord::from).try_collect().await
        };
        tokio::try_join!(rows, self.logs.count_documents(filter.clone()).into_future())
    }

    /// Returns the latest points in chronological order.
    pub async fn series(&self, query: &SeriesQuery) -> mongodb::error::Result<Vec<Point>> {
        let documents = self.logs.aggregate(series_pipeline(query)).with_type::<PointDocument>().await?;
        let mut points: Vec<_> = documents
            .map_ok(|point| Point {
                t: from_bson_date(point.t),
                v: point.v,
            })
            .try_collect()
            .await?;
        points.reverse();
        Ok(points)
    }
}

fn series_pipeline(query: &SeriesQuery) -> Vec<Document> {
    let mut filter = doc! { "deviceId": &query.device_id, format!("payload.{}", query.field): { "$type": "number" } };
    if let Some(period) = period(query.from, query.to) {
        filter.insert("receivedAt", period);
    }
    let segments: Vec<_> = query.field.split('.').collect();
    vec![
        doc! { "$match": filter },
        doc! { "$sort": { "receivedAt": -1 } },
        doc! { "$limit": i64::from(query.limit) },
        doc! { "$project": { "_id": 0, "t": "$receivedAt", "v": { "$toDouble": value_at("$payload", &segments, 0) } } },
    ]
}

/// Builds an expression for the value at a path. A numeric segment is an index in arrays and a key in objects.
fn value_at(base: &str, segments: &[&str], depth: usize) -> Bson {
    let is_index = |segment: &&str| segment.parse::<i32>().is_ok_and(|index| index.to_string() == *segment);
    let Some(position) = segments.iter().position(is_index) else {
        return join(base, segments).into();
    };
    let parent = join(base, &segments[..position]);
    let index: i32 = segments[position].parse().unwrap_or_default();
    let element = format!("e{depth}");
    let rest = value_at(&format!("$${element}"), &segments[position + 1..], depth + 1);
    let selected = doc! { "$cond": [
        { "$isArray": &parent },
        { "$arrayElemAt": [&parent, index] },
        format!("{parent}.{index}"),
    ] };
    doc! { "$let": { "vars": { element: selected }, "in": rest } }.into()
}

fn join(base: &str, segments: &[&str]) -> String {
    segments.iter().fold(base.to_owned(), |path, segment| format!("{path}.{segment}"))
}

fn period(from: Option<Timestamp>, to: Option<Timestamp>) -> Option<Document> {
    let mut period = Document::new();
    if let Some(from) = from {
        period.insert("$gte", to_bson_date(from));
    }
    if let Some(to) = to {
        period.insert("$lte", to_bson_date(to));
    }
    (!period.is_empty()).then_some(period)
}

pub(super) fn to_bson_date(timestamp: Timestamp) -> DateTime {
    DateTime::from_millis(timestamp.millis())
}

pub(super) fn from_bson_date(date: DateTime) -> Timestamp {
    Timestamp::from_millis(date.timestamp_millis()).expect("stored dates are written by this server")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_plain_paths_directly() {
        assert_eq!(value_at("$payload", &["cpu", "usage"], 0), Bson::from("$payload.cpu.usage"));
    }

    #[test]
    fn reads_numeric_segments_from_arrays_or_objects() {
        let expected = doc! { "$let": {
            "vars": { "e0": { "$cond": [
                { "$isArray": "$payload.disks" },
                { "$arrayElemAt": ["$payload.disks", 1] },
                "$payload.disks.1",
            ] } },
            "in": "$$e0.used",
        } };
        assert_eq!(value_at("$payload", &["disks", "1", "used"], 0), Bson::from(expected));
        assert_eq!(value_at("$payload", &["disks", "01"], 0), Bson::from("$payload.disks.01"));
    }
}
