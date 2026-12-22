use axum::extract::State;

use super::{DELETED, Deleted};
use crate::{
    ai::{Ai, NewPrompt, Prompt, PromptChanges, PromptFilter},
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    response::Success,
};

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    ValidQuery(filter): ValidQuery<PromptFilter>,
) -> Result<Success<Vec<Prompt>>> {
    Ok(Success(ai.prompts(&user.id, &filter).await?))
}

pub async fn create(CurrentUser(user): CurrentUser, State(ai): State<Ai>, ValidJson(new): ValidJson<NewPrompt>) -> Result<Success<Prompt>> {
    ai.create_prompt(&user.id, new).await.map(Success)
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    Id(id): Id,
    ValidJson(changes): ValidJson<PromptChanges>,
) -> Result<Success<Prompt>> {
    ai.change_prompt(&user.id, id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(ai): State<Ai>, Id(id): Id) -> Result<Success<Deleted>> {
    ai.delete_prompt(&user.id, id).await?;
    Ok(Success(DELETED))
}
