use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    routing::{delete, get, patch, post},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    extract::{DeviceKey, ForwardedFor, Id, Permitted, Scheduler, ValidJson, ValidQuery},
    logs::{DeviceKeySummary, EventFilter, LogEvent, Logs, NewLogEvent, PurgedEvents, PurgedRecords, Severity},
    response::{Page, Success},
    time::Timestamp,
};

const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_BATCH_EVENTS: usize = 50;
const DEVICE_SOURCE: &str = "device";
const DEFAULT_LIST_LIMIT: u32 = 100;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(ingest))
        .route("/batch", post(ingest_batch))
        .route("/purge", get(purge_on_schedule).post(purge))
        .route("/{id}/resolve", patch(resolve))
        .route("/device-keys", get(list_device_keys).post(create_device_key))
        .route("/device-keys/{id}", delete(revoke_device_key))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum SeverityInput {
    Name(SeverityName),
    Level(i16),
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum SeverityName {
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
}

impl SeverityInput {
    fn level(self) -> i16 {
        match self {
            Self::Level(level) => level,
            Self::Name(SeverityName::Debug) => Severity::Debug as i16,
            Self::Name(SeverityName::Info) => Severity::Info as i16,
            Self::Name(SeverityName::Warn) => Severity::Warn as i16,
            Self::Name(SeverityName::Error) => Severity::Error as i16,
            Self::Name(SeverityName::Fatal) => Severity::Fatal as i16,
        }
    }

    fn deserialize_level<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i16, D::Error> {
        Self::deserialize(deserializer).map(Self::level)
    }
}

fn default_severity() -> i16 {
    Severity::Info as i16
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct IngestedEvent {
    #[garde(length(chars, min = 1, max = 64))]
    service: String,
    #[garde(length(chars, min = 1, max = 64))]
    error_code: String,
    #[garde(length(chars, max = 2000))]
    error_description: Option<String>,
    #[serde(default = "default_severity", deserialize_with = "SeverityInput::deserialize_level")]
    #[garde(range(min = 0, max = 100))]
    severity: i16,
    #[garde(length(chars, max = 64))]
    category: Option<String>,
    #[garde(length(chars, max = 32))]
    firmware_version: Option<String>,
    #[garde(length(chars, max = 32))]
    source: Option<String>,
    #[garde(length(chars, max = 36))]
    correlation_id: Option<String>,
    #[garde(length(chars, max = 36))]
    session_id: Option<String>,
    #[garde(range(min = 0))]
    retry_count: Option<i16>,
    occurred_at: Option<Timestamp>,
    details: Option<Map<String, Value>>,
}

impl IngestedEvent {
    fn into_event(self, device_id: &str, ingest_ip: Option<&str>) -> NewLogEvent {
        NewLogEvent {
            service: self.service,
            error_code: self.error_code,
            error_description: self.error_description,
            severity: self.severity,
            category: self.category,
            device_id: Some(device_id.to_owned()),
            firmware_version: self.firmware_version,
            source: self.source.or_else(|| Some(DEVICE_SOURCE.to_owned())),
            correlation_id: self.correlation_id,
            session_id: self.session_id,
            retry_count: self.retry_count,
            occurred_at: self.occurred_at,
            details: self.details.map(Value::Object),
            ingest_ip: ingest_ip.map(str::to_owned),
        }
    }
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct EventBatch {
    #[garde(length(min = 1), dive)]
    events: Vec<IngestedEvent>,
}

#[derive(Serialize)]
struct IngestedId {
    id: u64,
}

#[derive(Serialize)]
struct IngestedCount {
    count: usize,
}

async fn ingest(
    device: DeviceKey,
    State(logs): State<Logs>,
    ForwardedFor(ip): ForwardedFor,
    ValidJson(event): ValidJson<IngestedEvent>,
) -> Result<Success<IngestedId>> {
    let id = logs.record(event.into_event(&device.identity, ip.as_deref())).await?;
    Ok(Success(IngestedId { id }))
}

async fn ingest_batch(
    device: DeviceKey,
    State(logs): State<Logs>,
    ForwardedFor(ip): ForwardedFor,
    ValidJson(batch): ValidJson<EventBatch>,
) -> Result<Success<IngestedCount>> {
    let count = batch.events.len();
    if count > MAX_BATCH_EVENTS {
        return Err(AppError::LogBatchTooLarge);
    }
    let events = batch
        .events
        .into_iter()
        .map(|event| event.into_event(&device.identity, ip.as_deref()))
        .collect();
    logs.record_all(events).await?;
    Ok(Success(IngestedCount { count }))
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    service: Option<String>,
    severity_gte: Option<i32>,
    category: Option<String>,
    device_id: Option<String>,
    error_code: Option<String>,
    correlation_id: Option<String>,
    #[serde(default)]
    unresolved: bool,
    from: Option<Timestamp>,
    to: Option<Timestamp>,
    #[garde(range(min = 1, max = 500))]
    limit: Option<u32>,
    #[serde(default)]
    offset: u32,
}

async fn list(
    _: Permitted<resource::Log, action::Read>,
    State(logs): State<Logs>,
    ValidQuery(query): ValidQuery<ListQuery>,
) -> Result<Page<LogEvent>> {
    let limit = query.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    let filter = EventFilter {
        service: query.service,
        min_severity: query.severity_gte,
        category: query.category,
        device_id: query.device_id,
        error_code: query.error_code,
        correlation_id: query.correlation_id,
        is_unresolved: query.unresolved,
        from: query.from,
        to: query.to,
    };
    let (items, total) = logs.list(&filter, limit, query.offset).await?;
    Ok(Page {
        items,
        page: query.offset / limit + 1,
        limit,
        total,
    })
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct Resolution {
    resolved_at: Option<Timestamp>,
}

#[derive(Serialize)]
struct Resolved {
    resolved: bool,
}

async fn resolve(
    _: Permitted<resource::Log, action::Write>,
    State(logs): State<Logs>,
    Id(id): Id<i64>,
    ValidJson(resolution): ValidJson<Resolution>,
) -> Result<Success<Resolved>> {
    let is_found = logs.resolve(id, resolution.resolved_at.unwrap_or_else(Timestamp::now)).await?;
    if !is_found {
        return Err(AppError::LogEventNotFound);
    }
    Ok(Success(Resolved { resolved: true }))
}

async fn purge(_: Permitted<resource::Log, action::Delete>, State(logs): State<Logs>) -> Result<Success<PurgedEvents>> {
    Ok(Success(logs.purge_events().await?))
}

#[derive(Serialize)]
struct Purged {
    #[serde(flatten)]
    events: PurgedEvents,
    #[serde(flatten)]
    records: PurgedRecords,
}

async fn purge_on_schedule(_: Scheduler, State(logs): State<Logs>) -> Result<Success<Purged>> {
    let events = logs.purge_events().await?;
    let records = logs.purge_records().await?;
    Ok(Success(Purged { events, records }))
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct NewDeviceKey {
    #[garde(length(chars, max = 64))]
    device_id: Option<String>,
    #[garde(length(chars, max = 100))]
    label: Option<String>,
}

#[derive(Serialize)]
struct CreatedDeviceKey {
    key: String,
}

#[derive(Serialize)]
struct Revoked {
    revoked: bool,
}

async fn list_device_keys(
    _: Permitted<resource::DeviceKey, action::Read>,
    State(logs): State<Logs>,
) -> Result<Success<Vec<DeviceKeySummary>>> {
    Ok(Success(logs.device_keys().await?))
}

async fn create_device_key(
    _: Permitted<resource::DeviceKey, action::Write>,
    State(logs): State<Logs>,
    ValidJson(input): ValidJson<NewDeviceKey>,
) -> Result<Success<CreatedDeviceKey>> {
    let key = logs.create_device_key(input.device_id.as_deref(), input.label.as_deref()).await?;
    Ok(Success(CreatedDeviceKey { key }))
}

async fn revoke_device_key(
    _: Permitted<resource::DeviceKey, action::Delete>,
    State(logs): State<Logs>,
    Id(id): Id,
) -> Result<Success<Revoked>> {
    logs.revoke_device_key(id).await?;
    Ok(Success(Revoked { revoked: true }))
}
