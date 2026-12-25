use axum::{
    Router,
    extract::State,
    routing::{delete, get},
};
use serde::Serialize;

use crate::{
    AppState,
    access::{Action, Resource, action, resource},
    error::Result,
    extract::{CurrentUser, Id, Permitted, ValidQuery},
    response::{Page, Success},
    state::SharedKma,
    weather::{CacheQuery, ForecastCache, KeyQuery, OwnedWeatherKey, RecordedRequest, RequestQuery, WeatherKeys},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/keys", get(list_keys))
        .route("/keys/{id}", delete(delete_key))
        .route("/logs", get(list_requests))
        .route("/cache", get(show_cache).delete(clear_cache))
}

#[derive(Serialize)]
struct DeletedKey {
    id: i32,
}

#[derive(Serialize)]
struct ClearedCache {
    removed: usize,
}

async fn list_keys(
    _: Permitted<resource::Weather, action::Read>,
    State(keys): State<WeatherKeys>,
    ValidQuery(query): ValidQuery<KeyQuery>,
) -> Result<Page<OwnedWeatherKey>> {
    Ok(keys.all_keys(&query).await?)
}

async fn delete_key(
    _: Permitted<resource::Weather, action::Delete>,
    State(keys): State<WeatherKeys>,
    Id(id): Id,
) -> Result<Success<DeletedKey>> {
    keys.delete_any(id).await?;
    Ok(Success(DeletedKey { id }))
}

async fn list_requests(
    _: Permitted<resource::Weather, action::Read>,
    user: CurrentUser,
    State(keys): State<WeatherKeys>,
    ValidQuery(query): ValidQuery<RequestQuery>,
) -> Result<Page<RecordedRequest>> {
    Ok(keys.requests(&query, user.can(Resource::User, Action::Get)).await?)
}

async fn show_cache(_: Permitted<resource::Weather, action::Read>, State(kma): State<SharedKma>) -> Success<ForecastCache> {
    Success(kma.cache())
}

async fn clear_cache(
    _: Permitted<resource::Weather, action::Delete>,
    State(kma): State<SharedKma>,
    ValidQuery(query): ValidQuery<CacheQuery>,
) -> Success<ClearedCache> {
    let removed = kma.forget(&query).await;
    Success(ClearedCache { removed })
}
