use axum::extract::State;
use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    api_token::{ApiToken, ApiTokens, IssuedToken},
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
};

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
pub struct NewToken {
    #[garde(length(chars, min = 1, max = 100))]
    name: Option<String>,
    #[garde(range(min = 1, max = 365))]
    expires_in_days: Option<i64>,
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
) -> Result<Success<IssuedToken>> {
    let lifetime = input.expires_in_days.map(TimeDelta::days);
    Ok(Success(tokens.create(&user.id, input.name, lifetime).await?))
}

pub async fn revoke(
    CurrentUser(user): CurrentUser,
    State(tokens): State<ApiTokens>,
    ValidJson(input): ValidJson<RevokedToken>,
) -> Result<Success<Deleted>> {
    tokens.revoke(&user.id, &input.token).await?;
    Ok(Success(Deleted { deleted: true }))
}

pub async fn delete(CurrentUser(user): CurrentUser, State(tokens): State<ApiTokens>, Id(id): Id) -> Result<Success<Deleted>> {
    if !tokens.delete(&user.id, id).await? {
        return Err(AppError::NotFound);
    }
    Ok(Success(Deleted { deleted: true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_names_and_lifetimes() {
        let is_valid = |name: Option<String>, expires_in_days| NewToken { name, expires_in_days }.validate().is_ok();
        assert!(is_valid(None, None));
        for (length, expected) in [(0, false), (1, true), (100, true), (101, false)] {
            assert_eq!(is_valid(Some("가".repeat(length)), None), expected, "{length}");
        }
        for (days, expected) in [(-1, false), (0, false), (1, true), (365, true), (366, false)] {
            assert_eq!(is_valid(None, Some(days)), expected, "{days}");
        }
    }
}
