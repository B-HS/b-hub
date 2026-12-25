use axum::{extract::State, http::StatusCode};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    calendar::{Calendar, CreatedGroup, Group, GroupChanges, GroupChoice, GroupOrder, NewGroup},
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    response::Success,
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Removal {
    /// Where the events of the group go.
    move_to: Option<GroupChoice>,
}

#[derive(Serialize)]
pub struct Updated {
    updated: bool,
}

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

pub async fn reorder(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidJson(order): ValidJson<GroupOrder>,
) -> Result<Success<Updated>> {
    calendar.reorder_groups(&user.id, order).await?;
    Ok(Success(Updated { updated: true }))
}

pub async fn remove(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    Id(id): Id<String>,
    ValidQuery(Removal { move_to }): ValidQuery<Removal>,
) -> Result<StatusCode> {
    calendar.delete_group(&user.id, &id, move_to).await?;
    Ok(StatusCode::NO_CONTENT)
}
