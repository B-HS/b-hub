use axum::{
    Router,
    extract::State,
    routing::{delete, get, patch},
};
use serde::Serialize;

use super::widget_tokens::{ActivatedToken, Activation};
use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::{Id, Permitted, ValidJson, ValidQuery},
    response::{Page, Success},
    spotify::{AccountQuery, KeyQuery, OwnedAccount, OwnedKey, OwnedWidgetToken, Spotify, WidgetTokenQuery},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/accounts", get(accounts))
        .route("/keys", get(keys))
        .route("/keys/{id}", delete(remove_key))
        .route("/widget-tokens", get(widget_tokens))
        .route("/widget-tokens/{id}", patch(activate_widget_token))
}

#[derive(Serialize)]
struct DeletedKey {
    id: i32,
}

async fn accounts(
    _: Permitted<resource::Spotify, action::Read>,
    State(spotify): State<Spotify>,
    ValidQuery(query): ValidQuery<AccountQuery>,
) -> Result<Page<OwnedAccount>> {
    Ok(spotify.all_accounts(&query).await?)
}

async fn keys(
    _: Permitted<resource::Spotify, action::Read>,
    State(spotify): State<Spotify>,
    ValidQuery(query): ValidQuery<KeyQuery>,
) -> Result<Page<OwnedKey>> {
    Ok(spotify.all_keys(&query).await?)
}

async fn remove_key(
    _: Permitted<resource::Spotify, action::Delete>,
    State(spotify): State<Spotify>,
    Id(id): Id,
) -> Result<Success<DeletedKey>> {
    spotify.delete_any_key(id).await?;
    Ok(Success(DeletedKey { id }))
}

async fn widget_tokens(
    _: Permitted<resource::Spotify, action::Read>,
    State(spotify): State<Spotify>,
    ValidQuery(query): ValidQuery<WidgetTokenQuery>,
) -> Result<Page<OwnedWidgetToken>> {
    Ok(spotify.all_widget_tokens(&query).await?)
}

async fn activate_widget_token(
    _: Permitted<resource::Spotify, action::Write>,
    State(spotify): State<Spotify>,
    Id(id): Id,
    ValidJson(Activation { is_active }): ValidJson<Activation>,
) -> Result<Success<ActivatedToken>> {
    spotify.activate_any_widget_token(id, is_active).await?;
    Ok(Success(ActivatedToken { id, is_active }))
}
