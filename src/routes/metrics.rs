use std::marker::PhantomData;

use axum::{
    Router,
    extract::{DefaultBodyLimit, FromRequestParts, State},
    http::{HeaderMap, request::Parts},
    routing::{delete, get, post},
};
use chrono::TimeDelta;
use futures_util::FutureExt;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    AppState,
    access::{Action, Stands, action, resource},
    domain::Domain,
    error::{AppError, Result},
    extract::{Id, Permitted, PreviousScheduler, Reason, ValidJson, ValidQuery, bearer_token, header},
    jobs::{Job, to_result},
    metrics::{Device, LogFilter, LogRecord, MetricsToken, NewMetricsToken, Point, Report, Scope, SeriesQuery, TokenSummary},
    response::{Page, Success},
    routes::jobs::run_for_previous_address,
    state::SharedMetrics,
    time::Timestamp,
};

const MAX_REPORT_BODY_BYTES: usize = 128 * 1024;
const MAX_BATCH_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_BATCH_REPORTS: usize = 50;
const DEFAULT_LIST_LIMIT: u32 = 50;
const DEFAULT_SERIES_LIMIT: u32 = 500;

pub const JOBS: [Job; 1] = [ARCHIVE];

const ARCHIVE: Job = Job {
    domain: Domain::Api,
    name: "archive-metrics",
    // Nothing starts it until the reports are in the same database as everything else.
    overdue_after: None,
    run: |state| async move { to_result(configured_metrics(&state)?.archive().await?) }.boxed(),
    preview: |state| async move { to_result(configured_metrics(&state)?.preview_archive().await?) }.boxed(),
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ingest", post(ingest).layer(DefaultBodyLimit::max(MAX_REPORT_BODY_BYTES)))
        .route(
            "/ingest/batch",
            post(ingest_batch).layer(DefaultBodyLimit::max(MAX_BATCH_BODY_BYTES)),
        )
        .route("/tokens", get(list_tokens).post(create_token))
        .route("/tokens/{id}", delete(revoke_token))
        .route("/devices", get(list_devices))
        .route("/logs", get(list_logs))
        .route("/series", get(series))
        .route("/archive", get(archive).post(archive))
}

/// An agent whose token has quota left.
struct Agent {
    metrics: SharedMetrics,
    token: MetricsToken,
}

/// Someone who may read reports and manage tokens, either with a token for that or signed in with a role that permits the action.
struct Operator<A> {
    metrics: SharedMetrics,
    action: PhantomData<A>,
}

fn configured_metrics(state: &AppState) -> Result<SharedMetrics> {
    state.metrics.clone().ok_or(AppError::ServiceNotConfigured)
}

fn provided_token(headers: &HeaderMap) -> Option<&str> {
    bearer_token(headers).or_else(|| header(headers, "x-metrics-token"))
}

impl FromRequestParts<AppState> for Agent {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let metrics = configured_metrics(state)?;
        let token = provided_token(&parts.headers).ok_or(AppError::MetricsTokenInvalid)?;
        let token = metrics.authenticate(token).await?;
        metrics.check_quota(&token).await?;
        Ok(Self { metrics, token })
    }
}

impl<A: Stands<Action>> FromRequestParts<AppState> for Operator<A> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let metrics = configured_metrics(state)?;
        if let Some(token) = provided_token(&parts.headers) {
            if metrics.authenticate(token).await?.scope != Scope::Admin {
                return Err(AppError::MetricsTokenForbidden);
            }
        } else if state.auth.has_session_cookie(&parts.headers) {
            Permitted::<resource::Metrics, A>::from_request_parts(parts, state).await?;
        } else {
            return Err(AppError::MetricsTokenInvalid);
        }
        Ok(Self {
            metrics,
            action: PhantomData,
        })
    }
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct ReportBody {
    #[garde(length(chars, min = 1, max = 64))]
    device_id: String,
    #[garde(length(chars, max = 255))]
    hostname: Option<String>,
    #[garde(length(chars, max = 64))]
    os: Option<String>,
    #[garde(length(chars, max = 32))]
    arch: Option<String>,
    #[garde(length(chars, max = 64))]
    agent_version: Option<String>,
    #[garde(range(min = 1, max = 86400))]
    interval_sec: Option<i32>,
    payload: Map<String, Value>,
}

impl ReportBody {
    fn into_report(self) -> Result<Report> {
        let size = serde_json::to_vec(&self.payload).map_or(usize::MAX, |payload| payload.len());
        if size > MAX_PAYLOAD_BYTES {
            return Err(AppError::MetricsPayloadTooLarge);
        }
        Ok(Report {
            device_id: self.device_id,
            hostname: self.hostname,
            os: self.os,
            arch: self.arch,
            agent_version: self.agent_version,
            interval_seconds: self.interval_sec,
            payload: self.payload,
        })
    }
}

#[derive(Deserialize, Validate)]
struct BatchBody {
    #[garde(length(min = 1), dive)]
    events: Vec<ReportBody>,
}

#[derive(Serialize)]
struct Ingested {
    count: usize,
}

async fn ingest(agent: Agent, ValidJson(report): ValidJson<ReportBody>) -> Result<Success<Ingested>> {
    let count = agent.metrics.ingest(&agent.token, vec![report.into_report()?]).await?;
    Ok(Success(Ingested { count }))
}

async fn ingest_batch(agent: Agent, ValidJson(batch): ValidJson<BatchBody>) -> Result<Success<Ingested>> {
    if batch.events.len() > MAX_BATCH_REPORTS {
        return Err(AppError::MetricsBatchTooLarge);
    }
    let reports = batch.events.into_iter().map(ReportBody::into_report).collect::<Result<_>>()?;
    let count = agent.metrics.ingest(&agent.token, reports).await?;
    Ok(Success(Ingested { count }))
}

async fn list_devices(Operator { metrics, .. }: Operator<action::Read>) -> Result<Success<Vec<Device>>> {
    Ok(Success(metrics.devices().await?))
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    #[garde(length(chars, max = 64))]
    device_id: Option<String>,
    #[garde(range(min = 1))]
    token_id: Option<i32>,
    from: Option<Timestamp>,
    to: Option<Timestamp>,
    #[garde(range(min = 1, max = 200))]
    limit: Option<u32>,
    #[serde(default)]
    offset: u32,
}

async fn list_logs(Operator { metrics, .. }: Operator<action::Read>, ValidQuery(query): ValidQuery<ListQuery>) -> Result<Page<LogRecord>> {
    let limit = query.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    let filter = LogFilter {
        device_id: query.device_id,
        token_id: query.token_id,
        from: query.from,
        to: query.to,
    };
    let (items, total) = metrics.list(&filter, limit, query.offset).await?;
    Ok(Page {
        items,
        page: query.offset / limit + 1,
        limit,
        total: i64::try_from(total).unwrap_or(i64::MAX),
    })
}

fn is_field_path(field: &str, (): &()) -> garde::Result {
    let is_segment = |segment: &str| !segment.is_empty() && segment.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    if field.split('.').all(is_segment) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct SeriesParameters {
    #[garde(length(chars, min = 1, max = 64))]
    device_id: String,
    #[garde(length(chars, min = 1, max = 128), custom(is_field_path))]
    field: String,
    from: Option<Timestamp>,
    to: Option<Timestamp>,
    #[garde(range(min = 1, max = 2000))]
    limit: Option<u32>,
}

#[derive(Serialize)]
struct Series {
    points: Vec<Point>,
}

async fn series(
    Operator { metrics, .. }: Operator<action::Read>,
    ValidQuery(query): ValidQuery<SeriesParameters>,
) -> Result<Success<Series>> {
    let query = SeriesQuery {
        device_id: query.device_id,
        field: query.field,
        from: query.from,
        to: query.to,
        limit: query.limit.unwrap_or(DEFAULT_SERIES_LIMIT),
    };
    let points = metrics.series(&query).await?;
    if points.is_empty() && !metrics.has_device(&query.device_id).await? {
        return Err(AppError::MetricsDeviceNotFound);
    }
    Ok(Success(Series { points }))
}

async fn list_tokens(Operator { metrics, .. }: Operator<action::Read>) -> Result<Success<Vec<TokenSummary>>> {
    Ok(Success(metrics.tokens().await?))
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct NewTokenBody {
    #[garde(length(chars, min = 1, max = 100))]
    alias: String,
    #[serde(default)]
    scope: Scope,
    #[garde(range(min = 1, max = 3650))]
    expires_in_days: Option<i64>,
    #[garde(range(min = 1, max = 1_000_000))]
    daily_limit: Option<i32>,
}

#[derive(Serialize)]
struct CreatedToken {
    id: u64,
    token: String,
}

async fn create_token(
    Operator { metrics, .. }: Operator<action::Write>,
    ValidJson(body): ValidJson<NewTokenBody>,
) -> Result<Success<CreatedToken>> {
    let new = NewMetricsToken {
        alias: body.alias,
        scope: body.scope,
        lifetime: body.expires_in_days.map(TimeDelta::days),
        daily_limit: body.daily_limit,
    };
    let (id, token) = metrics.create_token(new).await?;
    Ok(Success(CreatedToken { id, token }))
}

#[derive(Serialize)]
struct Revoked {
    revoked: bool,
}

async fn revoke_token(Operator { metrics, .. }: Operator<action::Delete>, Id(id): Id) -> Result<Success<Revoked>> {
    if !metrics.revoke_token(id).await? {
        return Err(AppError::MetricsTokenNotFound);
    }
    Ok(Success(Revoked { revoked: true }))
}

async fn archive(_: PreviousScheduler, State(state): State<AppState>) -> Result<Success<Value>> {
    run_for_previous_address(&ARCHIVE, &state, &[]).await
}
