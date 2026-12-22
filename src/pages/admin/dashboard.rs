use axum::{Router, extract::State, response::Response, routing::get};
use maud::html;
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{Action, Resource, action, resource},
    error::Result,
    pages::{
        format::{bytes, mono, or_dash, shortened, time},
        page::{AdminPage, Heading},
        widgets::{NO_DATA, cell, column, stat, table},
    },
    time::Timestamp,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(show))
}

#[derive(FromRow)]
struct Request {
    method: String,
    path: String,
    status_code: i32,
    duration_ms: Option<i32>,
    error_code: Option<String>,
    created_at: Timestamp,
}

async fn show(AdminPage(page, ..): AdminPage<resource::Dashboard, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let counts = sqlx::query!(
        r#"
        SELECT (SELECT COUNT(*) FROM user) AS "users!", (SELECT COUNT(*) FROM session) AS "sessions!",
               (SELECT COUNT(*) FROM api_token) AS "api_tokens!", (SELECT COUNT(*) FROM posts) AS "posts!",
               (SELECT COUNT(*) FROM comments) AS "comments!", (SELECT COUNT(*) FROM messages) AS "messages!",
               (SELECT COUNT(*) FROM mail_accounts) AS "mail_accounts!", (SELECT COUNT(*) FROM spotify_accounts) AS "spotify_accounts!",
               (SELECT COUNT(*) FROM calendar_event) AS "calendar_events!", (SELECT COUNT(*) FROM weather_api_log) AS "weather_logs!",
               (SELECT COUNT(*) FROM resumes) AS "resumes!", requests.total AS "requests!", requests.failed AS "failed_requests!: i64",
               events.total AS "events!", events.failed AS "failed_events!: i64", assets.total AS "assets!",
               assets.bytes AS "asset_bytes!: i64"
        FROM (SELECT COUNT(*) AS total, CAST(COALESCE(SUM(status_code >= 400), 0) AS SIGNED) AS failed
              FROM api_request_log WHERE created_at > NOW() - INTERVAL 1 DAY) requests
        JOIN (SELECT COUNT(*) AS total, CAST(COALESCE(SUM(severity >= 40), 0) AS SIGNED) AS failed
              FROM log_events WHERE created_at > NOW() - INTERVAL 1 DAY) events
        JOIN (SELECT COUNT(*) AS total, CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) AS bytes FROM cloud_assets) assets
        "#
    )
    .fetch_one(&database);
    let users = sqlx::query!("SELECT id, email, name, role, created_at FROM user ORDER BY created_at DESC LIMIT 5").fetch_all(&database);
    let requests = sqlx::query_as!(
        Request,
        "SELECT method, path, status_code, duration_ms, error_code, created_at FROM api_request_log ORDER BY created_at DESC LIMIT 10"
    )
    .fetch_all(&database);
    let failures = sqlx::query_as!(
        Request,
        "
        SELECT method, path, status_code, duration_ms, error_code, created_at
        FROM api_request_log
        WHERE error_code IS NOT NULL
        ORDER BY created_at DESC
        LIMIT 5
        "
    )
    .fetch_all(&database);
    let events = sqlx::query!(
        "
        SELECT service, error_code, severity, device_id, resolved_at, created_at
        FROM log_events
        WHERE severity >= 40
        ORDER BY created_at DESC
        LIMIT 5
        "
    )
    .fetch_all(&database);
    let (counts, users, requests, failures, events) = tokio::try_join!(counts, users, requests, failures, events)?;

    let content = html! {
        div.cards-grid {
            (stat("Users", counts.users, None))
            (stat("Active Sessions", counts.sessions, None))
            (stat("API Tokens", counts.api_tokens, None))
            (stat("Requests (24h)", counts.requests, Some(format!("errors {}", counts.failed_requests))))
            (stat("Posts", counts.posts, None))
            (stat("Comments", counts.comments, None))
            (stat("Messages", counts.messages, None))
            (stat("Mail Accounts", counts.mail_accounts, None))
            (stat("Spotify Accounts", counts.spotify_accounts, None))
            (stat("Calendar Events", counts.calendar_events, None))
            (stat("Weather Logs", counts.weather_logs, None))
            (stat("Log Errors (24h)", counts.failed_events, Some(format!("events {}", counts.events))))
            (stat("Resumes", counts.resumes, None))
            (stat("Drive Assets", counts.assets, Some(bytes(counts.asset_bytes))))
        }
        @if page.can(Resource::User, Action::List) {
        div.card {
            h2.card-title { "최근 가입 사용자" }
            (table(
                &[column("Email"), column("Name"), column("Role"), column("Joined").class("nowrap")],
                users.into_iter().map(|user| [
                    html! { a href={ "/admin/users/" (user.id) } { (user.email) } },
                    cell(user.name),
                    cell(user.role.as_deref().unwrap_or("user")),
                    cell(time(user.created_at)),
                ]),
                NO_DATA,
            ))
        }
        }
        @if page.can(Resource::Log, Action::Read) {
        div.card {
            h2.card-title { "최근 API 요청" }
            (table(
                &[
                    column("Time").class("nowrap"),
                    column("Method").class("mono nowrap"),
                    column("Path").class("truncate"),
                    column("Status").class("num"),
                    column("Duration").class("num"),
                    column("Error"),
                ],
                requests.into_iter().map(|request| [
                    cell(time(request.created_at)),
                    cell(request.method),
                    mono(shortened(Some(&request.path), 60)),
                    cell(request.status_code),
                    html! { (or_dash(request.duration_ms)) " ms" },
                    or_dash(request.error_code),
                ]),
                NO_DATA,
            ))
        }
        div.card {
            h2.card-title { "최근 에러" }
            (table(
                &[
                    column("Time").class("nowrap"),
                    column("Method").class("mono nowrap"),
                    column("Path").class("truncate"),
                    column("Status").class("num"),
                    column("Error"),
                ],
                failures.into_iter().map(|request| [
                    cell(time(request.created_at)),
                    cell(request.method),
                    mono(shortened(Some(&request.path), 60)),
                    cell(request.status_code),
                    or_dash(request.error_code),
                ]),
                "최근 에러가 없습니다.",
            ))
        }
        div.card {
            h2.card-title { "최근 로그 이벤트 (ERROR+)" }
            (table(
                &[
                    column("Time").class("nowrap"),
                    column("Service").class("nowrap"),
                    column("Error Code"),
                    column("Severity").class("num"),
                    column("Device").class("mono nowrap"),
                    column("Resolved").class("nowrap"),
                ],
                events.into_iter().map(|event| [
                    cell(time(event.created_at)),
                    mono(event.service),
                    mono(event.error_code),
                    cell(event.severity),
                    or_dash(event.device_id),
                    cell(time(event.resolved_at)),
                ]),
                "최근 로그 이벤트가 없습니다.",
            ))
        }
        }
    };
    let heading = Heading {
        title: "Dashboard",
        subtitle: "전체 시스템 상태 요약",
        path: "/admin",
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}
