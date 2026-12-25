use axum::{extract::State, http::StatusCode};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    drive::{Drive, Folder, FolderChanges, FolderContent, FolderDetail, NewFolder},
    error::{AppError, Result},
    extract::{CurrentUser, Id, Reason, ValidJson, ValidQuery},
    response::Success,
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct FolderQuery {
    /// Without a parent, the folders at the top are listed.
    parent_id: Option<String>,
    scope: Option<Scope>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    /// Every folder, wherever it is.
    All,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum FolderList {
    Children(Vec<Folder>),
    All(Vec<FolderContent>),
}

#[derive(Serialize)]
pub struct DeletedFolder {
    id: String,
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidQuery(query): ValidQuery<FolderQuery>,
) -> Result<Success<FolderList>> {
    let parent_id = query.parent_id.as_deref().filter(|id| !id.is_empty());
    let folders = match (query.scope, parent_id) {
        (None, parent_id) => FolderList::Children(drive.folders(&user.id, parent_id).await?),
        (Some(Scope::All), None) => FolderList::All(drive.all_folders(&user.id).await?),
        (Some(Scope::All), Some(_)) => return Err(AppError::invalid_field("scope", Reason::InvalidValue)),
    };
    Ok(Success(folders))
}

pub async fn show(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id<String>) -> Result<Success<FolderDetail>> {
    drive.folder(&id, &user.id).await.map(Success)
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidJson(folder): ValidJson<NewFolder>,
) -> Result<(StatusCode, Success<Folder>)> {
    let folder = drive.create_folder(user.id, folder).await?;
    Ok((StatusCode::CREATED, Success(folder)))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    Id(id): Id<String>,
    ValidJson(changes): ValidJson<FolderChanges>,
) -> Result<Success<Folder>> {
    drive.change_folder(&id, &user.id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id<String>) -> Result<Success<DeletedFolder>> {
    drive.delete_folder(&id, &user.id).await?;
    Ok(Success(DeletedFolder { id }))
}
