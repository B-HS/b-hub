use axum::extract::{Path, State};

use super::{DELETED, Deleted};
use crate::{
    ai::{Ai, Connection, ConnectionChanges, Model, NewConnection, ProviderName},
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
};

pub async fn list(CurrentUser(user): CurrentUser, State(ai): State<Ai>) -> Result<Success<Vec<Connection>>> {
    Ok(Success(ai.connections(&user.id).await?))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    ValidJson(new): ValidJson<NewConnection>,
) -> Result<Success<Connection>> {
    ai.connect(&user.id, new).await.map(Success)
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    Id(id): Id,
    ValidJson(changes): ValidJson<ConnectionChanges>,
) -> Result<Success<Connection>> {
    ai.change_connection(&user.id, id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(ai): State<Ai>, Id(id): Id) -> Result<Success<Deleted>> {
    ai.delete_connection(&user.id, id).await?;
    Ok(Success(DELETED))
}

fn parse_provider(name: &str) -> Result<ProviderName> {
    name.parse().map_err(|_| AppError::AiProviderNotFound)
}

pub async fn models(CurrentUser(user): CurrentUser, State(ai): State<Ai>, Path(provider): Path<String>) -> Result<Success<Vec<Model>>> {
    ai.models(&user.id, parse_provider(&provider)?).await.map(Success)
}

pub async fn refresh_models(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    Path(provider): Path<String>,
) -> Result<Success<Vec<Model>>> {
    ai.refresh_models(&user.id, parse_provider(&provider)?).await.map(Success)
}
