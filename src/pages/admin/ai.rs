use axum::{
    Router,
    extract::State,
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
        format::{mono, or_dash, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, Site, finish},
        widgets::{Field, Tone, badge, cell, column, connection_tone, filter_bar, pagination, table, yes_no},
    },
    time::Timestamp,
};

const PROVIDERS: &str = "/admin/ai/providers";
const SESSIONS: &str = "/admin/ai/sessions";
const PROMPTS: &str = "/admin/ai/prompts";
const PROVIDER_NAMES: [(&str, &str); 4] = [("", "All"), ("codex", "codex"), ("anthropic", "anthropic"), ("ollama", "ollama")];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ai/providers", get(providers))
        .route("/ai/providers/{id}/status", post(change_status))
        .route("/ai/providers/{id}/delete", post(delete))
        .route("/ai/sessions", get(sessions))
        .route("/ai/prompts", get(prompts))
}

#[derive(FromRow)]
struct ProviderRow {
    id: i32,
    user_id: String,
    user_email: Option<String>,
    provider: String,
    auth_type: String,
    status: String,
    status_detail: Option<String>,
    display_name: Option<String>,
    last_used_at: Option<Timestamp>,
    models_fetched_at: Option<Timestamp>,
}

async fn providers(AdminPage(page, ..): AdminPage<resource::Ai, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let page = page.saying("처리되었습니다.");
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "ai_providers.id, ai_providers.user_id, user.email AS user_email, ai_providers.provider, ai_providers.auth_type, \
                  ai_providers.status, ai_providers.status_detail, ai_providers.display_name, ai_providers.last_used_at, \
                  ai_providers.models_fetched_at",
        from: "ai_providers LEFT JOIN user ON user.id = ai_providers.user_id",
        order: "ai_providers.created_at DESC",
    };
    let (providers, total): (Vec<ProviderRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["user.email"], filters.text("q"));
            conditions.equals("ai_providers.provider", filters.text("provider").map(str::to_owned));
            conditions.equals("ai_providers.status", filters.text("status").map(str::to_owned));
        })
        .await?;
    let names = ["q", "provider", "status"];
    let here = filters.address(PROVIDERS, &names, paging);
    let content = html! {
        (filter_bar(PROVIDERS, filters, &[
            Field::Text { name: "q", label: "User", hint: "email" },
            Field::Choice { name: "provider", label: "Provider", options: &PROVIDER_NAMES },
            Field::Choice {
                name: "status",
                label: "Status",
                options: &[("", "All"), ("active", "active"), ("reauth_required", "reauth_required"), ("disabled", "disabled")],
            },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("User").class("nowrap"),
                column("Provider"),
                column("Auth"),
                column("Status"),
                column("Detail").class("truncate"),
                column("Name"),
                column("Last used").class("nowrap"),
                column("Models fetched").class("nowrap"),
                column(""),
            ],
            providers.iter().map(|provider| {
                let (label, next) = if provider.status == "active" { ("비활성", "disabled") } else { ("활성", "active") };
                [
                    cell(provider.user_email.as_ref().unwrap_or(&provider.user_id)),
                    mono(&provider.provider),
                    cell(&provider.auth_type),
                    badge(connection_tone(&provider.status), &provider.status),
                    or_dash(provider.status_detail.as_ref()),
                    or_dash(provider.display_name.as_ref()),
                    cell(time(provider.last_used_at)),
                    cell(time(provider.models_fetched_at)),
                    html! {
                        (page.action(&Action {
                            path: format!("{PROVIDERS}/{}/status", provider.id),
                            label,
                            fields: &[("status", next)],
                            return_to: Some(&here),
                            ..Action::default()
                        }))
                        (page.action(&Action {
                            path: format!("{PROVIDERS}/{}/delete", provider.id),
                            label: "삭제",
                            is_destructive: true,
                            question: Some("이 연결을 삭제할까요?"),
                            return_to: Some(&here),
                            ..Action::default()
                        }))
                    },
                ]
            }),
            "연결된 AI 프로바이더가 없습니다.",
        ))
        (pagination(PROVIDERS, filters, &names, paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "AI Providers",
            subtitle: "사용자 AI 프로바이더 연결",
            path: PROVIDERS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn change_status(
    _: AdminPage<resource::Ai, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    form: Form,
) -> Result<Response> {
    let status = if form.text("status") == Some("active") {
        "active"
    } else {
        "disabled"
    };
    sqlx::query!(
        "UPDATE ai_providers SET status = ?, status_detail = NULL, updated_at = ? WHERE id = ?",
        status,
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(finish(form.return_to(Site::Admin, PROVIDERS), Ok(())))
}

async fn delete(_: AdminPage<resource::Ai, action::Delete>, State(database): State<MySqlPool>, Id(id): Id, form: Form) -> Result<Response> {
    sqlx::query!("DELETE FROM ai_providers WHERE id = ?", id).execute(&database).await?;
    Ok(finish(form.return_to(Site::Admin, PROVIDERS), Ok(())))
}

#[derive(FromRow)]
struct SessionRow {
    user_id: String,
    user_email: Option<String>,
    provider: String,
    model_id: String,
    title: Option<String>,
    feature_key: Option<String>,
    last_message_at: Option<Timestamp>,
    created_at: Timestamp,
}

async fn sessions(AdminPage(page, ..): AdminPage<resource::Ai, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "ai_sessions.user_id, user.email AS user_email, ai_sessions.provider, ai_sessions.model_id, ai_sessions.title, \
                  ai_sessions.feature_key, ai_sessions.last_message_at, ai_sessions.created_at",
        from: "ai_sessions LEFT JOIN user ON user.id = ai_sessions.user_id",
        order: "ai_sessions.created_at DESC",
    };
    let (sessions, total): (Vec<SessionRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["user.email"], filters.text("q"));
            conditions.equals("ai_sessions.provider", filters.text("provider").map(str::to_owned));
        })
        .await?;
    let content = html! {
        (filter_bar(SESSIONS, filters, &[
            Field::Text { name: "q", label: "User", hint: "email" },
            Field::Choice { name: "provider", label: "Provider", options: &PROVIDER_NAMES },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("User").class("nowrap"),
                column("Provider"),
                column("Model"),
                column("Title").class("truncate"),
                column("Feature"),
                column("Last message").class("nowrap"),
                column("Created").class("nowrap"),
            ],
            sessions.iter().map(|session| [
                cell(session.user_email.as_ref().unwrap_or(&session.user_id)),
                mono(&session.provider),
                mono(&session.model_id),
                or_dash(session.title.as_ref()),
                or_dash(session.feature_key.as_ref()),
                cell(time(session.last_message_at)),
                cell(time(session.created_at)),
            ]),
            "세션이 없습니다.",
        ))
        (pagination(SESSIONS, filters, &["q", "provider"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "AI Sessions",
            subtitle: "AI 채팅 세션",
            path: SESSIONS,
            ..Heading::default()
        },
        &content,
    ))
}

#[derive(FromRow)]
struct PromptRow {
    user_id: String,
    user_email: Option<String>,
    name: String,
    stage: String,
    feature_key: Option<String>,
    sort_order: i32,
    is_active: bool,
    created_at: Timestamp,
}

async fn prompts(AdminPage(page, ..): AdminPage<resource::Ai, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "ai_prompts.user_id, user.email AS user_email, ai_prompts.name, ai_prompts.stage, ai_prompts.feature_key, \
                  ai_prompts.sort_order, ai_prompts.is_active, ai_prompts.created_at",
        from: "ai_prompts LEFT JOIN user ON user.id = ai_prompts.user_id",
        order: "ai_prompts.created_at DESC",
    };
    let (prompts, total): (Vec<PromptRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["user.email", "ai_prompts.name"], filters.text("q"));
            conditions.equals("ai_prompts.stage", filters.text("stage").map(str::to_owned));
        })
        .await?;
    let content = html! {
        (filter_bar(PROMPTS, filters, &[
            Field::Text { name: "q", label: "Search", hint: "email·name" },
            Field::Choice {
                name: "stage",
                label: "Stage",
                options: &[("", "All"), ("system", "system"), ("context", "context"), ("user", "user"), ("assistant", "assistant")],
            },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("User").class("nowrap"),
                column("Name"),
                column("Stage"),
                column("Feature"),
                column("Order"),
                column("Active"),
                column("Created").class("nowrap"),
            ],
            prompts.iter().map(|prompt| [
                cell(prompt.user_email.as_ref().unwrap_or(&prompt.user_id)),
                cell(&prompt.name),
                badge(Tone::Outline, &prompt.stage),
                or_dash(prompt.feature_key.as_ref()),
                cell(prompt.sort_order),
                cell(yes_no(prompt.is_active)),
                cell(time(prompt.created_at)),
            ]),
            "프롬프트가 없습니다.",
        ))
        (pagination(PROMPTS, filters, &["q", "stage"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "AI Prompts",
            subtitle: "사용자 프롬프트 템플릿",
            path: PROMPTS,
            ..Heading::default()
        },
        &content,
    ))
}
