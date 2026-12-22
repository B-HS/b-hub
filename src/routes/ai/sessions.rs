use axum::extract::State;
use garde::Validate;
use serde::Deserialize;

use super::{DELETED, Deleted};
use crate::{
    ai::{Ai, Message, NewSession, Session, SessionChanges, SessionFilter},
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    response::{Page, Success},
};

const DEFAULT_LIMIT: u32 = 50;

#[derive(Deserialize, Validate)]
pub struct PageQuery {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = 100))]
    limit: u32,
}

fn first_page() -> u32 {
    1
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    ValidQuery(filter): ValidQuery<SessionFilter>,
) -> Result<Page<Session>> {
    let (items, total) = ai.sessions(&user.id, &filter).await?;
    Ok(Page {
        items,
        page: filter.page,
        limit: filter.limit,
        total,
    })
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    ValidJson(new): ValidJson<NewSession>,
) -> Result<Success<Session>> {
    ai.create_session(&user.id, new).await.map(Success)
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    Id(id): Id<String>,
    ValidJson(changes): ValidJson<SessionChanges>,
) -> Result<Success<Session>> {
    ai.change_session(&user.id, &id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(ai): State<Ai>, Id(id): Id<String>) -> Result<Success<Deleted>> {
    ai.delete_session(&user.id, &id).await?;
    Ok(Success(DELETED))
}

pub async fn messages(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    Id(id): Id<String>,
    ValidQuery(PageQuery { page, limit }): ValidQuery<PageQuery>,
) -> Result<Page<Message>> {
    let (items, total) = ai.messages(&user.id, &id, page, limit).await?;
    Ok(Page { items, page, limit, total })
}
