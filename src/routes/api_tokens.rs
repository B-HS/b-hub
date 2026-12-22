use axum::extract::State;
use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;

use crate::{
    error::Result,
    extract::{CurrentUser, ValidJson},
    response::Success,
    time::Timestamp,
    token,
};

const LIFETIME: TimeDelta = TimeDelta::days(90);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiToken {
    id: i32,
    name: Option<String>,
    created_at: Timestamp,
    last_used_at: Option<Timestamp>,
}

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

pub async fn list(CurrentUser(user): CurrentUser, State(database): State<MySqlPool>) -> Result<Success<Vec<ApiToken>>> {
    let tokens = sqlx::query_as!(
        ApiToken,
        "SELECT id, name, created_at, last_used_at FROM api_token WHERE user_id = ? ORDER BY id",
        user.id
    )
    .fetch_all(&database)
    .await?;
    Ok(Success(tokens))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    ValidJson(input): ValidJson<NewToken>,
) -> Result<Success<CreatedToken>> {
    let token = token::generate();
    sqlx::query!(
        "INSERT INTO api_token (user_id, token, name, expires_at) VALUES (?, ?, ?, ?)",
        user.id,
        token::hash(&token),
        input.name,
        Timestamp::now() + LIFETIME
    )
    .execute(&database)
    .await?;
    Ok(Success(CreatedToken { token }))
}

pub async fn revoke(
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    ValidJson(input): ValidJson<RevokedToken>,
) -> Result<Success<Deleted>> {
    sqlx::query!(
        "DELETE FROM api_token WHERE user_id = ? AND token = ?",
        user.id,
        token::hash(&input.token)
    )
    .execute(&database)
    .await?;
    Ok(Success(Deleted { deleted: true }))
}
