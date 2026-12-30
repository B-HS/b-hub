use axum::{
    Router,
    extract::State,
    routing::{delete, get, patch},
};

use super::widget_tokens::{ActivatedToken, Activation};
use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::{Id, ListQuery, Permitted, ValidJson},
    response::{DeletedId, Page, Success},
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

async fn accounts(
    _: Permitted<resource::Spotify, action::Read>,
    State(spotify): State<Spotify>,
    ListQuery(query, paging): ListQuery<AccountQuery>,
) -> Result<Page<OwnedAccount>> {
    Ok(spotify.all_accounts(&query, paging).await?)
}

async fn keys(
    _: Permitted<resource::Spotify, action::Read>,
    State(spotify): State<Spotify>,
    ListQuery(query, paging): ListQuery<KeyQuery>,
) -> Result<Page<OwnedKey>> {
    Ok(spotify.all_keys(&query, paging).await?)
}

async fn remove_key(
    _: Permitted<resource::Spotify, action::Delete>,
    State(spotify): State<Spotify>,
    Id(id): Id,
) -> Result<Success<DeletedId>> {
    spotify.delete_any_key(id).await?;
    Ok(Success(DeletedId { id }))
}

async fn widget_tokens(
    _: Permitted<resource::Spotify, action::Read>,
    State(spotify): State<Spotify>,
    ListQuery(query, paging): ListQuery<WidgetTokenQuery>,
) -> Result<Page<OwnedWidgetToken>> {
    Ok(spotify.all_widget_tokens(&query, paging).await?)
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
