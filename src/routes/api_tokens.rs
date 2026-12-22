use axum::extract::State;
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    api_token::{ApiToken, ApiTokens},
    error::Result,
    extract::{CurrentUser, ValidJson},
    response::Success,
};

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct NewToken {
    #[garde(length(chars, min = 1, max = 100))]
    name: Option<String>,
}

#[derive(Serialize)]
pub struct CreatedToken {
    token: String,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct RevokedToken {
    #[garde(length(chars, min = 1))]
    token: String,
}

#[derive(Serialize)]
pub struct Deleted {
    deleted: bool,
}

pub async fn list(CurrentUser(user): CurrentUser, State(tokens): State<ApiTokens>) -> Result<Success<Vec<ApiToken>>> {
    Ok(Success(tokens.list(&user.id).await?))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(tokens): State<ApiTokens>,
    ValidJson(input): ValidJson<NewToken>,
) -> Result<Success<CreatedToken>> {
    let token = tokens.create(&user.id, input.name.as_deref()).await?;
    Ok(Success(CreatedToken { token }))
}

pub async fn revoke(
    CurrentUser(user): CurrentUser,
    State(tokens): State<ApiTokens>,
    ValidJson(input): ValidJson<RevokedToken>,
) -> Result<Success<Deleted>> {
    tokens.revoke(&user.id, &input.token).await?;
    Ok(Success(Deleted { deleted: true }))
}
