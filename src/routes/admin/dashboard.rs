use std::collections::BTreeMap;

use axum::{Router, extract::State, routing::get};
use serde::Serialize;
use sqlx::{FromRow, MySqlPool, QueryBuilder};

use crate::{
    AppState,
    access::{Resource, action, resource},
    error::Result,
    extract::{CurrentUser, Permitted},
    logs::{HourlyRequests, Logs},
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/dashboard", get(dashboard))
}

/// A number that only those are told who may look at what it counts.
struct Counted {
    name: &'static str,
    resource: Resource,
    /// The table with its conditions.
    rows: &'static str,
}

const fn counted(name: &'static str, resource: Resource, rows: &'static str) -> Counted {
    Counted { name, resource, rows }
}

const TOTALS: [Counted; 9] = [
    counted("users", Resource::User, "user"),
    counted("posts", Resource::Post, "posts"),
    counted("comments", Resource::Comment, "comments"),
    counted("messages", Resource::Message, "messages"),
    counted("mailAccounts", Resource::Mail, "mail_accounts"),
    counted("spotifyAccounts", Resource::Spotify, "spotify_accounts"),
    counted("events", Resource::Calendar, "calendar_event"),
    counted("resumes", Resource::Resume, "resumes"),
    counted("apiTokens", Resource::ApiToken, "api_token"),
];

/// Weather keys that still work and have used at least 80% of what they may in a day.
const NEARLY_USED_UP: &str = "weather_api_key WHERE (expires_at IS NULL OR expires_at >= NOW(3)) AND \
    (SELECT COUNT(*) FROM weather_api_log WHERE key_id = weather_api_key.id AND weather_api_log.created_at >= NOW() - INTERVAL 1 DAY) \
    >= daily_limit * 0.8";

/// The same posts that the blog lists as scheduled.
const SCHEDULED: &str = "posts WHERE isPublished AND NOT isHide AND (published_at IS NULL OR published_at > NOW())";

/// What somebody should take care of.
const TASKS: [Counted; 5] = [
    counted(
        "unresolvedErrors",
        Resource::Log,
        "log_events WHERE resolved_at IS NULL AND severity >= 40",
    ),
    counted(
        "failedMailSyncs",
        Resource::Mail,
        "mail_accounts WHERE is_active AND last_sync_status = 'error'",
    ),
    counted("aiReauth", Resource::Ai, "ai_providers WHERE status = 'reauth_required'"),
    counted("weatherKeysNearLimit", Resource::Weather, NEARLY_USED_UP),
    counted("scheduledPosts", Resource::Post, SCHEDULED),
];

#[derive(FromRow, Serialize)]
struct Task {
    kind: String,
    count: i64,
}

#[derive(Serialize)]
struct SessionStatistics {
    active: i64,
}

#[derive(Serialize)]
struct DriveStatistics {
    assets: i64,
    bytes: i64,
}

#[derive(Serialize)]
struct WeatherStatistics {
    #[serde(rename = "requests24h")]
    requests: i64,
    #[serde(rename = "failed24h")]
    failed: i64,
}

#[derive(Serialize)]
struct LogStatistics {
    #[serde(rename = "events24h")]
    events: i64,
    #[serde(rename = "errors24h")]
    errors: i64,
    unresolved: i64,
}

/// Leaves out everything that the user may not look at.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Dashboard {
    counts: BTreeMap<String, i64>,
    todo: Vec<Task>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sessions: Option<SessionStatistics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drive: Option<DriveStatistics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    weather: Option<WeatherStatistics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    logs: Option<LogStatistics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    requests_by_hour: Option<Vec<HourlyRequests>>,
}

async fn dashboard(
    _: Permitted<resource::Dashboard, action::Read>,
    user: CurrentUser,
    State(database): State<MySqlPool>,
    State(logs): State<Logs>,
) -> Result<Success<Dashboard>> {
    let may_view = |resource: Resource| user.can(resource, resource.viewing());
    let (totals, todo, sessions, drive, weather, events, requests_by_hour) = tokio::try_join!(
        count(&database, &user, &TOTALS),
        count(&database, &user, &TASKS),
        only_if(may_view(Resource::Session), session_statistics(&database)),
        only_if(may_view(Resource::Drive), drive_statistics(&database)),
        only_if(may_view(Resource::Weather), weather_statistics(&database)),
        only_if(may_view(Resource::Log), log_statistics(&database)),
        only_if(may_view(Resource::Log), logs.requests_by_hour()),
    )?;
    Ok(Success(Dashboard {
        counts: totals.into_iter().map(|Task { kind, count }| (kind, count)).collect(),
        todo,
        sessions,
        drive,
        weather,
        logs: events,
        requests_by_hour,
    }))
}

/// Does not even ask for what is not permitted.
async fn only_if<T>(is_permitted: bool, query: impl Future<Output = sqlx::Result<T>>) -> sqlx::Result<Option<T>> {
    if is_permitted { query.await.map(Some) } else { Ok(None) }
}

/// Counts what the user may look at.
async fn count(database: &MySqlPool, user: &CurrentUser, counted: &[Counted]) -> sqlx::Result<Vec<Task>> {
    let permitted = counted
        .iter()
        .filter(|Counted { resource, .. }| user.can(*resource, resource.viewing()));
    let selects: Vec<_> = permitted
        .map(|Counted { name, rows, .. }| format!("SELECT '{name}' AS kind, COUNT(*) AS count FROM {rows}"))
        .collect();
    if selects.is_empty() {
        return Ok(Vec::new());
    }
    let mut query = QueryBuilder::new(selects.join(" UNION ALL "));
    query.build_query_as().fetch_all(database).await
}

async fn session_statistics(database: &MySqlPool) -> sqlx::Result<SessionStatistics> {
    sqlx::query_as!(
        SessionStatistics,
        "SELECT COUNT(*) AS active FROM session WHERE expires_at >= NOW(3)"
    )
    .fetch_one(database)
    .await
}

/// Uploads that never finished are listed with the files, but take up no space.
async fn drive_statistics(database: &MySqlPool) -> sqlx::Result<DriveStatistics> {
    sqlx::query_as!(
        DriveStatistics,
        r#"
        SELECT COUNT(*) AS assets,
               CAST(COALESCE(SUM(IF(upload_status = 'ready'
                                    OR (upload_status IN ('preparing', 'uploading') AND updated_at >= NOW(3) - INTERVAL 1 DAY),
                                    size_bytes, 0)), 0) AS SIGNED) AS "bytes!: i64"
        FROM cloud_assets
        "#
    )
    .fetch_one(database)
    .await
}

async fn weather_statistics(database: &MySqlPool) -> sqlx::Result<WeatherStatistics> {
    sqlx::query_as!(
        WeatherStatistics,
        r#"
        SELECT COUNT(*) AS requests, CAST(COALESCE(SUM(status_code >= 400), 0) AS SIGNED) AS "failed!: i64"
        FROM weather_api_log
        WHERE created_at >= NOW() - INTERVAL 1 DAY
        "#
    )
    .fetch_one(database)
    .await
}

async fn log_statistics(database: &MySqlPool) -> sqlx::Result<LogStatistics> {
    sqlx::query_as!(
        LogStatistics,
        r#"
        SELECT COUNT(*) AS events, CAST(COALESCE(SUM(severity >= 40), 0) AS SIGNED) AS "errors!: i64",
               (SELECT COUNT(*) FROM log_events WHERE resolved_at IS NULL) AS "unresolved!"
        FROM log_events
        WHERE created_at >= NOW(3) - INTERVAL 1 DAY
        "#
    )
    .fetch_one(database)
    .await
}
