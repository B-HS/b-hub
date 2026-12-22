use axum::{extract::State, http::StatusCode};

use crate::{
    calendar::{Calendar, CreatedGroup, Group, GroupChanges, NewGroup},
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
};

pub async fn list(CurrentUser(user): CurrentUser, State(calendar): State<Calendar>) -> Result<Success<Vec<Group>>> {
    Ok(Success(calendar.groups(&user.id).await?))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidJson(group): ValidJson<NewGroup>,
) -> Result<(StatusCode, Success<CreatedGroup>)> {
    let group = calendar.create_group(user.id, group).await?;
    Ok((StatusCode::CREATED, Success(group)))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    Id(id): Id<String>,
    ValidJson(changes): ValidJson<GroupChanges>,
) -> Result<Success<Group>> {
    calendar.change_group(&user.id, &id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(calendar): State<Calendar>, Id(id): Id<String>) -> Result<StatusCode> {
    calendar.delete_group(&user.id, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
