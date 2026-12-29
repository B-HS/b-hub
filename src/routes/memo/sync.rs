use axum::extract::State;
use garde::Validate;
use serde::Deserialize;

use crate::{
    access::{Action, Permission, Resource},
    error::Result,
    extract::{CurrentUser, Requester, ValidJson, ValidQuery},
    memo::{Changes, Memo, Mutation, Outcomes, Overview},
    response::Success,
};

const DEFAULT_LIMIT: u32 = 200;
const MAX_LIMIT: u32 = 500;
const MAX_MUTATIONS: usize = 100;

#[derive(Deserialize, Validate)]
pub struct ChangeQuery {
    /// Where the last answer ended. Without one, everything is new.
    #[garde(skip)]
    cursor: Option<String>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

#[derive(Deserialize, Validate)]
pub struct Mutations {
    #[garde(length(min = 1, max = MAX_MUTATIONS), dive)]
    mutations: Vec<Mutation>,
}

pub async fn bootstrap(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<Overview>> {
    memo.overview(&user.id).await.map(Success)
}

pub async fn changes(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(ChangeQuery { cursor, limit }): ValidQuery<ChangeQuery>,
) -> Result<Success<Changes>> {
    let cursor = cursor.map(|cursor| cursor.parse()).transpose()?;
    memo.changes(&user.id, cursor, limit.unwrap_or(DEFAULT_LIMIT)).await.map(Success)
}

pub async fn mutate(
    requester: Requester,
    State(memo): State<Memo>,
    ValidJson(Mutations { mutations }): ValidJson<Mutations>,
) -> Result<Success<Outcomes>> {
    if mutations.iter().any(|mutation| mutation.operation().is_deletion()) {
        requester.require(Permission::own(Resource::Memo, Action::Delete))?;
    }
    memo.mutate(&requester.user.id, &mutations).await.map(Success)
}
