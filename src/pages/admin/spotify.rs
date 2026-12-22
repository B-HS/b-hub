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
        admin::identity::{unnamed_user_link, user_link},
        format::{masked, mono, or_dash, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, finish},
        widgets::{Field, NO_DATA, cell, column, filter_bar, pagination, switch, table},
    },
    time::Timestamp,
};

const ACCOUNTS: &str = "/admin/spotify/accounts";
const KEYS: &str = "/admin/spotify/keys";
const WIDGET_TOKENS: &str = "/admin/spotify/widget-tokens";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/spotify/accounts", get(accounts))
        .route("/spotify/keys", get(keys))
        .route("/spotify/keys/{id}/revoke", post(revoke_key))
        .route("/spotify/widget-tokens", get(widget_tokens))
        .route("/spotify/widget-tokens/{id}/toggle", post(toggle_widget_token))
}

#[derive(FromRow)]
struct AccountRow {
    user_id: String,
    user_email: String,
    spotify_user_id: String,
    display_name: Option<String>,
    email: Option<String>,
    is_active: bool,
    created_at: Timestamp,
}

async fn accounts(AdminPage(page, ..): AdminPage<resource::Spotify, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "spotify_accounts.user_id, user.email AS user_email, spotify_accounts.spotify_user_id, spotify_accounts.display_name, \
                  spotify_accounts.email, spotify_accounts.is_active, spotify_accounts.created_at",
        from: "spotify_accounts JOIN user ON user.id = spotify_accounts.user_id",
        order: "spotify_accounts.created_at DESC",
    };
    let (accounts, total): (Vec<AccountRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["user.email", "spotify_accounts.email"], filters.text("q"));
        })
        .await?;
    let content = html! {
        (filter_bar(ACCOUNTS, filters, &[Field::Text { name: "q", label: "검색", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("User"),
                column("Spotify ID"),
                column("Display Name"),
                column("Spotify email"),
                column("Active"),
                column("Connected").class("nowrap"),
            ],
            accounts.iter().map(|account| [
                user_link(&account.user_id, &account.user_email),
                mono(&account.spotify_user_id),
                or_dash(account.display_name.as_ref()),
                or_dash(account.email.as_ref()),
                switch(account.is_active, "active", "off"),
                cell(time(account.created_at)),
            ]),
            NO_DATA,
        ))
        (pagination(ACCOUNTS, filters, &["q"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Spotify Accounts",
            subtitle: "연결된 Spotify 계정",
            path: ACCOUNTS,
            ..Heading::default()
        },
        &content,
    ))
}

#[derive(FromRow)]
struct KeyRow {
    id: i32,
    user_id: String,
    spotify_account_id: i32,
    name: Option<String>,
    expires_at: Option<Timestamp>,
    last_used_at: Option<Timestamp>,
}

async fn keys(AdminPage(page, ..): AdminPage<resource::Spotify, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "id, user_id, spotify_account_id, name, expires_at, last_used_at",
        from: "spotify_api_keys",
        order: "created_at DESC",
    };
    let (keys, total): (Vec<KeyRow>, _) = listing
        .fetch(&database, paging, |conditions| conditions.contains(&["name"], filters.text("q")))
        .await?;
    let content = html! {
        (filter_bar(KEYS, filters, &[Field::Text { name: "q", label: "Name 검색", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("User").class("mono"),
                column("Spotify Acc").class("num"),
                column("Name"),
                column("Expires").class("nowrap"),
                column("Last used").class("nowrap"),
                column(""),
            ],
            keys.iter().map(|key| [
                unnamed_user_link(&key.user_id),
                cell(key.spotify_account_id),
                or_dash(key.name.as_ref()),
                cell(time(key.expires_at)),
                cell(time(key.last_used_at)),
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
            title: "Spotify API Keys",
            subtitle: "발급된 Spotify API 키",
            path: KEYS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn revoke_key(
    _: AdminPage<resource::Spotify, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    _: Form,
) -> Result<Response> {
    sqlx::query!("DELETE FROM spotify_api_keys WHERE id = ?", id)
        .execute(&database)
        .await?;
    Ok(finish(KEYS, Ok(())))
}

#[derive(FromRow)]
struct WidgetTokenRow {
    id: i32,
    user_id: String,
    spotify_account_id: i32,
    token: String,
    name: Option<String>,
    is_active: bool,
}

async fn widget_tokens(
    AdminPage(page, ..): AdminPage<resource::Spotify, action::Read>,
    State(database): State<MySqlPool>,
) -> Result<Response> {
    let paging = page.filters.paging(20, 100);
    let listing = Listing {
        columns: "id, user_id, spotify_account_id, token, name, is_active",
        from: "spotify_widget_tokens",
        order: "created_at DESC",
    };
    let (tokens, total): (Vec<WidgetTokenRow>, _) = listing.fetch(&database, paging, |_| {}).await?;
    let content = html! {
        (table(
            &[
                column("ID").class("num"),
                column("User ID").class("mono"),
                column("Spotify Acc").class("num"),
                column("Name"),
                column("Token"),
                column("Active"),
                column(""),
            ],
            tokens.iter().map(|token| [
                cell(token.id),
                unnamed_user_link(&token.user_id),
                cell(token.spotify_account_id),
                or_dash(token.name.as_ref()),
                mono(masked(&token.token)),
                switch(token.is_active, "active", "off"),
                page.action(&Action {
                    path: format!("{WIDGET_TOKENS}/{}/toggle", token.id),
                    label: if token.is_active { "비활성" } else { "활성" },
                    return_to: Some(WIDGET_TOKENS),
                    ..Action::default()
                }),
            ]),
            NO_DATA,
        ))
        (pagination(WIDGET_TOKENS, &page.filters, &[], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Spotify Widget Tokens",
            subtitle: "위젯용 토큰",
            path: WIDGET_TOKENS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn toggle_widget_token(
    _: AdminPage<resource::Spotify, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    _: Form,
) -> Result<Response> {
    sqlx::query!(
        "UPDATE spotify_widget_tokens SET is_active = NOT is_active, updated_at = ? WHERE id = ?",
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(finish(WIDGET_TOKENS, Ok(())))
}
