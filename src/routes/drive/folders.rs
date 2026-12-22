use axum::{extract::State, http::StatusCode};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    drive::{CreatedFolder, Drive, Folder, FolderChanges, FolderDetail, NewFolder},
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    response::Success,
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct FolderQuery {
    /// Without a parent, the folders at the top are listed.
    parent_id: Option<String>,
}

#[derive(Serialize)]
pub struct WrittenFolder {
    id: String,
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidQuery(query): ValidQuery<FolderQuery>,
) -> Result<Success<Vec<Folder>>> {
    let parent_id = query.parent_id.as_deref().filter(|id| !id.is_empty());
    drive.folders(&user.id, parent_id).await.map(Success)
}

pub async fn show(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id<String>) -> Result<Success<FolderDetail>> {
    drive.folder(&id, &user.id).await.map(Success)
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidJson(folder): ValidJson<NewFolder>,
) -> Result<(StatusCode, Success<CreatedFolder>)> {
    let folder = drive.create_folder(user.id, folder).await?;
    Ok((StatusCode::CREATED, Success(folder)))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    Id(id): Id<String>,
    ValidJson(changes): ValidJson<FolderChanges>,
) -> Result<Success<WrittenFolder>> {
    drive.change_folder(&id, &user.id, changes).await?;
    Ok(Success(WrittenFolder { id }))
}

pub async fn remove(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id<String>) -> Result<Success<WrittenFolder>> {
    drive.delete_folder(&id, &user.id).await?;
    Ok(Success(WrittenFolder { id }))
}
