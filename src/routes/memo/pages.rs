use axum::{extract::State, http::StatusCode};
use uuid::Uuid;

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{Destination, Memo, NewPage, Operation, Page, PageChanges, PageDetail, PageList, PageQuery},
    response::Success,
};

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
    ValidJson(page): ValidJson<NewPage>,
) -> Result<(StatusCode, Success<Page>)> {
    let page = memo.change(&user.id, Operation::Create { page }).await?;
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
