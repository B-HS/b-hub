use axum::{
    Router,
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use maud::{Html, html};
use sqlx::{FromRow, MySqlPool};
use strum::IntoEnumIterator;

use crate::{
    AppState,
    access::{Role, action, resource},
    error::{AppError, Result},
    extract::Id,
    pages::{
        format::{bytes, masked, mono, or_dash, shortened, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, Page, Problem, Site, finish},
        widgets::{Field, NO_DATA, Tone, badge, cell, column, filter_bar, pagination, table},
    },
    time::Timestamp,
};

const USERS: &str = "/admin/users";
const SESSIONS: &str = "/admin/sessions";
const TOKENS: &str = "/admin/api/tokens";
const REQUESTS: &str = "/admin/api/logs";
const RECENT_REQUESTS: u32 = 20;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/users", get(users))
        .route("/users/{id}", get(user))
        .route("/users/{id}/role", post(change_role))
        .route("/users/{id}/ban", post(change_ban))
        .route("/users/{id}/quota", post(change_quota))
        .route("/users/{id}/sessions/revoke-all", post(revoke_all_sessions_of_user))
        .route("/users/{id}/sessions/{session_id}/revoke", post(revoke_session_of_user))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}/revoke", post(revoke_session))
        .route("/sessions/user/{id}/revoke-all", post(revoke_all_sessions))
        .route("/api/tokens", get(tokens))
        .route("/api/tokens/{id}/revoke", post(revoke_token))
        .route("/api/logs", get(requests))
}

fn user_path(id: &str) -> String {
    format!("{USERS}/{id}")
}

/// Links to a user, showing the address of the user.
pub fn user_link(id: &str, email: impl maud::ToHtml) -> Html {
    html! { a href=(user_path(id)) { (email) } }
}

/// Links to a user whose address is not known.
pub fn unnamed_user_link(id: &str) -> Html {
    user_link(id, format!("{}…", id.chars().take(12).collect::<String>()))
}

#[derive(FromRow)]
struct UserRow {
    id: String,
    email: String,
    name: String,
    role: Option<String>,
    banned: Option<bool>,
    timezone: String,
    storage_quota_bytes: i64,
    created_at: Timestamp,
}

async fn users(AdminPage(page, ..): AdminPage<resource::User, action::List>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let role: Option<Role> = filters.text("role").and_then(|role| role.parse().ok());
    let role_options: Vec<_> = std::iter::once(("", "전체"))
        .chain(Role::iter().map(|role| (role.name(), role.name())))
        .collect();
    let listing = Listing {
        columns: "id, email, name, role, banned, timezone, storage_quota_bytes, created_at",
        from: "user",
        order: "created_at DESC",
    };
    let (users, total): (Vec<UserRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["email", "name"], filters.text("q"));
            if let Some(role) = role {
                conditions.when(true, &format!("FIND_IN_SET('{}', COALESCE(role, 'user'))", role.name()));
            }
            conditions.when(filters.choice("banned") == Some(true), "banned = 1");
            conditions.when(filters.choice("banned") == Some(false), "(banned = 0 OR banned IS NULL)");
        })
        .await?;
    let content = html! {
        (filter_bar(USERS, filters, &[
            Field::Text { name: "q", label: "검색", hint: "email or name" },
            Field::Choice { name: "role", label: "Role", options: &role_options },
            Field::Choice { name: "banned", label: "Banned", options: &[("", "전체"), ("y", "banned only"), ("n", "unbanned only")] },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("Email"),
                column("Name"),
                column("Role"),
                column("Banned"),
                column("TZ").class("nowrap"),
                column("Quota").class("num"),
                column("Joined").class("nowrap"),
            ],
            users.iter().map(|user| [
                user_link(&user.id, &user.email),
                cell(&user.name),
                role_badge(user.role.as_deref()),
                if user.banned == Some(true) { badge(Tone::Destructive, "banned") } else { badge(Tone::Muted, "—") },
                cell(&user.timezone),
                cell(bytes(user.storage_quota_bytes)),
                cell(time(user.created_at)),
            ]),
            NO_DATA,
        ))
        (pagination(USERS, filters, &["q", "role", "banned"], paging, total))
    };
    let heading = Heading {
        title: "Users",
        subtitle: "전체 사용자 관리",
        path: USERS,
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

fn role_badge(roles: Option<&str>) -> Html {
    let roles = roles.unwrap_or(Role::User.name());
    let is_admin = roles.split(',').any(|role| role == Role::Admin.name());
    badge(if is_admin { Tone::Destructive } else { Tone::Secondary }, roles)
}

struct UserDetail {
    id: String,
    name: String,
    email: String,
    email_verified: bool,
    role: Option<String>,
    ban_reason: Option<String>,
    ban_expires: Option<Timestamp>,
    timezone: String,
    storage_quota_bytes: i64,
    created_at: Timestamp,
}

async fn user(
    AdminPage(page, ..): AdminPage<resource::User, action::Get>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
) -> Result<Response> {
    let user = sqlx::query_as!(
        UserDetail,
        r#"
        SELECT id, name, email, email_verified AS "email_verified: bool", role, ban_reason, ban_expires, timezone, storage_quota_bytes,
               created_at
        FROM user
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(&database);
    let accounts = sqlx::query!(
        "SELECT provider_id, account_id, created_at FROM account WHERE user_id = ? ORDER BY id",
        id
    )
    .fetch_all(&database);
    let sessions = sqlx::query!(
        "SELECT id, ip_address, user_agent, created_at, expires_at FROM session WHERE user_id = ? ORDER BY created_at DESC",
        id
    )
    .fetch_all(&database);
    let requests = sqlx::query_as!(
        RequestRow,
        "
        SELECT user_id, method, path, status_code, ip, duration_ms, error_code, created_at
        FROM api_request_log
        WHERE user_id = ?
        ORDER BY created_at DESC
        LIMIT ?
        ",
        id,
        RECENT_REQUESTS
    )
    .fetch_all(&database);
    let (user, accounts, sessions, requests) = tokio::try_join!(user, accounts, sessions, requests)?;
    let user = user.ok_or(AppError::NotFound)?;

    let path = user_path(&user.id);
    let content = html! {
        div.cards-grid.cols-280 { (user_settings(&page, &user)) }
        div.card {
            h3.card-title-sm { "연결된 계정" }
            (table(
                &[column("Provider"), column("Account ID"), column("연결일")],
                accounts.into_iter().map(|account| [
                    cell(account.provider_id),
                    mono(account.account_id),
                    cell(time(account.created_at)),
                ]),
                "연결된 OAuth 계정이 없습니다.",
            ))
        }
        div.card {
            h3.card-title-sm { "활성 세션" }
            (table(
                &[
                    column("IP").class("mono nowrap"),
                    column("User Agent").class("truncate"),
                    column("Created").class("nowrap"),
                    column("Expires").class("nowrap"),
                    column(""),
                ],
                sessions.into_iter().map(|session| [
                    or_dash(session.ip_address),
                    or_dash(session.user_agent),
                    cell(time(session.created_at)),
                    cell(time(session.expires_at)),
                    page.action(&Action {
                        path: format!("{path}/sessions/{}/revoke", session.id),
                        label: "강제 만료",
                        is_destructive: true,
                        return_to: Some(&path),
                        ..Action::default()
                    }),
                ]),
                "활성 세션 없음.",
            ))
            form.mt-sm method="post" action={ (path) "/sessions/revoke-all" } data-confirm="이 사용자의 모든 세션을 만료할까요?" {
                (page.csrf_field())
                input type="hidden" name="returnTo" value=(path);
                button.btn.destructive type="submit" { "모든 세션 강제 만료" }
            }
        }
        (recent_requests(requests))
    };
    let heading = Heading {
        title: &user.email,
        subtitle: "사용자 상세 정보",
        path: USERS,
        parents: &[("/admin", "Admin"), (USERS, "Users")],
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

fn recent_requests(requests: Vec<RequestRow>) -> Html {
    html! {
        div.card {
            h3.card-title-sm { "최근 API 요청 (" (RECENT_REQUESTS) "건)" }
            (table(
                &[
                    column("Time").class("nowrap"),
                    column("Method").class("mono nowrap"),
                    column("Path").class("truncate"),
                    column("Status").class("num"),
                    column("ms").class("num"),
                    column("Error"),
                ],
                requests.into_iter().map(|request| [
                    cell(time(request.created_at)),
                    cell(request.method),
                    mono(shortened(Some(&request.path), 60)),
                    cell(request.status_code),
                    or_dash(request.duration_ms),
                    or_dash(request.error_code),
                ]),
                "API 요청 기록이 없습니다.",
            ))
        }
    }
}

fn user_settings(page: &Page, user: &UserDetail) -> Html {
    let path = user_path(&user.id);
    let roles: Vec<_> = user.role.as_deref().unwrap_or(Role::User.name()).split(',').collect();
    html! {
        div.card {
            h3.card-title-sm { "프로필" }
            dl.kv {
                dt { "ID" }
                dd.mono { (user.id) }
                dt { "Name" }
                dd { (user.name) }
                dt { "Email" }
                dd { (user.email) }
                dt { "Email Verified" }
                dd { (if user.email_verified { "YES" } else { "NO" }) }
                dt { "Role" }
                dd { (user.role.as_deref().unwrap_or("user")) }
                dt { "Timezone" }
                dd { (user.timezone) }
                dt { "Quota" }
                dd { (bytes(user.storage_quota_bytes)) }
                dt { "Created" }
                dd { (time(user.created_at)) }
            }
        }
        div.card {
            h3.card-title-sm { "Role 변경" }
            form.form-inline method="post" action={ (path) "/role" } {
                (page.csrf_field())
                @for role in Role::iter() {
                    div.field {
                        label.checkbox-row {
                            input type="checkbox" name="role" value=(role.name()) checked[roles.contains(&role.name())];
                            (role.name())
                        }
                    }
                }
                button.btn type="submit" { "저장" }
            }
        }
        div.card {
            h3.card-title-sm { "Ban 상태" }
            form.form-stack method="post" action={ (path) "/ban" } {
                (page.csrf_field())
                div.field {
                    label { "Reason" }
                    input.input name="reason" value=(user.ban_reason.as_deref().unwrap_or_default());
                }
                div.field {
                    label { "Expires (YYYY-MM-DD or empty)" }
                    input.input name="expires" value=(user.ban_expires.map_or_default(crate::pages::format::day));
                }
                div.hstack {
                    button.btn.destructive type="submit" name="action" value="ban" { "Ban" }
                    button.btn.outline type="submit" name="action" value="unban" { "Unban" }
                }
            }
        }
        div.card {
            h3.card-title-sm { "Storage Quota" }
            form.form-inline method="post" action={ (path) "/quota" } {
                (page.csrf_field())
                div.field {
                    label { "Bytes" }
                    input.input name="bytes" type="number" value=(user.storage_quota_bytes);
                }
                button.btn type="submit" { "저장" }
            }
        }
    }
}

async fn change_role(
    _: AdminPage<resource::User, action::SetRole>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
    form: Form,
) -> Result<Response> {
    let path = user_path(&id);
    let return_to = form.return_to(Site::Admin, &path);
    let Ok(roles) = form.all("role").map(str::parse).collect::<Result<Vec<Role>, _>>() else {
        return Ok(finish(return_to, Err(Problem::Validation)));
    };
    let roles: Vec<_> = roles.into_iter().map(Role::name).collect();
    let roles = if roles.is_empty() {
        Role::User.name().to_owned()
    } else {
        roles.join(",")
    };
    sqlx::query!("UPDATE user SET role = ?, updated_at = ? WHERE id = ?", roles, Timestamp::now(), id)
        .execute(&database)
        .await?;
    Ok(finish(return_to, Ok(())))
}

async fn change_ban(
    _: AdminPage<resource::User, action::Ban>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
    form: Form,
) -> Result<Response> {
    let path = user_path(&id);
    let return_to = form.return_to(Site::Admin, &path);
    let is_banned = form.text("action") == Some("ban");
    let expires: Option<Timestamp> = match form.text("expires").filter(|_| is_banned).map(str::parse).transpose() {
        Ok(expires) => expires,
        Err(_) => return Ok(finish(return_to, Err(Problem::Validation))),
    };
    let mut transaction = database.begin().await?;
    sqlx::query!(
        "UPDATE user SET banned = ?, ban_reason = ?, ban_expires = ?, updated_at = ? WHERE id = ?",
        is_banned,
        form.text("reason").filter(|_| is_banned),
        expires,
        Timestamp::now(),
        id
    )
    .execute(&mut *transaction)
    .await?;
    if is_banned {
        sqlx::query!("DELETE FROM session WHERE user_id = ?", id)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    Ok(finish(return_to, Ok(())))
}

async fn change_quota(
    _: AdminPage<resource::User, action::Update>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
    form: Form,
) -> Result<Response> {
    let path = user_path(&id);
    let return_to = form.return_to(Site::Admin, &path);
    let quota: i64 = form.number("bytes").unwrap_or_default();
    if quota < 0 {
        return Ok(finish(return_to, Err(Problem::Validation)));
    }
    sqlx::query!(
        "UPDATE user SET storage_quota_bytes = ?, updated_at = ? WHERE id = ?",
        quota,
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(finish(return_to, Ok(())))
}

async fn end_sessions(database: &MySqlPool, user_id: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM session WHERE user_id = ?", user_id)
        .execute(database)
        .await?;
    Ok(())
}

async fn end_session(database: &MySqlPool, id: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM session WHERE id = ?", id).execute(database).await?;
    Ok(())
}

async fn revoke_all_sessions_of_user(
    _: AdminPage<resource::Session, action::Revoke>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
    form: Form,
) -> Result<Response> {
    end_sessions(&database, &id).await?;
    Ok(finish(form.return_to(Site::Admin, &user_path(&id)), Ok(())))
}

async fn revoke_session_of_user(
    _: AdminPage<resource::Session, action::Revoke>,
    State(database): State<MySqlPool>,
    Path((id, session_id)): Path<(String, String)>,
    form: Form,
) -> Result<Response> {
    end_session(&database, &session_id).await?;
    Ok(finish(form.return_to(Site::Admin, &user_path(&id)), Ok(())))
}

async fn revoke_all_sessions(
    _: AdminPage<resource::Session, action::Revoke>,
    State(database): State<MySqlPool>,
    Id(user_id): Id<String>,
    form: Form,
) -> Result<Response> {
    end_sessions(&database, &user_id).await?;
    Ok(finish(form.return_to(Site::Admin, SESSIONS), Ok(())))
}

async fn revoke_session(
    _: AdminPage<resource::Session, action::Revoke>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
    form: Form,
) -> Result<Response> {
    end_session(&database, &id).await?;
    Ok(finish(form.return_to(Site::Admin, SESSIONS), Ok(())))
}

#[derive(FromRow)]
struct SessionRow {
    id: String,
    user_id: String,
    user_email: String,
    ip_address: Option<String>,
    user_agent: Option<String>,
    created_at: Timestamp,
    expires_at: Timestamp,
}

async fn sessions(AdminPage(page, ..): AdminPage<resource::Session, action::List>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "session.id, session.user_id, user.email AS user_email, session.ip_address, session.user_agent, session.created_at, \
                  session.expires_at",
        from: "session JOIN user ON user.id = session.user_id",
        order: "session.created_at DESC",
    };
    let (sessions, total): (Vec<SessionRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["user.email"], filters.text("q"));
        })
        .await?;
    let here = filters.address(SESSIONS, &["q"], paging);
    let revoke = |path: String, label| {
        page.action(&Action {
            path,
            label,
            is_destructive: true,
            return_to: Some(&here),
            ..Action::default()
        })
    };
    let content = html! {
        (filter_bar(SESSIONS, filters, &[Field::Text { name: "q", label: "이메일 검색", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("User"),
                column("IP").class("mono nowrap"),
                column("User Agent").class("truncate"),
                column("Created").class("nowrap"),
                column("Expires").class("nowrap"),
                column(""),
            ],
            sessions.iter().map(|session| [
                user_link(&session.user_id, &session.user_email),
                or_dash(session.ip_address.as_deref()),
                or_dash(session.user_agent.as_deref()),
                cell(time(session.created_at)),
                cell(time(session.expires_at)),
                html! {
                    div.row-actions {
                        (revoke(format!("{SESSIONS}/{}/revoke", session.id), "강제 만료"))
                        (revoke(format!("{SESSIONS}/user/{}/revoke-all", session.user_id), "전체 만료"))
                    }
                },
            ]),
            NO_DATA,
        ))
        (pagination(SESSIONS, filters, &["q"], paging, total))
    };
    let heading = Heading {
        title: "Sessions",
        subtitle: "전체 사용자의 활성 세션",
        path: SESSIONS,
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

#[derive(FromRow)]
struct TokenRow {
    id: i32,
    user_id: String,
    user_email: String,
    name: Option<String>,
    token: String,
    expires_at: Option<Timestamp>,
    last_used_at: Option<Timestamp>,
    created_at: Timestamp,
}

async fn tokens(AdminPage(page, ..): AdminPage<resource::ApiToken, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "api_token.id, api_token.user_id, user.email AS user_email, api_token.name, api_token.token, api_token.expires_at, \
                  api_token.last_used_at, api_token.created_at",
        from: "api_token JOIN user ON user.id = api_token.user_id",
        order: "api_token.created_at DESC",
    };
    let (tokens, total): (Vec<TokenRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["user.email", "api_token.name"], filters.text("q"));
        })
        .await?;
    let here = filters.address(TOKENS, &["q"], paging);
    let content = html! {
        (filter_bar(TOKENS, filters, &[
            Field::Text { name: "q", label: "검색 (email or token name)", hint: "" },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("User"),
                column("Name"),
                column("Token"),
                column("Expires").class("nowrap"),
                column("Last used").class("nowrap"),
                column("Created").class("nowrap"),
                column(""),
            ],
            tokens.iter().map(|token| [
                user_link(&token.user_id, &token.user_email),
                or_dash(token.name.as_deref()),
                mono(masked(&token.token)),
                cell(time(token.expires_at)),
                cell(time(token.last_used_at)),
                cell(time(token.created_at)),
                page.action(&Action {
                    path: format!("{TOKENS}/{}/revoke", token.id),
                    label: "취소",
                    is_destructive: true,
                    return_to: Some(&here),
                    ..Action::default()
                }),
            ]),
            NO_DATA,
        ))
        (pagination(TOKENS, filters, &["q"], paging, total))
    };
    let heading = Heading {
        title: "API Tokens",
        subtitle: "사용자별 발급된 API 토큰",
        path: TOKENS,
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

async fn revoke_token(
    _: AdminPage<resource::ApiToken, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    form: Form,
) -> Result<impl IntoResponse> {
    sqlx::query!("DELETE FROM api_token WHERE id = ?", id).execute(&database).await?;
    Ok(finish(form.return_to(Site::Admin, TOKENS), Ok(())))
}

#[derive(FromRow)]
struct RequestRow {
    user_id: Option<String>,
    method: String,
    path: String,
    status_code: i32,
    ip: Option<String>,
    duration_ms: Option<i32>,
    error_code: Option<String>,
    created_at: Timestamp,
}

async fn requests(AdminPage(page, ..): AdminPage<resource::Log, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "user_id, method, path, status_code, ip, duration_ms, error_code, created_at",
        from: "api_request_log",
        order: "created_at DESC",
    };
    let (requests, total): (Vec<RequestRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.equals("status_code", filters.number("status"));
            conditions.contains(&["path"], filters.text("path"));
            conditions.equals("user_id", filters.text("userId").map(str::to_owned));
            conditions.between("created_at", filters.since("from"), filters.until("to"));
        })
        .await?;
    let content = html! {
        (filter_bar(REQUESTS, filters, &[
            Field::Text { name: "path", label: "Path", hint: "/api/..." },
            Field::Number { name: "status", label: "Status" },
            Field::Text { name: "userId", label: "User ID", hint: "" },
            Field::Date { name: "from", label: "From" },
            Field::Date { name: "to", label: "To" },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("Time").class("nowrap"),
                column("Method").class("mono nowrap"),
                column("Path").class("truncate"),
                column("Status"),
                column("User"),
                column("IP").class("mono nowrap"),
                column("ms").class("num"),
                column("Error"),
            ],
            requests.iter().map(|request| [
                cell(time(request.created_at)),
                cell(&request.method),
                mono(shortened(Some(&request.path), 80)),
                status_badge(request.status_code),
                or_dash(request.user_id.as_deref().map(|id| user_link(id, short_id(id)))),
                or_dash(request.ip.as_deref()),
                or_dash(request.duration_ms),
                or_dash(request.error_code.as_deref()),
            ]),
            NO_DATA,
        ))
        (pagination(REQUESTS, filters, &["path", "status", "userId", "from", "to"], paging, total))
    };
    let heading = Heading {
        title: "Request Logs",
        subtitle: "/api/* 요청 로그",
        path: REQUESTS,
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

/// The beginning of an identifier, for lists that have no room for more.
pub fn short_id(id: &str) -> String {
    format!("{}…", id.chars().take(8).collect::<String>())
}

pub fn status_badge(status: i32) -> Html {
    let tone = match status {
        500.. => Tone::Destructive,
        400.. => Tone::Outline,
        _ => Tone::Success,
    };
    badge(tone, status)
}
