use futures_util::TryStreamExt;
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::{FromRow, MySql, QueryBuilder, types::Json};

use super::{Metrics, MetricsToken, device::update_devices};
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

#[derive(Debug, FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRecord {
    pub(super) token_id: i32,
    pub(super) token_alias: String,
    pub(super) device_id: String,
    pub(super) hostname: Option<String>,
    pub(super) os: Option<String>,
    pub(super) arch: Option<String>,
    pub(super) agent_version: Option<String>,
    pub(super) payload: Json<Value>,
    pub(super) received_at: Timestamp,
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

/// A field of the payload, up to where the database can read it.
struct Field<'a> {
    /// The path of an object inside of others, as the database writes it.
    path: String,
    /// What comes after that. The first of these is an index in arrays and a key in objects, which no path of the database can say.
    rest: Vec<&'a str>,
}

impl LogFilter {
    fn push_to(&self, query: &mut QueryBuilder<MySql>) {
        query.push(" WHERE TRUE");
        if let Some(device_id) = self.device_id.as_ref().filter(|id| !id.is_empty()) {
            query.push(" AND device_id = ").push_bind(device_id.clone());
        }
        if let Some(token_id) = self.token_id {
            query.push(" AND token_id = ").push_bind(token_id);
        }
        push_period(query, self.from, self.to);
    }
}

impl<'a> Field<'a> {
    /// The segments only have letters, digits, `_` and `-`.
    fn new(field: &'a str) -> Self {
        let segments: Vec<_> = field.split('.').collect();
        // The payload itself is always an object.
        let keys = 1 + segments[1..].iter().take_while(|segment| index(segment).is_none()).count();
        Self {
            path: segments[..keys]
                .iter()
                .fold("$".to_owned(), |path, key| format!("{path}.\"{key}\"")),
            rest: segments[keys..].to_vec(),
        }
    }

    /// Reads the number out of what the database has found at the path.
    fn number(&self, found: &Value) -> Option<f64> {
        let place = self.rest.iter().try_fold(found, |value, segment| match value {
            Value::Array(items) => items.get(index(segment)?),
            Value::Object(fields) => fields.get(*segment),
            _ => None,
        });
        place?.as_f64()
    }
}

impl Metrics {
    /// Stores reports and returns how many there were.
    pub async fn ingest(&self, token: &MetricsToken, reports: Vec<Report>) -> sqlx::Result<usize> {
        let received_at = Timestamp::now();
        let mut query = QueryBuilder::new(
            "INSERT INTO metrics_log (token_id, token_alias, device_id, hostname, os, arch, agent_version, payload, received_at) ",
        );
        query.push_values(&reports, |mut row, report| {
            row.push_bind(token.id)
                .push_bind(&token.alias)
                .push_bind(&report.device_id)
                .push_bind(&report.hostname)
                .push_bind(&report.os)
                .push_bind(&report.arch)
                .push_bind(&report.agent_version)
                .push_bind(Json(&report.payload))
                .push_bind(received_at);
        });

        let mut transaction = self.database.begin().await?;
        query.build().execute(&mut *transaction).await?;
        update_devices(&mut transaction, token, &reports, received_at).await?;
        transaction.commit().await?;
        Ok(reports.len())
    }

    pub async fn list(&self, filter: &LogFilter, limit: u32, offset: u32) -> sqlx::Result<(Vec<LogRecord>, i64)> {
        let mut rows = QueryBuilder::new(
            "SELECT token_id, token_alias, device_id, hostname, os, arch, agent_version, payload, received_at FROM metrics_log",
        );
        filter.push_to(&mut rows);
        rows.push(" ORDER BY received_at DESC, id DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);

        let mut total = QueryBuilder::new("SELECT COUNT(*) FROM metrics_log");
        filter.push_to(&mut total);

        tokio::try_join!(
            rows.build_query_as().fetch_all(&self.database),
            total.build_query_scalar().fetch_one(&self.database)
        )
    }

    /// Returns the latest points in chronological order. Reports without a number in the field are left out.
    pub async fn series(&self, query: &SeriesQuery) -> sqlx::Result<Vec<Point>> {
        let field = Field::new(&query.field);
        let limit = usize::try_from(query.limit).unwrap_or(usize::MAX);

        let mut found = QueryBuilder::new("SELECT received_at, JSON_EXTRACT(payload, ");
        found
            .push_bind(field.path.clone())
            .push(") AS found FROM metrics_log WHERE device_id = ");
        found.push_bind(query.device_id.clone());
        push_period(&mut found, query.from, query.to);
        found.push(" HAVING found IS NOT NULL ORDER BY received_at DESC, id DESC");

        let mut found = found.build_query_as::<(Timestamp, Json<Value>)>().fetch(&self.database);
        let mut points = Vec::new();
        while points.len() < limit {
            let Some((t, Json(value))) = found.try_next().await? else { break };
            points.extend(field.number(&value).map(|v| Point { t, v }));
        }
        points.reverse();
        Ok(points)
    }
}

/// The number that a segment stands for in an array.
fn index(segment: &str) -> Option<usize> {
    segment.parse::<usize>().ok().filter(|index| index.to_string() == segment)
}

fn push_period(query: &mut QueryBuilder<MySql>, from: Option<Timestamp>, to: Option<Timestamp>) {
    if let Some(from) = from {
        query.push(" AND received_at >= ").push_bind(from);
    }
    if let Some(to) = to {
        query.push(" AND received_at <= ").push_bind(to);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(field: &str, payload: &Value) -> Option<f64> {
        let field = Field::new(field);
        let found = field
            .path
            .split('.')
            .skip(1)
            .try_fold(payload, |value, key| value.get(key.trim_matches('"')))?;
        field.number(found)
    }

    #[test]
    fn leaves_plain_paths_to_the_database() {
        let field = Field::new("cpu.load-1.per_core");
        assert_eq!(field.path, r#"$."cpu"."load-1"."per_core""#);
        assert_eq!(field.rest, Vec::<&str>::new());
        let field = Field::new("disks.1.used.0");
        assert_eq!((field.path.as_str(), field.rest), (r#"$."disks""#, vec!["1", "used", "0"]));
        assert_eq!(Field::new("0.1").path, r#"$."0""#);
    }

    #[test]
    fn reads_numeric_segments_from_arrays_or_objects() {
        let payload = json!({
            "cpu": { "usage": 12.5, "name": "M4", "none": null },
            "disks": [{ "used": 1 }, { "used": [7, 8] }],
            "fans": { "0": { "rpm": 1200 }, "01": 3 },
        });
        for (field, number) in [
            ("cpu.usage", Some(12.5)),
            ("cpu.name", None),
            ("cpu.none", None),
            ("cpu", None),
            ("disks.0.used", Some(1.0)),
            ("disks.1.used.1", Some(8.0)),
            ("disks.1.used", None),
            ("disks.2.used", None),
            ("disks.01.used", None),
            ("disks.used", None),
            ("fans.0.rpm", Some(1200.0)),
            ("fans.01", Some(3.0)),
        ] {
            assert_eq!(read(field, &payload), number, "{field}");
        }
    }
}
