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
    extract::{Id, ListQuery, Permitted, Requester, ValidQuery},
    listing::{DEFAULT_RECORDS, MAX_RECORDS},
    response::{DeletedId, Page, Success},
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
struct ClearedCache {
    removed: usize,
}

async fn list_keys(
    _: Permitted<resource::Weather, action::Read>,
    State(keys): State<WeatherKeys>,
    ListQuery(query, paging): ListQuery<KeyQuery>,
) -> Result<Page<OwnedWeatherKey>> {
    Ok(keys.all_keys(&query, paging).await?)
}

async fn delete_key(
    _: Permitted<resource::Weather, action::Delete>,
    State(keys): State<WeatherKeys>,
    Id(id): Id,
) -> Result<Success<DeletedId>> {
    keys.delete_any(id).await?;
    Ok(Success(DeletedId { id }))
}

async fn list_requests(
    _: Permitted<resource::Weather, action::Read>,
    user: Requester,
    State(keys): State<WeatherKeys>,
    ListQuery(query, paging): ListQuery<RequestQuery, MAX_RECORDS, DEFAULT_RECORDS>,
) -> Result<Page<RecordedRequest>> {
    Ok(keys.requests(&query, paging, user.can(Resource::User, Action::Get)).await?)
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
