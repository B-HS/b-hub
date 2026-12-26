use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, MySql, QueryBuilder};

use super::Logs;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// The start of the hour of a record. Time zones that are whole hours apart from UTC agree on where hours begin.
pub(super) const HOUR: &str = "DATE_FORMAT(created_at, '%Y-%m-%dT%H:00:00.000Z')";

#[derive(Clone, Copy, Debug)]
#[repr(i16)]
pub enum Severity {
    Debug = 10,
    Info = 20,
    Warn = 30,
    Error = 40,
    Fatal = 50,
}

#[derive(Clone, Debug, Default)]
pub struct NewLogEvent {
    pub service: String,
    pub error_code: String,
    pub error_description: Option<String>,
    pub severity: i16,
    pub category: Option<String>,
    pub device_id: Option<String>,
    pub firmware_version: Option<String>,
    pub source: Option<String>,
    pub correlation_id: Option<String>,
    pub session_id: Option<String>,
    pub retry_count: Option<i16>,
    pub occurred_at: Option<Timestamp>,
    pub details: Option<Value>,
    pub ingest_ip: Option<String>,
}

#[derive(Debug, FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEvent {
    id: i64,
    service: String,
    error_code: String,
    error_description: Option<String>,
    severity: i16,
    category: Option<String>,
    device_id: Option<String>,
    firmware_version: Option<String>,
    source: Option<String>,
    correlation_id: Option<String>,
    session_id: Option<String>,
    retry_count: Option<i16>,
    occurred_at: Option<Timestamp>,
    resolved_at: Option<Timestamp>,
    details: Option<Value>,
    ingest_ip: Option<String>,
    created_at: Timestamp,
}

#[derive(Debug, Default)]
pub struct EventFilter {
    pub service: Option<String>,
    pub min_severity: Option<i32>,
    pub category: Option<String>,
    pub device_id: Option<String>,
    pub error_code: Option<String>,
    pub correlation_id: Option<String>,
    pub source: Option<String>,
    /// A part of the path of the failed request.
    pub path: Option<String>,
    /// Who made the failed request.
    pub user_id: Option<String>,
    pub is_resolved: bool,
    pub is_unresolved: bool,
    pub from: Option<Timestamp>,
    pub to: Option<Timestamp>,
}

impl EventFilter {
    fn push_to(&self, query: &mut QueryBuilder<MySql>) {
        query.push(" WHERE TRUE");
        let texts = [
            (" AND service = ", &self.service),
            (" AND category = ", &self.category),
            (" AND device_id = ", &self.device_id),
            (" AND error_code = ", &self.error_code),
            (" AND correlation_id = ", &self.correlation_id),
            (" AND source = ", &self.source),
            (" AND JSON_UNQUOTE(JSON_EXTRACT(details, '$.userId')) = ", &self.user_id),
        ];
        for (condition, value) in texts {
            if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
                query.push(condition).push_bind(value.clone());
            }
        }
        if let Some(path) = self.path.as_ref().filter(|path| !path.is_empty()) {
            query
                .push(" AND LOCATE(")
                .push_bind(path.clone())
                .push(", JSON_UNQUOTE(JSON_EXTRACT(details, '$.path'))) > 0");
        }
        if let Some(severity) = self.min_severity {
            query.push(" AND severity >= ").push_bind(severity);
        }
        if self.is_resolved {
            query.push(" AND resolved_at IS NOT NULL");
        }
        if self.is_unresolved {
            query.push(" AND resolved_at IS NULL");
        }
        if let Some(from) = self.from {
            query.push(" AND created_at >= ").push_bind(from);
        }
        if let Some(to) = self.to {
            query.push(" AND created_at <= ").push_bind(to);
        }
    }
}

/// What events have in common that are counted together.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventGroup {
    Hour,
    Service,
    ErrorCode,
}

impl EventGroup {
    fn key(self) -> &'static str {
        match self {
            Self::Hour => HOUR,
            Self::Service => "service",
            Self::ErrorCode => "error_code",
        }
    }

    /// Hours follow each other. Of everything else, what happens most comes first.
    fn order(self) -> &'static str {
        match self {
            Self::Hour => "group_key",
            Self::Service | Self::ErrorCode => "count DESC, group_key",
        }
    }
}

#[derive(Debug, FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventCount {
    #[sqlx(rename = "group_key")]
    key: String,
    count: i64,
    error_count: i64,
    first_at: Timestamp,
    last_at: Timestamp,
}

impl Logs {
    pub async fn record(&self, event: NewLogEvent) -> sqlx::Result<u64> {
        let inserted = self.insert(std::slice::from_ref(&event)).await?;
        self.alert(vec![event]);
        Ok(inserted)
    }

    pub async fn record_all(&self, events: Vec<NewLogEvent>) -> sqlx::Result<()> {
        self.insert(&events).await?;
        self.alert(events);
        Ok(())
    }

    pub async fn list(&self, filter: &EventFilter, limit: u32, offset: u32) -> sqlx::Result<(Vec<LogEvent>, i64)> {
        let mut rows = QueryBuilder::new("SELECT * FROM log_events");
        filter.push_to(&mut rows);
        rows.push(" ORDER BY created_at DESC, id DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);

        let mut total = QueryBuilder::new("SELECT COUNT(*) FROM log_events");
        filter.push_to(&mut total);

        tokio::try_join!(
            rows.build_query_as().fetch_all(&self.database),
            total.build_query_scalar().fetch_one(&self.database)
        )
    }

    pub async fn event(&self, id: i64) -> Result<LogEvent> {
        sqlx::query_as!(
            LogEvent,
            "
            SELECT id, service, error_code, error_description, severity, category, device_id, firmware_version, source, correlation_id,
                   session_id, retry_count, occurred_at, resolved_at, details, ingest_ip, created_at
            FROM log_events
            WHERE id = ?
            ",
            id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::LogEventNotFound)
    }

    pub async fn count(&self, group: EventGroup, filter: &EventFilter) -> sqlx::Result<Vec<EventCount>> {
        let mut query = QueryBuilder::new("SELECT ");
        query
            .push(group.key())
            .push(" AS group_key, COUNT(*) AS count, CAST(SUM(severity >= ")
            .push_bind(Severity::Error as i16)
            .push(") AS SIGNED) AS error_count, MIN(created_at) AS first_at, MAX(created_at) AS last_at FROM log_events");
        filter.push_to(&mut query);
        query.push(" GROUP BY group_key ORDER BY ").push(group.order());
        query.build_query_as().fetch_all(&self.database).await
    }

    /// Records an event without delaying the response it belongs to.
    pub fn record_later(&self, event: NewLogEvent) {
        let logs = self.clone();
        self.background
            .write("log event", async move { logs.record(event).await.map(drop) });
    }

    /// Returns whether the event exists.
    pub async fn resolve(&self, id: i64, resolved_at: Timestamp) -> sqlx::Result<bool> {
        let updated = sqlx::query!("UPDATE log_events SET resolved_at = ? WHERE id = ?", resolved_at, id)
            .execute(&self.database)
            .await?;
        Ok(updated.rows_affected() > 0)
    }

    /// Resolves events and returns how many of them were not resolved before.
    pub async fn resolve_all(&self, ids: &[i64]) -> sqlx::Result<u64> {
        let mut query = QueryBuilder::new("UPDATE log_events SET resolved_at = ");
        query.push_bind(Timestamp::now()).push(" WHERE resolved_at IS NULL AND id IN (");
        let mut list = query.separated(", ");
        for id in ids {
            list.push_bind(id);
        }
        query.push(")");
        Ok(query.build().execute(&self.database).await?.rows_affected())
    }

    /// Resolves the same error of a service up to a moment, and returns how many events were not resolved before.
    pub async fn resolve_kind(&self, service: &str, error_code: &str, before: Timestamp) -> sqlx::Result<u64> {
        let updated = sqlx::query!(
            "UPDATE log_events SET resolved_at = ? WHERE resolved_at IS NULL AND service = ? AND error_code = ? AND created_at <= ?",
            Timestamp::now(),
            service,
            error_code,
            before
        )
        .execute(&self.database)
        .await?;
        Ok(updated.rows_affected())
    }

    /// Takes back that an event was resolved. Returns whether the event exists.
    pub async fn reopen(&self, id: i64) -> sqlx::Result<bool> {
        let updated = sqlx::query!("UPDATE log_events SET resolved_at = NULL WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        Ok(updated.rows_affected() > 0)
    }

    async fn insert(&self, events: &[NewLogEvent]) -> sqlx::Result<u64> {
        // The default of the column drops the fraction of the second, so events would look older than they are.
        let created_at = Timestamp::now();
        let mut query = QueryBuilder::new(
            "INSERT INTO log_events (service, error_code, error_description, severity, category, device_id, firmware_version, \
             source, correlation_id, session_id, retry_count, occurred_at, details, ingest_ip, created_at) ",
        );
        query.push_values(events, |mut row, event| {
            row.push_bind(&event.service)
                .push_bind(&event.error_code)
                .push_bind(&event.error_description)
                .push_bind(event.severity)
                .push_bind(&event.category)
                .push_bind(&event.device_id)
                .push_bind(&event.firmware_version)
                .push_bind(&event.source)
                .push_bind(&event.correlation_id)
                .push_bind(&event.session_id)
                .push_bind(event.retry_count)
                .push_bind(event.occurred_at)
                .push_bind(&event.details)
                .push_bind(&event.ingest_ip)
                .push_bind(created_at);
        });
        Ok(query.build().execute(&self.database).await?.last_insert_id())
    }

    /// Sends alerts in the background so that recording an event never waits for Discord.
    fn alert(&self, events: Vec<NewLogEvent>) {
        let Some(alerter) = self.alerter.clone() else {
            return;
        };
        let severe: Vec<_> = events
            .into_iter()
            .filter(|event| event.severity >= Severity::Error as i16)
            .collect();
        if severe.is_empty() {
            return;
        }
        self.background.spawn("alerts", async move {
            for event in &severe {
                alerter.send(event).await;
            }
        });
    }
}
