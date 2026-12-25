use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::html;

use super::{account_form, delete_button};
use crate::{
    AppState,
    error::Result,
    extract::Id,
    pages::{
        format::{mono, or_dash, time},
        input::Input,
        page::{Form, Heading, ManagePage, Problem, finish},
        widgets::{cell, column, switch, table},
    },
    spotify::Spotify,
};

const ACCOUNTS: &str = "/manage/spotify/accounts";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/spotify/accounts", get(accounts))
        .route("/spotify/accounts/{id}/update", post(update))
        .route("/spotify/accounts/{id}/delete", post(delete))
}

async fn accounts(ManagePage(page): ManagePage, State(spotify): State<Spotify>) -> Result<Response> {
    let accounts = spotify.accounts(&page.user.id).await?;
    let content = html! {
        div.card {
            h2.card-title { "계정 연결" }
            p.text-muted { "Spotify 계정으로 로그인해 재생 정보 접근을 연결합니다." }
            a.btn href="/api/spotify/accounts/connect" { "Spotify 연결" }
        }
        (table(
            &[
                column("Spotify User"),
                column("Name"),
                column("Email"),
                column("Active"),
                column("Created").class("nowrap"),
                column("수정"),
                column(""),
            ],
            accounts.iter().map(|account| [
                mono(&account.spotify_user_id),
                or_dash(account.display_name.as_ref()),
                or_dash(account.email.as_ref()),
                switch(account.is_active, "ON", "OFF"),
                cell(time(account.created_at)),
                account_form(&page, ACCOUNTS, account.id, account.display_name.as_deref(), account.is_active),
                delete_button(&page, ACCOUNTS, account.id, "삭제"),
            ]),
            "연결된 계정이 없습니다.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Spotify Accounts",
            subtitle: "Spotify 계정",
            path: ACCOUNTS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn update(ManagePage(page): ManagePage, State(spotify): State<Spotify>, Id(id): Id, form: Form) -> Response {
    let changes = Input::default()
        .with_some("displayName", form.text("displayName"))
        .with("isActive", form.is_checked("isActive"))
        .check();
    let outcome = match changes {
        Ok(changes) => spotify.change_account(id, &page.user.id, changes).await.map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(ACCOUNTS, outcome)
}

async fn delete(ManagePage(page): ManagePage, State(spotify): State<Spotify>, Id(id): Id, _: Form) -> Response {
    finish(ACCOUNTS, spotify.delete_account(id, &page.user.id).await.map_err(Problem::from))
}
