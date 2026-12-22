use axum::{
    Router,
    extract::{Path, State},
    response::Response,
    routing::{get, post},
};
use maud::html;
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::Id,
    pages::{
        admin::identity::{status_badge, user_link},
        format::{masked, mono, or_dash, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, finish},
        widgets::{Field, NO_DATA, cell, column, filter_bar, pagination, stat, table},
    },
    time::Timestamp,
};

const KEYS: &str = "/admin/weather/keys";
const LOGS: &str = "/admin/weather/logs";
const CACHE: &str = "/admin/weather/cache";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/weather/keys", get(keys))
        .route("/weather/keys/{id}/revoke", post(revoke_key))
        .route("/weather/logs", get(logs))
        .route("/weather/cache", get(cache))
        .route("/weather/cache/{nx}/{ny}/drop", post(drop_grid))
}

#[derive(FromRow)]
struct KeyRow {
    id: i32,
    user_id: String,
    user_email: String,
    name: Option<String>,
    token: String,
    daily_limit: i32,
    expires_at: Option<Timestamp>,
    last_used_at: Option<Timestamp>,
}

async fn keys(AdminPage(page, ..): AdminPage<resource::Weather, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "weather_api_key.id, weather_api_key.user_id, user.email AS user_email, weather_api_key.name, weather_api_key.token, \
                  weather_api_key.daily_limit, weather_api_key.expires_at, weather_api_key.last_used_at",
        from: "weather_api_key JOIN user ON user.id = weather_api_key.user_id",
        order: "weather_api_key.created_at DESC",
    };
    let (keys, total): (Vec<KeyRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["user.email", "weather_api_key.name"], filters.text("q"));
        })
        .await?;
    let content = html! {
        (filter_bar(KEYS, filters, &[Field::Text { name: "q", label: "검색", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("User"),
                column("Name"),
                column("Token"),
                column("Daily limit").class("num"),
                column("Last used").class("nowrap"),
                column("Expires").class("nowrap"),
                column(""),
            ],
            keys.iter().map(|key| [
                user_link(&key.user_id, &key.user_email),
                or_dash(key.name.as_ref()),
                mono(masked(&key.token)),
                cell(key.daily_limit),
                cell(time(key.last_used_at)),
                cell(time(key.expires_at)),
                page.action(&Action {
                    path: format!("{KEYS}/{}/revoke", key.id),
                    label: "취소",
                    is_destructive: true,
                    return_to: Some(KEYS),
                    ..Action::default()
                }),
            ]),
            NO_DATA,
        ))
        (pagination(KEYS, filters, &["q"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Weather API Keys",
            subtitle: "기상 API 키 발급 현황",
            path: KEYS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn revoke_key(
    _: AdminPage<resource::Weather, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    _: Form,
) -> Result<Response> {
    sqlx::query!("DELETE FROM weather_api_key WHERE id = ?", id)
        .execute(&database)
        .await?;
    Ok(finish(KEYS, Ok(())))
}

#[derive(FromRow)]
struct LogRow {
    endpoint: String,
    nx: Option<i32>,
    ny: Option<i32>,
    status_code: i32,
    duration_ms: Option<i32>,
    error_code: Option<String>,
    created_at: Timestamp,
}

async fn logs(AdminPage(page, ..): AdminPage<resource::Weather, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "endpoint, nx, ny, status_code, duration_ms, error_code, created_at",
        from: "weather_api_log",
        order: "created_at DESC",
    };
    let (logs, total): (Vec<LogRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.equals("status_code", filters.number("status"));
            conditions.contains(&["endpoint"], filters.text("endpoint"));
            conditions.equals("user_id", filters.text("userId").map(str::to_owned));
            conditions.between("created_at", filters.since("from"), filters.until("to"));
        })
        .await?;
    let content = html! {
        (filter_bar(LOGS, filters, &[
            Field::Text { name: "endpoint", label: "Endpoint", hint: "" },
            Field::Number { name: "status", label: "Status" },
            Field::Text { name: "userId", label: "User ID", hint: "" },
            Field::Date { name: "from", label: "From" },
            Field::Date { name: "to", label: "To" },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("Time").class("nowrap"),
                column("Endpoint").class("mono"),
                column("Grid").class("mono"),
                column("Status"),
                column("ms").class("num"),
                column("Error"),
            ],
            logs.iter().map(|log| [
                cell(time(log.created_at)),
                cell(&log.endpoint),
                html! { (or_dash(log.nx)) "," (or_dash(log.ny)) },
                status_badge(log.status_code),
                or_dash(log.duration_ms),
                or_dash(log.error_code.as_ref()),
            ]),
            NO_DATA,
        ))
        (pagination(LOGS, filters, &["endpoint", "status", "userId", "from", "to"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Weather Logs",
            subtitle: "기상 API 호출 로그",
            path: LOGS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn cache(AdminPage(page, ..): AdminPage<resource::Weather, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let counts = sqlx::query!(
        "
        SELECT (SELECT COUNT(*) FROM weather_current) AS `current!: i64`,
            (SELECT COUNT(*) FROM weather_ultra) AS `ultra!: i64`,
            (SELECT COUNT(*) FROM weather_short) AS `short!: i64`
        "
    )
    .fetch_one(&database);
    let grids = sqlx::query!(
        "
        SELECT nx, ny, MAX(base_date) AS `base_date!: String`, MAX(base_time) AS `base_time!: String`, COUNT(*) AS `rows!: i64`
        FROM weather_current
        GROUP BY nx, ny
        ORDER BY MAX(created_at) DESC
        LIMIT 50
        "
    )
    .fetch_all(&database);
    let (counts, grids) = tokio::try_join!(counts, grids)?;
    let content = html! {
        div.cards-grid {
            (stat("Current rows", counts.current, None))
            (stat("Ultra rows", counts.ultra, None))
            (stat("Short rows", counts.short, None))
        }
        (table(
            &[
                column("Grid (nx,ny)").class("mono"),
                column("Last base date").class("mono"),
                column("Last base time").class("mono"),
                column("Rows").class("num"),
                column(""),
            ],
            grids.iter().map(|grid| [
                html! { (grid.nx) ", " (grid.ny) },
                cell(&grid.base_date),
                cell(&grid.base_time),
                cell(grid.rows),
                page.action(&Action {
                    path: format!("{CACHE}/{}/{}/drop", grid.nx, grid.ny),
                    label: "drop",
                    is_destructive: true,
                    return_to: Some(CACHE),
                    ..Action::default()
                }),
            ]),
            "캐시된 격자 없음.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Weather Cache",
            subtitle: "격자별 캐시 상태",
            path: CACHE,
            ..Heading::default()
        },
        &content,
    ))
}

async fn drop_grid(
    _: AdminPage<resource::Weather, action::Delete>,
    State(database): State<MySqlPool>,
    Path((nx, ny)): Path<(i32, i32)>,
    _: Form,
) -> Result<Response> {
    let current = sqlx::query!("DELETE FROM weather_current WHERE nx = ? AND ny = ?", nx, ny).execute(&database);
    let ultra = sqlx::query!("DELETE FROM weather_ultra WHERE nx = ? AND ny = ?", nx, ny).execute(&database);
    let short = sqlx::query!("DELETE FROM weather_short WHERE nx = ? AND ny = ?", nx, ny).execute(&database);
    tokio::try_join!(current, ultra, short)?;
    Ok(finish(CACHE, Ok(())))
}
