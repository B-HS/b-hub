use axum::{
    Router,
    extract::State,
    routing::{delete, get, post},
};

use serde::Serialize;

use super::assets::DeletedAsset;
use crate::{
    AppState,
    access::{action, resource},
    drive::{AnyAsset, AnyAssetFilter, AnyFolder, AnyFolderFilter, Drive, Move, MoveFilter},
    error::Result,
    extract::{Id, Permitted, ValidQuery},
    file_move::{FileMove, Progress, WrittenAddress},
    response::{Page, Success},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/assets", get(assets))
        .route("/assets/{id}", delete(remove))
        .route("/folders", get(folders))
        .route("/lifecycle-logs", get(moves))
        .route("/files/move", post(move_files))
        .route("/files/addresses", get(written_addresses))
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

/// Brings the files of all applications into one list and copies pictures to their new addresses, for as long as an answer may take.
/// Nothing is deleted, and doing this again goes on where it ended.
async fn move_files(_: Permitted<resource::Drive, action::Write>, State(files): State<FileMove>) -> Result<Success<Progress>> {
    Ok(Success(files.run().await?))
}

#[derive(Serialize)]
struct WrittenAddresses {
    addresses: Vec<WrittenAddress>,
}

/// Lists where somebody has written an address that is another one today.
async fn written_addresses(
    _: Permitted<resource::Drive, action::Read>,
    State(files): State<FileMove>,
) -> Result<Success<WrittenAddresses>> {
    let addresses = files.written_addresses().await?;
    Ok(Success(WrittenAddresses { addresses }))
}
