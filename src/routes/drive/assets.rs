use axum::{
    extract::State,
    http::{
        HeaderMap, HeaderValue,
        header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    PublicUrl,
    drive::{Asset, AssetChanges, AssetDetail, AssetFilter, DownloadUrl, Drive, KindUsage, Quota},
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    filename,
    response::{Page, Success},
};

#[derive(Serialize)]
pub struct DeletedAsset {
    pub id: i32,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct AssetQuery {
    /// Pages for managing files look at them without opening them.
    #[serde(default = "tracked")]
    track: bool,
}

fn tracked() -> bool {
    true
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct UsageQuery {
    /// Without a folder, all files count.
    folder_id: Option<String>,
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidQuery(filter): ValidQuery<AssetFilter>,
) -> Result<Page<Asset>> {
    let (items, total) = drive.assets(&user.id, &filter).await?;
    let paging = filter.paging();
    Ok(Page {
        items,
        page: paging.page,
        limit: paging.size,
        total,
    })
}

pub async fn show(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    Id(id): Id,
    ValidQuery(query): ValidQuery<AssetQuery>,
) -> Result<Success<AssetDetail>> {
    drive.asset(id, &user.id, query.track).await.map(Success)
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    Id(id): Id,
    ValidJson(changes): ValidJson<AssetChanges>,
) -> Result<Success<Asset>> {
    drive.change_asset(id, &user.id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id) -> Result<Success<DeletedAsset>> {
    drive.delete_asset(id, &user.id).await?;
    Ok(Success(DeletedAsset { id }))
}

pub async fn download(CurrentUser(user): CurrentUser, State(drive): State<Drive>, Id(id): Id) -> Result<Response> {
    let file = drive.download(id, &user.id).await?;
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_DISPOSITION, filename::international_attachment(&file.name));
    if let Ok(mime_type) = HeaderValue::from_str(&file.mime_type) {
        headers.insert(CONTENT_TYPE, mime_type);
    }
    if let Some(size) = file.size {
        headers.insert(CONTENT_LENGTH, size.into());
    }
    Ok((headers, file.content).into_response())
}

pub async fn download_url(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    State(public_url): State<PublicUrl>,
    Id(id): Id,
) -> Result<Success<DownloadUrl>> {
    drive.download_url(id, &user.id, &public_url).await.map(Success)
}

pub async fn usage(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidQuery(query): ValidQuery<UsageQuery>,
) -> Result<Success<Vec<KindUsage>>> {
    drive.usage(&user.id, query.folder_id.as_deref()).await.map(Success)
}

pub async fn quota(CurrentUser(user): CurrentUser, State(drive): State<Drive>) -> Result<Success<Quota>> {
    drive.quota(&user.id).await.map(Success)
}
