use axum::{extract::State, http::StatusCode};
use garde::Validate;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{Destination, Memo, NewWrittenPage, Operation, Page, PageChanges, PageDetail, PageList, PageQuery},
    response::Success,
};

#[derive(Deserialize, Validate)]
pub struct NewCopy {
    /// Names the copy, so that sending the request again does not make another.
    #[serde(default = "Uuid::new_v4")]
    #[garde(skip)]
    id: Uuid,
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(query): ValidQuery<PageQuery>,
) -> Result<Success<PageList>> {
    memo.list(&user.id, query).await.map(Success)
}

pub async fn show(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<PageDetail>> {
    memo.page(&user.id, id).await.map(Success)
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(page): ValidJson<NewWrittenPage>,
) -> Result<(StatusCode, Success<Page>)> {
    let page = memo.create(&user.id, page).await?;
    Ok((StatusCode::CREATED, Success(page)))
}

/// Copies a page with everything below it.
pub async fn duplicate(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(copy): ValidJson<NewCopy>,
) -> Result<(StatusCode, Success<Page>)> {
    let page = memo.duplicate(&user.id, page_id, copy.id).await?;
    Ok((StatusCode::CREATED, Success(page)))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(changes): ValidJson<PageChanges>,
) -> Result<Success<Page>> {
    memo.change(&user.id, Operation::Update { page_id, changes }).await.map(Success)
}

pub async fn relocate(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(destination): ValidJson<Destination>,
) -> Result<Success<Page>> {
    memo.change(&user.id, Operation::Move { page_id, destination }).await.map(Success)
}

pub async fn trash(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Page>> {
    memo.change(&user.id, Operation::Trash { page_id }).await.map(Success)
}

pub async fn restore(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Page>> {
    memo.change(&user.id, Operation::Restore { page_id }).await.map(Success)
}
