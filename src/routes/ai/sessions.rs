use axum::extract::State;

use crate::{
    ai::{Ai, Message, NewSession, Session, SessionChanges, SessionFilter},
    error::Result,
    extract::{CurrentUser, Id, ListQuery, PageQuery, ValidJson, ValidQuery},
    listing::MAX_LIMIT,
    response::{DELETED, Deleted, Page, Success},
};

/// Messages are read in bulk, so there are more on a page than of other things.
const MESSAGES_ON_PAGE: u32 = 50;

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    ListQuery(filter, paging): ListQuery<SessionFilter>,
) -> Result<Page<Session>> {
    let (items, total) = ai.sessions(&user.id, &filter, paging).await?;
    Ok(paging.page_of(items, total))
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
    ValidQuery(page): ValidQuery<PageQuery<MAX_LIMIT, MESSAGES_ON_PAGE>>,
) -> Result<Page<Message>> {
    let paging = page.paging();
    let (items, total) = ai.messages(&user.id, &id, paging).await?;
    Ok(paging.page_of(items, total))
}
