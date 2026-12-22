use axum::{Router, extract::State, response::Response, routing::get};
use maud::html;
use sqlx::MySqlPool;

use super::ai::connection_overview;
use crate::{
    AppState,
    ai::Ai,
    error::Result,
    pages::{
        page::{Heading, ManagePage},
        widgets::stat,
    },
};

pub fn router() -> Router<AppState> {
    Router::new().route("/", get(show))
}

async fn show(ManagePage(page): ManagePage, State(database): State<MySqlPool>, State(ai): State<Ai>) -> Result<Response> {
    let user = &page.user;
    let counts = sqlx::query!(
        "
        SELECT (SELECT COUNT(*) FROM api_token WHERE user_id = ?) AS `tokens!: i64`,
            (SELECT COUNT(*) FROM weather_api_key WHERE user_id = ?) AS `weather_keys!: i64`,
            (SELECT COUNT(*) FROM mail_accounts WHERE user_id = ?) AS `mail_accounts!: i64`
        ",
        user.id,
        user.id,
        user.id
    )
    .fetch_one(&database);
    let (counts, connections) = tokio::try_join!(counts, ai.connections(&user.id))?;
    let content = html! {
        div.card {
            h2.card-title { "내 계정" }
            dl.kv {
                dt { "Email" }
                dd { (user.email) }
                dt { "Name" }
                dd { (user.name) }
                dt { "Role" }
                dd { (user.role.as_deref().unwrap_or("user")) }
            }
        }
        div.cards-grid {
            (stat("AI Providers Connected", connections.len(), None))
            (stat("API Tokens", counts.tokens, None))
            (stat("Weather Keys", counts.weather_keys, None))
            (stat("Mail Accounts", counts.mail_accounts, None))
        }
        div.card {
            h2.card-title { "AI 프로바이더 연결" }
            @if ai.is_configured() {
                (connection_overview(&connections))
            } @else {
                p.text-muted { "AI 기능이 아직 구성되지 않았습니다." }
            }
        }
    };
    let heading = Heading {
        title: "Overview",
        subtitle: "내 계정과 연동 상태 요약",
        path: "/manage",
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}
