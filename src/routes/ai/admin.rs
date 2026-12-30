use axum::{
    Router,
    extract::State,
    routing::{get, patch},
};
use garde::Validate;
use serde::Deserialize;

use crate::{
    AppState,
    access::{action, resource},
    ai::{Ai, ConnectionQuery, NewStatus, OwnedConnection, PromptOverview, PromptQuery, SessionOverview, SessionQuery},
    error::Result,
    extract::{Id, ListQuery, Permitted, ValidJson},
    response::{DELETED, Deleted, Page, Success},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/providers", get(connections))
        .route("/providers/{id}", patch(switch_connection).delete(remove_connection))
        .route("/sessions", get(sessions))
        .route("/prompts", get(prompts))
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct Switch {
    status: NewStatus,
}

async fn connections(
    _: Permitted<resource::Ai, action::Read>,
    State(ai): State<Ai>,
    ListQuery(query, paging): ListQuery<ConnectionQuery>,
) -> Result<Page<OwnedConnection>> {
    Ok(ai.all_connections(&query, paging).await?)
}

async fn switch_connection(
    _: Permitted<resource::Ai, action::Write>,
    State(ai): State<Ai>,
    Id(id): Id,
    ValidJson(Switch { status }): ValidJson<Switch>,
) -> Result<Success<OwnedConnection>> {
    ai.switch_connection(id, status).await.map(Success)
}

async fn remove_connection(_: Permitted<resource::Ai, action::Delete>, State(ai): State<Ai>, Id(id): Id) -> Result<Success<Deleted>> {
    ai.delete_any_connection(id).await?;
    Ok(Success(DELETED))
}

async fn sessions(
    _: Permitted<resource::Ai, action::Read>,
    State(ai): State<Ai>,
    ListQuery(query, paging): ListQuery<SessionQuery>,
) -> Result<Page<SessionOverview>> {
    Ok(ai.all_sessions(&query, paging).await?)
}

async fn prompts(
    _: Permitted<resource::Ai, action::Read>,
    State(ai): State<Ai>,
    ListQuery(query, paging): ListQuery<PromptQuery>,
) -> Result<Page<PromptOverview>> {
    Ok(ai.all_prompts(&query, paging).await?)
}
