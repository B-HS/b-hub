use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};

use super::delete_button;
use crate::{
    AppState,
    api_token::ApiTokens,
    error::Result,
    extract::Id,
    pages::{
        format::{or_dash, time},
        input::Input,
        page::{Action, Form, Heading, ManagePage, Page, Problem, Site, finish, reveal},
        widgets::{cell, column, revealed, switch, table},
    },
    spotify::{Spotify, SpotifyAccount},
    weather::WeatherKeys,
};

const TOKENS: &str = "/manage/tokens";
const WEATHER_KEYS: &str = "/manage/weather/keys";
const SPOTIFY_KEYS: &str = "/manage/spotify/keys";
const WIDGET_TOKENS: &str = "/manage/spotify/widget-tokens";
const REVOKE: &str = "폐기";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tokens", get(tokens).post(create_token))
        .route("/tokens/{id}/delete", post(delete_token))
        .route("/weather/keys", get(weather_keys).post(create_weather_key))
        .route("/weather/keys/{id}/delete", post(delete_weather_key))
        .route("/spotify/keys", get(spotify_keys).post(create_spotify_key))
        .route("/spotify/keys/{id}/delete", post(delete_spotify_key))
        .route("/spotify/widget-tokens", get(widget_tokens).post(create_widget_token))
        .route("/spotify/widget-tokens/{id}/toggle", post(toggle_widget_token))
        .route("/spotify/widget-tokens/{id}/delete", post(delete_widget_token))
}

/// The form that creates something secret under an optional name.
fn issue_form(page: &Page, path: &str, field_id: &str, hint: Option<&str>, accounts: Option<Html>) -> Html {
    html! {
        form.form-inline method="post" action=(path) {
            (page.csrf_field())
            @if let Some(accounts) = accounts { (accounts) }
            div.field.field-grow {
                label for=(field_id) { "이름 (선택)" }
                input.input.input-block id=(field_id) name="name" maxlength="100" placeholder=[hint];
            }
            button.btn type="submit" { "발급" }
        }
    }
}

fn account_choice(id: &str, accounts: &[SpotifyAccount]) -> Html {
    html! {
        div.field {
            label for=(id) { "Account" }
            select.select id=(id) name="spotifyAccountId" required {
                @for account in accounts {
                    option value=(account.id) { (account.display_name.as_ref().unwrap_or(&account.spotify_user_id)) }
                }
            }
        }
    }
}

/// Shows what was just created, or why that was not possible.
fn issued(path: &str, outcome: Result<String, Problem>) -> Response {
    match outcome {
        Ok(secret) => reveal(path, &secret),
        Err(problem) => finish(path, Err(problem)),
    }
}

async fn tokens(ManagePage(mut page): ManagePage, State(tokens): State<ApiTokens>) -> Result<Response> {
    let created = page.take_revealed(TOKENS);
    let tokens = tokens.list(&page.user.id).await?;
    let content = html! {
        @if let Some(token) = created {
            (revealed("발급된 API 토큰", &token, "이 토큰은 다시 표시되지 않습니다. 안전한 곳에 보관해 주세요."))
        }
        div.card {
            p.text-muted { "이 토큰으로 AI 채팅 등 프로그램 접근이 가능합니다. (Authorization 헤더에 사용)" }
            h3.card-title-sm.mt-sm { "새 토큰 발급" }
            (issue_form(&page, TOKENS, "token-name", Some("예: CLI 스크립트"), None))
        }
        (table(
            &[
                column("Name"),
                column("Created").class("nowrap"),
                column("Last used").class("nowrap"),
                column("Expires").class("nowrap"),
                column(""),
            ],
            tokens.iter().map(|token| [
                or_dash(token.name.as_ref()),
                cell(time(token.created_at)),
                cell(time(token.last_used_at)),
                cell(time(token.expires_at)),
                delete_button(&page, TOKENS, token.id, REVOKE),
            ]),
            "발급된 토큰이 없습니다.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "API Tokens",
            subtitle: "프로그램 접근용 API 토큰",
            path: TOKENS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn create_token(ManagePage(page): ManagePage, State(tokens): State<ApiTokens>, form: Form) -> Response {
    let created = tokens.create(&page.user.id, form.text("name").map(str::to_owned), None).await;
    issued(TOKENS, created.map(|created| created.token).map_err(Problem::from))
}

async fn delete_token(ManagePage(page): ManagePage, State(tokens): State<ApiTokens>, Id(id): Id, _: Form) -> Response {
    finish(TOKENS, tokens.delete(&page.user.id, id).await.map(drop).map_err(Problem::from))
}

async fn weather_keys(ManagePage(mut page): ManagePage, State(keys): State<WeatherKeys>) -> Result<Response> {
    let created = page.take_revealed(WEATHER_KEYS);
    let keys = keys.list(&page.user.id).await?;
    let content = html! {
        @if let Some(key) = created {
            (revealed("발급된 Weather 키", &key, "이 키는 다시 표시되지 않습니다. 안전한 곳에 보관해 주세요."))
        }
        div.card {
            h3.card-title-sm { "새 키 발급" }
            (issue_form(&page, WEATHER_KEYS, "weather-name", Some("예: 위젯용"), None))
        }
        (table(
            &[
                column("Name"),
                column("Daily limit").class("num"),
                column("Today").class("num"),
                column("Last used").class("nowrap"),
                column("Expires").class("nowrap"),
                column(""),
            ],
            keys.iter().map(|key| [
                or_dash(key.name.as_ref()),
                cell(key.daily_limit),
                cell(key.today_usage),
                cell(time(key.last_used_at)),
                cell(time(key.expires_at)),
                delete_button(&page, WEATHER_KEYS, key.id, REVOKE),
            ]),
            "발급된 키가 없습니다.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Weather API Keys",
            subtitle: "기상 API 접근 키",
            path: WEATHER_KEYS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn create_weather_key(ManagePage(page): ManagePage, State(keys): State<WeatherKeys>, form: Form) -> Response {
    let created = keys.create(&page.user.id, form.text("name"), None).await;
    issued(WEATHER_KEYS, created.map(|created| created.key).map_err(Problem::from))
}

async fn delete_weather_key(ManagePage(page): ManagePage, State(keys): State<WeatherKeys>, Id(id): Id, _: Form) -> Response {
    finish(WEATHER_KEYS, keys.delete(&page.user.id, id).await.map_err(Problem::from))
}

async fn spotify_keys(ManagePage(mut page): ManagePage, State(spotify): State<Spotify>) -> Result<Response> {
    let created = page.take_revealed(SPOTIFY_KEYS);
    let (keys, accounts) = tokio::try_join!(spotify.keys(&page.user.id), spotify.accounts(&page.user.id))?;
    let choice = account_choice("key-account", &accounts);
    let content = html! {
        @if let Some(key) = created {
            (revealed("발급된 Spotify API 키", &key, "이 키는 다시 표시되지 않습니다. 안전한 곳에 보관해 주세요."))
        }
        div.card {
            h3.card-title-sm { "새 키 발급" }
            (issue_form(&page, SPOTIFY_KEYS, "key-name", None, Some(choice)))
        }
        (table(
            &[
                column("Name"),
                column("Account ID").class("num"),
                column("Last used").class("nowrap"),
                column("Expires").class("nowrap"),
                column("Created").class("nowrap"),
                column(""),
            ],
            keys.iter().map(|key| [
                or_dash(key.name.as_ref()),
                cell(key.spotify_account_id),
                cell(time(key.last_used_at)),
                cell(time(key.expires_at)),
                cell(time(key.created_at)),
                delete_button(&page, SPOTIFY_KEYS, key.id, REVOKE),
            ]),
            "발급된 키가 없습니다.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Spotify API Keys",
            subtitle: "Spotify API 키",
            path: SPOTIFY_KEYS,
            ..Heading::default()
        },
        &content,
    ))
}

fn credential_for_account(form: &Form) -> Input {
    Input::default()
        .with_some("spotifyAccountId", form.id("spotifyAccountId"))
        .with("name", form.text("name"))
}

async fn create_spotify_key(ManagePage(page): ManagePage, State(spotify): State<Spotify>, form: Form) -> Response {
    let created = match credential_for_account(&form).check() {
        Ok(new) => spotify.create_key(&page.user.id, new).await.map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    issued(SPOTIFY_KEYS, created.map(|created| created.key))
}

async fn delete_spotify_key(ManagePage(page): ManagePage, State(spotify): State<Spotify>, Id(id): Id, _: Form) -> Response {
    finish(SPOTIFY_KEYS, spotify.delete_key(id, &page.user.id).await.map_err(Problem::from))
}

async fn widget_tokens(ManagePage(mut page): ManagePage, State(spotify): State<Spotify>) -> Result<Response> {
    let created = page.take_revealed(WIDGET_TOKENS);
    let (tokens, accounts) = tokio::try_join!(spotify.widget_tokens(&page.user.id), spotify.accounts(&page.user.id))?;
    let choice = account_choice("wt-account", &accounts);
    let content = html! {
        @if let Some(token) = created {
            (revealed("발급된 위젯 토큰", &token, "이 토큰은 다시 표시되지 않습니다. 안전한 곳에 보관해 주세요."))
        }
        div.card {
            h3.card-title-sm { "새 위젯 토큰" }
            (issue_form(&page, WIDGET_TOKENS, "wt-name", None, Some(choice)))
        }
        (table(
            &[
                column("Name"),
                column("Account ID").class("num"),
                column("Active"),
                column("Created").class("nowrap"),
                column("활성토글"),
                column(""),
            ],
            tokens.iter().map(|token| [
                or_dash(token.name.as_ref()),
                cell(token.spotify_account_id),
                switch(token.is_active, "ON", "OFF"),
                cell(time(token.created_at)),
                page.action(&Action {
                    path: format!("{WIDGET_TOKENS}/{}/toggle", token.id),
                    label: if token.is_active { "비활성화" } else { "활성화" },
                    is_quiet: true,
                    fields: &[("isActive", if token.is_active { "false" } else { "true" })],
                    return_to: Some(WIDGET_TOKENS),
                    ..Action::default()
                }),
                delete_button(&page, WIDGET_TOKENS, token.id, REVOKE),
            ]),
            "발급된 토큰이 없습니다.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Spotify Widget Tokens",
            subtitle: "위젯 토큰",
            path: WIDGET_TOKENS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn create_widget_token(ManagePage(page): ManagePage, State(spotify): State<Spotify>, form: Form) -> Response {
    let created = match credential_for_account(&form).check() {
        Ok(new) => spotify.create_widget_token(&page.user.id, new).await.map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    issued(WIDGET_TOKENS, created.map(|created| created.token))
}

async fn toggle_widget_token(ManagePage(page): ManagePage, State(spotify): State<Spotify>, Id(id): Id, form: Form) -> Response {
    let changed = spotify.activate_widget_token(id, &page.user.id, form.is_checked("isActive")).await;
    finish(form.return_to(Site::Manage, WIDGET_TOKENS), changed.map_err(Problem::from))
}

async fn delete_widget_token(ManagePage(page): ManagePage, State(spotify): State<Spotify>, Id(id): Id, _: Form) -> Response {
    finish(
        WIDGET_TOKENS,
        spotify.delete_widget_token(id, &page.user.id).await.map_err(Problem::from),
    )
}
