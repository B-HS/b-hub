use std::{ops::Not, time::Duration};

use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    routing::{delete, get, patch, post},
};
use futures_util::FutureExt;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::time::Instant;

use crate::{
    AppState,
    access::{action, resource},
    domain::Domain,
    error::{AppError, InvalidField, Result},
    extract::{DeviceKey, ForwardedFor, Id, Permitted, PreviousScheduler, Reason, ValidJson, ValidQuery},
    jobs::{DAILY, Job, to_result},
    listing::Until,
    logs::{
        DeviceKeySummary, EventCount, EventFilter, EventGroup, LogEvent, Logs, NewLogEvent, Purge, PurgedEvents, PurgedRecords, Severity,
    },
    response::{Page, Success},
    routes::jobs::run_for_previous_address,
    time::Timestamp,
};

const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_BATCH_EVENTS: usize = 50;
const MAX_RESOLVED_EVENTS: usize = 200;
const DEVICE_SOURCE: &str = "device";
const DEFAULT_LIST_LIMIT: u32 = 100;
/// How long the job may delete, which is less than whoever starts it waits.
const PURGE_TIME: Duration = Duration::from_secs(200);
/// How long somebody who purges by hand waits at most.
const MANUAL_PURGE_TIME: Duration = Duration::from_secs(30);

pub const JOBS: [Job; 1] = [PURGE];

const PURGE: Job = Job {
    domain: Domain::Api,
    name: "purge-logs",
    overdue_after: DAILY,
    run: |state| purge_all(state, delete_for(PURGE_TIME)).boxed(),
    preview: |state| purge_all(state, Purge::Count).boxed(),
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(ingest))
        .route("/batch", post(ingest_batch))
        .route("/purge", get(purge_on_schedule).post(purge))
        .route("/stats", get(count))
        .route("/resolve", post(resolve_all))
        .route("/{id}", get(event))
        .route("/{id}/resolve", patch(resolve).delete(reopen))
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

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum EventState {
    Resolved,
    Unresolved,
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
    source: Option<String>,
    path: Option<String>,
    user_id: Option<String>,
    state: Option<EventState>,
    #[serde(default)]
    unresolved: bool,
    from: Option<Timestamp>,
    to: Option<Until>,
    #[garde(range(min = 1, max = 500))]
    limit: Option<u32>,
    #[serde(default)]
    offset: u32,
}

impl ListQuery {
    /// Paths and users are part of the details, which have no index. Looking for them needs a beginning.
    fn is_endless(&self) -> bool {
        let mut searched = [&self.path, &self.user_id].into_iter().flatten();
        self.from.is_none() && searched.any(|text| !text.is_empty())
    }
}

async fn list(
    _: Permitted<resource::Log, action::Read>,
    State(logs): State<Logs>,
    ValidQuery(query): ValidQuery<ListQuery>,
) -> Result<Page<LogEvent>> {
    if query.is_endless() {
        return Err(AppError::invalid_field("from", Reason::Required));
    }
    let limit = query.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    let filter = EventFilter {
        service: query.service,
        min_severity: query.severity_gte,
        category: query.category,
        device_id: query.device_id,
        error_code: query.error_code,
        correlation_id: query.correlation_id,
        source: query.source,
        path: query.path,
        user_id: query.user_id,
        is_resolved: query.state == Some(EventState::Resolved),
        is_unresolved: query.unresolved || query.state == Some(EventState::Unresolved),
        from: query.from,
        to: query.to.map(Into::into),
    };
    let (items, total) = logs.list(&filter, limit, query.offset).await?;
    Ok(Page {
        items,
        page: query.offset / limit + 1,
        limit,
        total,
    })
}

async fn event(_: Permitted<resource::Log, action::Read>, State(logs): State<Logs>, Id(id): Id<i64>) -> Result<Success<LogEvent>> {
    Ok(Success(logs.event(id).await?))
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct CountQuery {
    group_by: EventGroup,
    from: Option<Timestamp>,
    to: Option<Until>,
}

async fn count(
    _: Permitted<resource::Log, action::Read>,
    State(logs): State<Logs>,
    ValidQuery(query): ValidQuery<CountQuery>,
) -> Result<Success<Vec<EventCount>>> {
    let filter = EventFilter {
        from: query.from,
        to: query.to.map(Into::into),
        ..EventFilter::default()
    };
    Ok(Success(logs.count(query.group_by, &filter).await?))
}

/// Either single events, or all of the same kind that happened until somebody looked at them.
#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct ResolvedEvents {
    #[garde(inner(length(min = 1, max = MAX_RESOLVED_EVENTS)))]
    ids: Option<Vec<i64>>,
    service: Option<String>,
    error_code: Option<String>,
    before: Option<Timestamp>,
}

#[derive(Serialize)]
struct ResolvedCount {
    resolved: u64,
}

async fn resolve_all(
    _: Permitted<resource::Log, action::Write>,
    State(logs): State<Logs>,
    ValidJson(events): ValidJson<ResolvedEvents>,
) -> Result<Success<ResolvedCount>> {
    let resolved = match events {
        ResolvedEvents {
            ids: Some(ids),
            service: None,
            error_code: None,
            before: None,
        } => logs.resolve_all(&ids).await?,
        ResolvedEvents { ids: Some(_), .. } => return Err(AppError::invalid_field("ids", Reason::InvalidValue)),
        ResolvedEvents {
            ids: None,
            service: Some(service),
            error_code: Some(error_code),
            before: Some(before),
        } => logs.resolve_kind(&service, &error_code, before).await?,
        ResolvedEvents {
            service,
            error_code,
            before,
            ..
        } => {
            let given = [
                ("service", service.is_some()),
                ("errorCode", error_code.is_some()),
                ("before", before.is_some()),
            ];
            let missing = given.into_iter().filter(|(_, is_given)| !is_given);
            let missing = missing.map(|(name, _)| InvalidField::new(name, Reason::Required));
            return Err(AppError::invalid_fields(missing.collect()));
        }
    };
    Ok(Success(ResolvedCount { resolved }))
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

async fn reopen(_: Permitted<resource::Log, action::Write>, State(logs): State<Logs>, Id(id): Id<i64>) -> Result<Success<Resolved>> {
    if !logs.reopen(id).await? {
        return Err(AppError::LogEventNotFound);
    }
    Ok(Success(Resolved { resolved: false }))
}

fn delete_for(time: Duration) -> Purge {
    Purge::Delete {
        until: Instant::now() + time,
    }
}

async fn purge(_: Permitted<resource::Log, action::Delete>, State(logs): State<Logs>) -> Result<Success<PurgedEvents>> {
    Ok(Success(logs.purge_events(delete_for(MANUAL_PURGE_TIME)).await?))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Purged {
    #[serde(flatten)]
    events: PurgedEvents,
    #[serde(flatten)]
    records: PurgedRecords,
    /// The next run goes on with what is left.
    #[serde(skip_serializing_if = "Not::not")]
    is_unfinished: bool,
}

async fn purge_all(state: AppState, purge: Purge) -> Result<Value> {
    let logs = state.logs.with_database(state.app_databases.jobs.clone());
    let events = logs.purge_events(purge).await?;
    let records = logs.purge_records(purge).await?;
    to_result(Purged {
        events,
        records,
        is_unfinished: purge.is_out_of_time(),
    })
}

async fn purge_on_schedule(_: PreviousScheduler, State(state): State<AppState>) -> Result<Success<Value>> {
    run_for_previous_address(&PURGE, &state, &["isUnfinished"]).await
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
