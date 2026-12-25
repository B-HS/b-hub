use axum::{
    Router,
    extract::State,
    routing::{delete, get},
};

use super::assets::DeletedAsset;
use crate::{
    AppState,
    access::{action, resource},
    drive::{AnyAsset, AnyAssetFilter, AnyFolder, AnyFolderFilter, Drive, Move, MoveFilter},
    error::Result,
    extract::{Id, Permitted, ValidQuery},
    response::{Page, Success},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/assets", get(assets))
        .route("/assets/{id}", delete(remove))
        .route("/folders", get(folders))
        .route("/lifecycle-logs", get(moves))
}

async fn assets(
    _: Permitted<resource::Drive, action::Read>,
    State(drive): State<Drive>,
    ValidQuery(filter): ValidQuery<AnyAssetFilter>,
) -> Result<Page<AnyAsset>> {
    drive.assets_of_everyone(&filter).await
}

async fn remove(_: Permitted<resource::Drive, action::Delete>, State(drive): State<Drive>, Id(id): Id) -> Result<Success<DeletedAsset>> {
    drive.delete_asset_of_anyone(id).await?;
    Ok(Success(DeletedAsset { id }))
}

async fn folders(
    _: Permitted<resource::Drive, action::Read>,
    State(drive): State<Drive>,
    ValidQuery(filter): ValidQuery<AnyFolderFilter>,
) -> Result<Page<AnyFolder>> {
    drive.folders_of_everyone(&filter).await
}

async fn moves(
    _: Permitted<resource::Drive, action::Read>,
    State(drive): State<Drive>,
    ValidQuery(filter): ValidQuery<MoveFilter>,
) -> Result<Page<Move>> {
    drive.moves(&filter).await
}
