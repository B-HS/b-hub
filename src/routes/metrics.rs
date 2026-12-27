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
    jobs::{DAILY, Job, to_result},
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
    overdue_after: DAILY,
    run: |state| async move { to_result(state.metrics.archive().await?) }.boxed(),
    preview: |state| async move { to_result(state.metrics.preview_archive().await?) }.boxed(),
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

fn provided_token(headers: &HeaderMap) -> Option<&str> {
    bearer_token(headers).or_else(|| header(headers, "x-metrics-token"))
}

impl FromRequestParts<AppState> for Agent {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let metrics = state.metrics.clone();
        let token = provided_token(&parts.headers).ok_or(AppError::MetricsTokenInvalid)?;
        let token = metrics.authenticate(token).await?;
        metrics.check_quota(&token).await?;
        Ok(Self { metrics, token })
    }
}

impl<A: Stands<Action>> FromRequestParts<AppState> for Operator<A> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let metrics = state.metrics.clone();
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
        total,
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

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        future::IntoFuture,
        io::Read,
        net::Ipv4Addr,
        sync::{Arc, Mutex},
    };

    use axum::{
        body::Bytes,
        http::{HeaderValue, Method, Uri, header::CONTENT_TYPE},
        response::{IntoResponse, Response},
    };
    use flate2::read::GzDecoder;
    use serde_json::json;
    use sqlx::raw_sql;
    use tokio::net::TcpListener;

    use super::*;
    use crate::{
        storage::StorageConfig,
        testing::{Actor, Answer, CRON_SECRET, TestServer},
    };

    const TOKEN: &str = "metrics-client";
    const ADMIN: &str = "metrics-admin";

    type Objects = Arc<Mutex<BTreeMap<String, Bytes>>>;

    fn headers(token: &str) -> HeaderMap {
        HeaderMap::from_iter([
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            ("x-metrics-token".parse().unwrap(), HeaderValue::from_str(token).unwrap()),
        ])
    }

    async fn send(server: &TestServer, token: &str, path: &str, body: &Value) -> Answer {
        let path = format!("/api/metrics{path}");
        server.post(&path, headers(token), body.to_string().into_bytes()).await
    }

    async fn read(server: &TestServer, path: &str) -> Value {
        let path = format!("/api/metrics{path}");
        let answer = server
            .request_with(Method::GET, Actor::Nobody, &path, headers(ADMIN), Vec::new())
            .await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer.body
    }

    async fn values(server: &TestServer, query: &str) -> Vec<f64> {
        let series = read(server, &format!("/series?deviceId=mac-1&{query}")).await;
        let points = series["data"]["points"].as_array().unwrap().clone();
        points.iter().map(|point| point["v"].as_f64().unwrap()).collect()
    }

    fn failure(answer: &Answer) -> (u16, &str) {
        (answer.status.as_u16(), answer.body["error"]["code"].as_str().unwrap())
    }

    #[tokio::test]
    async fn keeps_reports_and_what_is_known_about_devices() {
        let server = TestServer::start("metrics_reports").await;
        let payload = json!({ "cpu": { "usage": 12.5 }, "count": 3, "이름": ["a", null, true] });
        let first = json!({ "deviceId": "mac-1", "hostname": "mac", "os": "macos", "intervalSec": 600, "payload": payload });
        assert_eq!(send(&server, TOKEN, "/ingest", &first).await.body["data"], json!({ "count": 1 }));
        // The same letters in another case are another device.
        let events = json!({ "events": [
            { "deviceId": "Mac-1", "payload": {} },
            { "deviceId": "mac-1", "os": "ignored", "payload": {} },
            { "deviceId": "mac-1", "hostname": "new", "agentVersion": "2.0", "payload": {} },
        ] });
        assert_eq!(
            send(&server, TOKEN, "/ingest/batch", &events).await.body["data"],
            json!({ "count": 3 })
        );

        let devices = read(&server, "/devices").await["data"].as_array().unwrap().clone();
        assert_eq!(devices.len(), 2);
        let device = devices.iter().find(|device| device["deviceId"] == "mac-1").unwrap();
        assert_ne!(device["firstSeenAt"], device["lastSeenAt"]);
        for (name, value) in [
            ("tokenId", json!(2)),
            ("tokenAlias", json!("맥")),
            ("hostname", json!("new")),
            ("os", json!("macos")),
            ("arch", Value::Null),
            ("agentVersion", json!("2.0")),
            ("intervalSec", json!(600)),
            ("online", json!(true)),
        ] {
            assert_eq!(device[name], value, "{name}");
        }

        let logs = read(&server, "/logs?deviceId=mac-1&limit=2&offset=2").await;
        assert_eq!(logs["pagination"]["total"], 3);
        assert_eq!(logs["data"].as_array().unwrap().len(), 1);
        assert_eq!(logs["data"][0]["payload"], payload);
        assert_eq!(logs["data"][0]["hostname"], "mac");
        assert_eq!(read(&server, "/logs?tokenId=5").await["pagination"]["total"], 0);
        assert_eq!(read(&server, "/logs?from=2036-01-01").await["pagination"]["total"], 0);
        assert_eq!(read(&server, "/logs?to=2036-01-01").await["pagination"]["total"], 4);
        server.stop().await;
    }

    #[tokio::test]
    async fn follows_a_number_through_time() {
        let server = TestServer::start("metrics_series").await;
        let rows = r#"
            INSERT INTO metrics_device (device_id, token_id, token_alias, first_seen_at, last_seen_at) VALUES ('mac-1', 2, '맥', NOW(), NOW());
            INSERT INTO metrics_log (device_id, token_id, token_alias, payload, received_at) VALUES
                ('mac-1', 2, '맥', '{ "cpu": { "usage": 1 }, "disks": { "0": { "used": 5 } } }', '2026-01-01 01:00'),
                ('mac-1', 2, '맥', '{ "cpu": { "usage": 2.5 }, "disks": { "used": 9 } }', '2026-01-01 02:00'),
                ('mac-1', 2, '맥', '{ "cpu": { "usage": "x" }, "disks": null }', '2026-01-02 00:00'),
                ('mac-1', 2, '맥', '{ "cpu": { "usage": 3 }, "disks": [{ "used": 7 }] }', '2026-01-03 00:00'),
                ('mac-2', 2, '맥', '{ "cpu": { "usage": 4 } }', '2026-01-04 00:00');
        "#;
        raw_sql(rows).execute(&server.database).await.unwrap();
        for (query, expected) in [
            ("field=cpu.usage", vec![1.0, 2.5, 3.0]),
            ("field=cpu.usage&limit=2", vec![2.5, 3.0]),
            ("field=cpu.usage&limit=1&to=2026-01-02T00:00:00Z", vec![2.5]),
            ("field=cpu.usage&from=2026-01-01T02:00:00Z", vec![2.5, 3.0]),
            ("field=disks.0.used", vec![5.0, 7.0]),
            ("field=disks.0.used&limit=1", vec![7.0]),
            ("field=disks.used", vec![9.0]),
            ("field=nothing", vec![]),
        ] {
            assert_eq!(values(&server, query).await, expected, "{query}");
        }
        let path = "/api/metrics/series?deviceId=mac-9&field=cpu.usage";
        let unknown = server
            .request_with(Method::GET, Actor::Nobody, path, headers(ADMIN), Vec::new())
            .await;
        assert_eq!(failure(&unknown), (404, "METRICS_DEVICE_NOT_FOUND"));
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_what_a_token_may_not_do() {
        let server = TestServer::start("metrics_tokens").await;
        let report = json!({ "deviceId": "mac-1", "payload": {} });
        assert_eq!(send(&server, "metrics-exhausted", "/ingest", &report).await.status, 200);
        for (token, code) in [
            ("metrics-exhausted", (429, "METRICS_TOKEN_RATE_LIMIT")),
            ("metrics-revoked", (401, "METRICS_TOKEN_INVALID")),
            ("metrics-expired", (401, "METRICS_TOKEN_INVALID")),
        ] {
            assert_eq!(failure(&send(&server, token, "/ingest", &report).await), code, "{token}");
        }
        raw_sql("UPDATE metrics_log SET received_at = NOW() - INTERVAL 25 HOUR")
            .execute(&server.database)
            .await
            .unwrap();
        assert_eq!(send(&server, "metrics-exhausted", "/ingest", &report).await.status, 200);

        let read = |actor, token: Option<&str>| {
            let headers = token.map_or_else(HeaderMap::new, headers);
            server.request_with(Method::GET, actor, "/api/metrics/devices", headers, Vec::new())
        };
        assert_eq!(failure(&read(Actor::Admin, Some(TOKEN)).await), (403, "METRICS_TOKEN_FORBIDDEN"));
        assert_eq!(failure(&read(Actor::Nobody, None).await), (401, "METRICS_TOKEN_INVALID"));
        assert_eq!(read(Actor::User, None).await.status, 403);
        assert_eq!(read(Actor::Operator, None).await.status, 200);
        server.stop().await;
    }

    fn answer(objects: &Objects, method: &Method, uri: &Uri, body: Bytes) -> Response {
        let mut objects = objects.lock().unwrap();
        if *method == Method::PUT {
            objects.insert(uri.path().strip_prefix("/files/").unwrap().to_owned(), body);
            return ().into_response();
        }
        let keys = objects.keys().map(|key| format!("<Contents><Key>{key}</Key></Contents>"));
        let list = format!(
            r#"<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">{}</ListBucketResult>"#,
            keys.collect::<String>()
        );
        list.into_response()
    }

    #[tokio::test]
    async fn moves_old_reports_to_the_storage() {
        let objects = Objects::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let kept = objects.clone();
        let storage = Router::<()>::new().fallback(async move |method: Method, uri: Uri, body: Bytes| answer(&kept, &method, &uri, body));
        tokio::spawn(axum::serve(listener, storage).into_future());
        let server = TestServer::start_configured("metrics_archive", |config| {
            config.stand_in = None;
            config.storage = Some(StorageConfig {
                endpoint,
                access_key_id: "id".to_owned(),
                secret_access_key: "secret".to_owned(),
                bucket: "files".to_owned(),
            });
        })
        .await;
        let rows = r#"
            INSERT INTO metrics_log (device_id, token_id, token_alias, payload, received_at)
            WITH RECURSIVE n AS (SELECT 1 AS i UNION ALL SELECT i + 1 FROM n WHERE i < 50)
            SELECT 'mac-1', 2, '맥', JSON_OBJECT('n', a.i), '2026-01-01 23:59:59.999' FROM n AS a, n AS b WHERE b.i <= 21;
            INSERT INTO metrics_log (device_id, token_id, token_alias, payload, received_at) VALUES
                ('mac-1', 2, '맥', '{ "n": 1 }', '2026-01-02 00:00'),
                ('mac-1', 2, '맥', '{ "n": 2 }', '2026-01-03 00:00'),
                ('mac-1', 2, '맥', '{ "n": 3 }', '2026-01-04 00:00'),
                ('mac-1', 2, '맥', '{ "n": 4 }', NOW());
        "#;
        raw_sql(rows).execute(&server.database).await.unwrap();
        objects
            .lock()
            .unwrap()
            .insert("metrics-archive/2026-01-02/0.jsonl.gz".to_owned(), Bytes::new());

        let run = async |query: &str| {
            let headers = HeaderMap::from_iter([("authorization".parse().unwrap(), format!("Bearer {CRON_SECRET}").parse().unwrap())]);
            let path = format!("/api/jobs/api/archive-metrics{query}");
            let answer = server.post(&path, headers, Vec::new()).await;
            assert_eq!(answer.status, 200, "{}", answer.body);
            answer.body["data"]["result"].clone()
        };
        let preview = run("?dryRun=true").await;
        assert_eq!((&preview["totalArchived"], &preview["totalDeleted"]), (&json!(1053), &json!(1053)));
        assert_eq!(preview["archived"][3], json!({ "day": "2026-01-04", "count": 1, "deleted": 1 }));

        let archived = run("").await;
        assert_eq!(archived["archived"].as_array().unwrap().len(), 3);
        assert_eq!(
            archived["archived"][0],
            json!({ "day": "2026-01-01", "count": 1050, "deleted": 1050 })
        );
        assert_eq!(run("").await["totalDeleted"], 1);
        assert_eq!(run("").await["archived"], json!([]));
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM metrics_log")
            .fetch_one(&server.database)
            .await
            .unwrap();
        assert_eq!(left, 1);

        let objects = objects.lock().unwrap().clone();
        let keys: Vec<_> = objects.keys().map(|key| key.trim_start_matches("metrics-archive/")).collect();
        assert_eq!(
            keys,
            [
                "2026-01-01/0.jsonl.gz",
                "2026-01-02/0.jsonl.gz",
                "2026-01-02/1.jsonl.gz",
                "2026-01-03/0.jsonl.gz",
                "2026-01-04/0.jsonl.gz"
            ]
        );
        let mut lines = String::new();
        GzDecoder::new(&*objects["metrics-archive/2026-01-01/0.jsonl.gz"])
            .read_to_string(&mut lines)
            .unwrap();
        assert_eq!(lines.lines().count(), 1050);
        let line: Value = serde_json::from_str(lines.lines().next().unwrap()).unwrap();
        assert_eq!((&line["deviceId"], &line["payload"]["n"]), (&json!("mac-1"), &json!(1)));
        assert_eq!(line["receivedAt"], "2026-01-01T23:59:59.999Z");
        server.stop().await;
    }
}
