use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use chrono::TimeDelta;
use maud::{Html, html};
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::Id,
    logs::Logs,
    metrics::{NewMetricsToken, Scope},
    pages::{
        format::{mono, or_dash, shortened, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, Page, Problem, Site, finish, reveal},
        widgets::{Field, Tone, badge, cell, column, filter_bar, pagination, revealed, table},
    },
    state::SharedMetrics,
    time::Timestamp,
};

const EVENTS: &str = "/admin/logs";
const TOKENS: &str = "/admin/metrics/tokens";
const MAX_ALIAS_CHARS: usize = 100;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/logs", get(events))
        .route("/logs/{id}/resolve", post(resolve_event))
        .route("/metrics/tokens", get(tokens).post(create_token))
        .route("/metrics/tokens/{id}/revoke", post(revoke_token))
}

#[derive(FromRow)]
struct EventRow {
    id: i64,
    service: String,
    error_code: String,
    error_description: Option<String>,
    severity: i32,
    device_id: Option<String>,
    resolved_at: Option<Timestamp>,
    created_at: Timestamp,
}

fn severity_badge(severity: i32) -> Html {
    let (tone, label) = match severity {
        50.. => (Tone::Destructive, "FATAL"),
        40.. => (Tone::Destructive, "ERROR"),
        30.. => (Tone::Outline, "WARN"),
        20.. => (Tone::Success, "INFO"),
        _ => (Tone::Success, "DEBUG"),
    };
    badge(tone, label)
}

async fn events(AdminPage(page, ..): AdminPage<resource::Log, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let page = page.saying("해소 처리되었습니다.");
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "id, service, error_code, error_description, severity, device_id, resolved_at, created_at",
        from: "log_events",
        order: "created_at DESC",
    };
    let (events, total): (Vec<EventRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.equals("service", filters.text("service").map(str::to_owned));
            conditions.at_least("severity", filters.number("severity"));
            conditions.equals("device_id", filters.text("deviceId").map(str::to_owned));
            conditions.when(filters.choice("unresolved") == Some(true), "resolved_at IS NULL");
            conditions.when(filters.choice("unresolved") == Some(false), "resolved_at IS NOT NULL");
            conditions.between("created_at", filters.since("from"), filters.until("to"));
        })
        .await?;
    let names = ["service", "severity", "deviceId", "unresolved", "from", "to"];
    let here = filters.address(EVENTS, &names, paging);
    let content = html! {
        (filter_bar(EVENTS, filters, &[
            Field::Text { name: "service", label: "Service", hint: "b-hub-..." },
            Field::Choice {
                name: "severity",
                label: "Min severity",
                options: &[("", "All"), ("30", "WARN+"), ("40", "ERROR+"), ("50", "FATAL")],
            },
            Field::Text { name: "deviceId", label: "Device", hint: "" },
            Field::Choice {
                name: "unresolved",
                label: "Resolved",
                options: &[("", "All"), ("y", "Unresolved"), ("n", "Resolved")],
            },
            Field::Date { name: "from", label: "From" },
            Field::Date { name: "to", label: "To" },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("Time").class("nowrap"),
                column("Severity"),
                column("Service").class("nowrap"),
                column("Error Code"),
                column("Description").class("truncate"),
                column("Device").class("mono nowrap"),
                column("Resolved").class("nowrap"),
                column(""),
            ],
            events.iter().map(|event| [
                cell(time(event.created_at)),
                severity_badge(event.severity),
                mono(&event.service),
                mono(&event.error_code),
                cell(shortened(event.error_description.as_deref(), 70)),
                or_dash(event.device_id.as_deref()),
                cell(time(event.resolved_at)),
                or_dash(event.resolved_at.is_none().then(|| page.action(&Action {
                    path: format!("{EVENTS}/{}/resolve", event.id),
                    label: "해소",
                    return_to: Some(&here),
                    ..Action::default()
                }))),
            ]),
            "로그 이벤트가 없습니다.",
        ))
        (pagination(EVENTS, filters, &names, paging, total))
    };
    let heading = Heading {
        title: "Log Events",
        subtitle: "b-hub 통합 에러·이벤트 로그",
        path: EVENTS,
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

async fn resolve_event(
    _: AdminPage<resource::Log, action::Write>,
    State(logs): State<Logs>,
    Id(id): Id<i64>,
    form: Form,
) -> Result<Response> {
    logs.resolve(id, Timestamp::now()).await?;
    Ok(finish(form.return_to(Site::Admin, EVENTS), Ok(())))
}

fn new_token_form(page: &Page) -> Html {
    html! {
        div.card {
            h3.card-title-sm { "새 토큰 발급" }
            form.form-inline method="post" action=(TOKENS) {
                (page.csrf_field())
                div.field.field-grow {
                    label for="metrics-alias" { "별칭" }
                    input #metrics-alias .input.input-block name="alias" maxlength=(MAX_ALIAS_CHARS) required placeholder="예: demo-mbp";
                }
                div.field {
                    label for="metrics-scope" { "Scope" }
                    select #metrics-scope .input name="scope" {
                        option value="client" { "client (수집 전용)" }
                        option value="admin" { "admin (수집+조회+토큰 관리)" }
                    }
                }
                div.field {
                    label for="metrics-expires" { "만료일 (일, 선택)" }
                    input #metrics-expires .input name="expiresInDays" type="number" min="1" max="3650" placeholder="무기한";
                }
                div.field {
                    label for="metrics-limit" { "일일 한도 (선택)" }
                    input #metrics-limit .input name="dailyLimit" type="number" min="1" placeholder="20000";
                }
                button.btn type="submit" { "발급" }
            }
        }
    }
}

async fn tokens(
    AdminPage(mut page, ..): AdminPage<resource::Metrics, action::Read>,
    State(metrics): State<Option<SharedMetrics>>,
) -> Result<Response> {
    let secret = page.take_revealed(TOKENS);
    let tokens = match &metrics {
        Some(metrics) => metrics.tokens().await?,
        None => Vec::new(),
    };
    let content = html! {
        @if metrics.is_none() {
            div.card {
                p.text-muted { "MONGODB_URI 가 설정되지 않아 metrics 도메인이 비활성 상태입니다." }
            }
        }
        @if let Some(secret) = secret {
            (revealed("발급된 metrics 토큰", &secret, "이 토큰은 다시 표시되지 않습니다. 안전한 곳에 보관해 주세요."))
        }
        @if metrics.is_some() { (new_token_form(&page)) }
        (table(
            &[
                column("Alias"),
                column("Scope"),
                column("Daily limit").class("num"),
                column("Expires").class("nowrap"),
                column("Last used").class("nowrap"),
                column("Status"),
                column("Created").class("nowrap"),
                column(""),
            ],
            tokens.iter().map(|token| [
                cell(&token.alias),
                badge(if token.scope == "admin" { Tone::Destructive } else { Tone::Secondary }, &token.scope),
                cell(token.daily_limit),
                cell(time(token.expires_at)),
                cell(time(token.last_used_at)),
                if token.revoked_at.is_some() { badge(Tone::Muted, "revoked") } else { badge(Tone::Success, "active") },
                cell(time(token.created_at)),
                or_dash(token.revoked_at.is_none().then(|| page.action(&Action {
                    path: format!("{TOKENS}/{}/revoke", token.id),
                    label: "폐기",
                    is_destructive: true,
                    return_to: Some(TOKENS),
                    ..Action::default()
                }))),
            ]),
            "발급된 토큰이 없습니다.",
        ))
    };
    let heading = Heading {
        title: "Metrics Tokens",
        subtitle: "machboard 수집·조회 토큰 (scope: client / admin)",
        path: TOKENS,
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

async fn create_token(
    _: AdminPage<resource::Metrics, action::Write>,
    State(metrics): State<Option<SharedMetrics>>,
    form: Form,
) -> Result<Response> {
    let Some(metrics) = metrics else {
        return Ok(finish(TOKENS, Err(Problem::NotConfigured)));
    };
    let Some(alias) = form.text("alias").filter(|alias| alias.chars().count() <= MAX_ALIAS_CHARS) else {
        return Ok(finish(TOKENS, Err(Problem::Validation)));
    };
    let new = NewMetricsToken {
        alias: alias.to_owned(),
        scope: if form.text("scope") == Some("admin") {
            Scope::Admin
        } else {
            Scope::Client
        },
        lifetime: form.number("expiresInDays").filter(|days| *days > 0).and_then(TimeDelta::try_days),
        daily_limit: form.number("dailyLimit").filter(|limit| *limit > 0),
    };
    let (_, secret) = metrics.create_token(new).await?;
    Ok(reveal(TOKENS, &secret))
}

async fn revoke_token(
    _: AdminPage<resource::Metrics, action::Delete>,
    State(metrics): State<Option<SharedMetrics>>,
    Id(id): Id,
    _: Form,
) -> Result<Response> {
    let Some(metrics) = metrics else {
        return Ok(finish(TOKENS, Err(Problem::NotConfigured)));
    };
    metrics.revoke_token(id).await?;
    Ok(finish(TOKENS, Ok(())))
}
