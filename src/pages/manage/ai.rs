use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};
use serde_json::json;

use crate::{
    AppState,
    ai::{Ai, Connection},
    error::Result,
    extract::Id,
    pages::{
        format::{or_dash, time},
        input::Input,
        page::{Action, Form, Heading, ManagePage, Problem, finish},
        widgets::{Tone, badge, cell, column, connection_tone, table},
    },
};

const PROVIDERS: &str = "/manage/ai/providers";
const PROVIDER_NAMES: [&str; 3] = ["codex", "anthropic", "ollama"];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ai/providers", get(providers).post(connect))
        .route("/ai/providers/{id}/delete", post(delete))
}

/// Shows which providers are connected.
pub fn connection_overview(connections: &[Connection]) -> Html {
    html! {
        div.hstack.wrap {
            @for name in PROVIDER_NAMES {
                @let status = connections.iter().find(|connection| connection.provider == name).map(|connection| connection.status.as_str());
                span.inline-hstack {
                    (badge(status.map_or(Tone::Muted, connection_tone), name))
                    span.text-muted { (status.unwrap_or("미연동")) }
                }
            }
        }
    }
}

/// A field for something that browsers must not fill in or show.
fn secret_field(id: &str, name: &str, label: &str) -> Html {
    html! {
        div.field {
            label for=(id) { (label) }
            input.input.input-block id=(id) type="password" name=(name) autocomplete="new-password";
        }
    }
}

async fn providers(ManagePage(page): ManagePage, State(ai): State<Ai>) -> Result<Response> {
    let heading = Heading {
        title: "AI Providers",
        subtitle: "내 AI 프로바이더 연결 관리",
        path: PROVIDERS,
        ..Heading::default()
    };
    if !ai.is_configured() {
        let content = html! {
            div.banner.err role="alert" { "AI 기능이 아직 구성되지 않았습니다. 관리자에게 문의해 주세요." }
        };
        return Ok(page.show(&heading, &content));
    }
    let connections = ai.connections(&page.user.id).await?;
    let content = html! {
        div.card {
            h2.card-title { "프로바이더 연결 상태" }
            (connection_overview(&connections))
        }
        div.card {
            h3.card-title-sm { "프로바이더 연결" }
            form.form-stack method="post" action=(PROVIDERS) {
                (page.csrf_field())
                div.hstack.wrap {
                    div.field {
                        label for="ai-provider" { "Provider" }
                        select #ai-provider.select name="provider" {
                            @for name in PROVIDER_NAMES { option value=(name) { (name) } }
                        }
                    }
                    div.field.field-grow {
                        label for="ai-display-name" { "Display name (선택)" }
                        input #ai-display-name.input.input-block name="displayName" maxlength="100" placeholder="예: 개인 Anthropic"
                            autocomplete="new-password";
                    }
                }
                (secret_field("ai-api-key", "apiKey", "API Key (anthropic·ollama)"))
                (secret_field("ai-access-token", "accessToken", "Access Token (codex 필수)"))
                div.field {
                    label for="ai-account-id" { "Account ID (codex·선택 — 미입력 시 자동 조회)" }
                    input #ai-account-id.input.input-block name="accountId" maxlength="255" autocomplete="new-password";
                }
                (secret_field("ai-id-token", "idToken", "ID Token (codex OAuth 방식만)"))
                (secret_field("ai-refresh-token", "refreshToken", "Refresh Token (codex OAuth 방식만)"))
                div { button.btn type="submit" { "연결" } }
            }
            p.text-muted.mt-sm {
                "codex 는 두 방식 중 하나 — Access Token 단독(발급 토큰 하나만 붙여넣기, Account ID 는 자동 조회되며 만료 시 재등록) 또는 OAuth(Access \
                 + ID + Refresh Token 3개, 자동 갱신). anthropic·ollama 는 API Key 를 입력합니다. 등록 전 자격증명을 검증하며, 이미 연결된 프로바이더는 \
                 자격증명이 갱신(재인증)됩니다."
            }
        }
        (table(
            &[
                column("Provider"),
                column("Auth"),
                column("Status"),
                column("Detail").class("truncate"),
                column("Name"),
                column("Last used").class("nowrap"),
                column("Created").class("nowrap"),
                column(""),
            ],
            connections.iter().map(|connection| [
                badge(Tone::Secondary, &connection.provider),
                cell(&connection.auth_type),
                badge(connection_tone(&connection.status), &connection.status),
                or_dash(connection.status_detail.as_ref()),
                or_dash(Some(&connection.display_name).filter(|name| **name != connection.provider)),
                cell(time(connection.last_used_at)),
                cell(time(connection.created_at)),
                page.action(&Action {
                    path: format!("{PROVIDERS}/{}/delete", connection.id),
                    label: "삭제",
                    is_destructive: true,
                    question: Some("이 프로바이더 연결을 삭제할까요?"),
                    return_to: Some(PROVIDERS),
                    ..Action::default()
                }),
            ]),
            "연결된 프로바이더가 없습니다.",
        ))
    };
    Ok(page.show(&heading, &content))
}

async fn connect(ManagePage(page): ManagePage, State(ai): State<Ai>, form: Form) -> Response {
    let credentials = if form.text("provider") == Some("codex") {
        json!({
            "idToken": form.text("idToken"),
            "accessToken": form.text("accessToken"),
            "refreshToken": form.text("refreshToken"),
            "accountId": form.text("accountId"),
        })
    } else {
        json!({ "apiKey": form.text("apiKey") })
    };
    let connection = Input::default()
        .with("provider", form.text("provider"))
        .with("displayName", form.text("displayName"))
        .with("credentials", credentials)
        .check();
    let outcome = match connection {
        Ok(connection) => ai.connect(&page.user.id, connection).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(PROVIDERS, outcome)
}

async fn delete(ManagePage(page): ManagePage, State(ai): State<Ai>, Id(id): Id, _: Form) -> Response {
    finish(PROVIDERS, ai.delete_connection(&page.user.id, id).await.map_err(Problem::from))
}
