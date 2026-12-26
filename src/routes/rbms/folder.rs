//! The folders of players. The pages change them, and the game reads them.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use garde::Validate;
use serde::{Serialize, de::DeserializeOwned};

use super::play::require_self;
use crate::{
    AppState,
    domain::Domain,
    heavy::{self, Lane},
    rbms::{
        Code, Rbms, RbmsError, Result, address,
        chart::ChartHashes,
        extract::{Player, RbmsPath, SiteAccount, parse},
        folder::{
            Folder, FolderChange, FolderSummary,
            input::{AddedItems, FolderContent, FolderOrder, FolderText, NewFolder, RemovedItems, is_folder_id, plain_hash},
        },
        limits::{Limit, body},
        room::{Kind, Place},
    },
    response::Success,
};

/// The folders that the server makes for the game. The pages do not know them.
const RATING_FOLDERS: [&str; 2] = ["rating_counted", "rating_candidates"];
/// Bodies up to this size are read in less than a millisecond.
const SMALL_BODY_BYTES: usize = 32 * 1024;

#[derive(Serialize)]
struct FoldersInGame {
    folders: Vec<FolderSummary>,
}

/// The usual envelope around an answer that is written in advance.
#[derive(Serialize)]
struct Envelope<'a> {
    success: bool,
    data: &'a Folder,
}

pub fn router() -> Router<AppState> {
    let changes = Router::new()
        .route("/fe/me/folders", get(list).post(create))
        .route("/fe/me/folders/order", put(reorder))
        .route("/fe/me/folders/{folderId}", patch(rename).get(show).delete(remove))
        .route("/fe/me/folders/{folderId}/items", post(add_items).put(replace_items))
        .route("/fe/me/folders/{folderId}/items/remove", post(remove_items))
        .layer(DefaultBodyLimit::max(body::FOLDER));
    Router::new()
        .merge(changes)
        .route("/fe/me/folders/containing/{hash}", get(list_with_chart))
        .route("/players/{playerId}/folders", get(list_in_game))
        .route("/players/{playerId}/folders/{folderId}", get(show_in_game))
}

fn check_folder_id(id: &str) -> Result<()> {
    if is_folder_id(id) {
        Ok(())
    } else {
        Err(RbmsError::from(Code::ValidationError).with_field("folderId"))
    }
}

/// Reads a change. The place has to be kept until the change is stored.
async fn receive<T>(rbms: &Rbms, request: Request) -> Result<(T, Place)>
where
    T: DeserializeOwned + Validate<Context = ()> + Send + 'static,
{
    let (body, place) = rbms.room.receive(Kind::Folder, request).await?;
    if body.len() <= SMALL_BODY_BYTES {
        return Ok((parse(&body)?, place));
    }
    let read = move || (parse(&body), place);
    let (input, place) = heavy::run(Domain::Rbms, Lane::Shared, read).await?;
    Ok((input?, place))
}

/// Finds a folder and writes it down, together with its place.
async fn answer(
    state: &AppState,
    account_id: &str,
    folder_id: &str,
    write: fn(&Folder) -> serde_json::Result<Vec<u8>>,
) -> Result<Response> {
    let origin = address(state)?.page(None).origin().ascii_serialization();
    let folder = state.apps.rbms.folder_with_place(account_id, folder_id, Some(&origin)).await?;
    let (folder, place) = folder.ok_or(Code::IrFolderNotFound)?;
    let json = write(&folder).map_err(|error| RbmsError::internal(error.to_string()))?;
    drop(folder);
    Ok(([(CONTENT_TYPE, "application/json")], place.hold(json)).into_response())
}

async fn list(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<Vec<FolderSummary>>> {
    rbms.limits.count(Limit::FolderRead, &account.id)?;
    Ok(Success(rbms.folders(&account.id).await?))
}

async fn create(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    request: Request,
) -> Result<(StatusCode, Success<FolderSummary>)> {
    rbms.limits.count(Limit::FolderWrite, &account.id)?;
    let (folder, _place): (NewFolder, _) = receive(&rbms, request).await?;
    Ok((StatusCode::CREATED, Success(rbms.store_folder(&account.id, &folder).await?)))
}

async fn reorder(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, request: Request) -> Result<Success<Vec<FolderSummary>>> {
    rbms.limits.count(Limit::FolderWrite, &account.id)?;
    let (order, _place): (FolderOrder, _) = receive(&rbms, request).await?;
    Ok(Success(rbms.order_folders(&account.id, &order.folder_ids).await?))
}

async fn list_with_chart(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(md5): RbmsPath<String>,
) -> Result<Success<Vec<String>>> {
    rbms.limits.count(Limit::FolderRead, &account.id)?;
    let md5 = plain_hash(&md5);
    if ChartHashes::of(&md5).md5.is_none() {
        return Err(RbmsError::from(Code::ValidationError).with_field("md5"));
    }
    Ok(Success(rbms.folders_with(&account.id, &md5).await?))
}

async fn show(State(state): State<AppState>, SiteAccount(account): SiteAccount, RbmsPath(folder_id): RbmsPath<String>) -> Result<Response> {
    state.apps.rbms.limits.count(Limit::FolderRead, &account.id)?;
    check_folder_id(&folder_id)?;
    let write = |data: &Folder| serde_json::to_vec(&Envelope { success: true, data });
    answer(&state, &account.id, &folder_id, write).await
}

async fn rename(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(folder_id): RbmsPath<String>,
    request: Request,
) -> Result<Success<FolderSummary>> {
    rbms.limits.count(Limit::FolderWrite, &account.id)?;
    check_folder_id(&folder_id)?;
    let (text, _place): (FolderText, _) = receive(&rbms, request).await?;
    text.check()?;
    Ok(Success(rbms.rename_folder(&account.id, &folder_id, &text).await?))
}

async fn remove(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, RbmsPath(folder_id): RbmsPath<String>) -> Result<StatusCode> {
    rbms.limits.count(Limit::FolderWrite, &account.id)?;
    check_folder_id(&folder_id)?;
    if rbms.remove_folder(&account.id, &folder_id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Code::IrFolderNotFound.into())
    }
}

async fn add_items(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(folder_id): RbmsPath<String>,
    request: Request,
) -> Result<Success<FolderChange>> {
    rbms.limits.count(Limit::FolderWrite, &account.id)?;
    check_folder_id(&folder_id)?;
    let (added, _place): (AddedItems, _) = receive(&rbms, request).await?;
    Ok(Success(rbms.add_to_folder(&account.id, &folder_id, added.items).await?))
}

async fn replace_items(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(folder_id): RbmsPath<String>,
    request: Request,
) -> Result<Success<FolderChange>> {
    rbms.limits.count(Limit::FolderWrite, &account.id)?;
    check_folder_id(&folder_id)?;
    let (content, _place): (FolderContent, _) = receive(&rbms, request).await?;
    Ok(Success(rbms.replace_folder(&account.id, &folder_id, &content).await?))
}

async fn remove_items(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(folder_id): RbmsPath<String>,
    request: Request,
) -> Result<Success<FolderChange>> {
    rbms.limits.count(Limit::FolderWrite, &account.id)?;
    check_folder_id(&folder_id)?;
    let (removed, _place): (RemovedItems, _) = receive(&rbms, request).await?;
    Ok(Success(rbms.remove_from_folder(&account.id, &folder_id, &removed.md5s).await?))
}

async fn list_in_game(
    State(rbms): State<Rbms>,
    Player(account): Player,
    RbmsPath(player_id): RbmsPath<String>,
) -> Result<Json<FoldersInGame>> {
    require_self(&account, &player_id)?;
    rbms.limits.count(Limit::FolderRead, &account.id)?;
    let folders = rbms.folders_in_game(&account.id).await?;
    Ok(Json(FoldersInGame { folders }))
}

async fn show_in_game(
    State(state): State<AppState>,
    Player(account): Player,
    RbmsPath((player_id, folder_id)): RbmsPath<(String, String)>,
) -> Result<Response> {
    let rbms = &state.apps.rbms;
    require_self(&account, &player_id)?;
    rbms.limits.count(Limit::FolderRead, &account.id)?;
    if RATING_FOLDERS.contains(&folder_id.as_str()) {
        let folders = rbms.rating_folders(&account.id).await?;
        let folder = folders.into_iter().find(|folder| folder.id == folder_id);
        return Ok(Json(folder.ok_or(Code::IrFolderNotFound)?).into_response());
    }
    check_folder_id(&folder_id)?;
    answer(&state, &account.id, &folder_id, serde_json::to_vec).await
}

#[cfg(test)]
mod tests;
