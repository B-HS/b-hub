use axum::{
    extract::State,
    http::{
        HeaderMap, HeaderValue,
        header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{
    drive::{Asset, AssetChanges, AssetDetail, AssetFilter, ChangedAsset, Drive, Quota},
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    filename,
    response::{Page, Success},
};

#[derive(Serialize)]
pub struct DeletedAsset {
    id: i32,
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidQuery(filter): ValidQuery<AssetFilter>,
) -> Result<Page<Asset>> {
    let (items, total) = drive.assets(&user.id, &filter).await?;
    Ok(Page {
        items,
        page: filter.page,
        limit: filter.limit,
        total,
    })
}

pub async fn show(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id) -> Result<Success<AssetDetail>> {
    drive.asset(id, &user.id).await.map(Success)
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    Id(id): Id,
    ValidJson(changes): ValidJson<AssetChanges>,
) -> Result<Success<ChangedAsset>> {
    drive.change_asset(id, &user.id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id) -> Result<Success<DeletedAsset>> {
    drive.delete_asset(id, &user.id).await?;
    Ok(Success(DeletedAsset { id }))
}

pub async fn download(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id) -> Result<Response> {
    let file = drive.download(id, &user.id).await?;
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_DISPOSITION, filename::attachment(&file.name));
    if let Ok(mime_type) = HeaderValue::from_str(&file.mime_type) {
        headers.insert(CONTENT_TYPE, mime_type);
    }
    if let Some(size) = file.size {
        headers.insert(CONTENT_LENGTH, size.into());
    }
    Ok((headers, file.content).into_response())
}

pub async fn quota(CurrentUser(user): CurrentUser, State(drive): State<Drive>) -> Result<Success<Quota>> {
    drive.quota(&user.id).await.map(Success)
}
