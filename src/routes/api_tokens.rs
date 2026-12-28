use axum::extract::State;
use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    access::Permission,
    api_grant::{self, Endpoint, GRANTS, OPEN},
    api_limit::ApiLimits,
    api_token::{ApiToken, ApiTokens, IssuedToken},
    error::{AppError, InvalidField, Result},
    extract::{CurrentUser, Id, Reason, ValidJson},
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
    #[garde(inner(length(min = 1)))]
    permissions: Option<Vec<String>>,
}

/// What a user can let programs do.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choices {
    permissions: Vec<Choice>,
    /// What programs may call with any token.
    open: &'static [Endpoint],
    /// How many requests all programs of the user may send in a minute, or null when there is no limit.
    per_minute: Option<u32>,
}

#[derive(Serialize)]
struct Choice {
    /// What a new token is given it by.
    name: String,
    reach: &'static str,
    resource: &'static str,
    action: &'static str,
    endpoints: &'static [Endpoint],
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

/// Lists only what the roles of the user permit at the moment.
pub async fn permissions(CurrentUser(user): CurrentUser, State(limits): State<ApiLimits>) -> Result<Success<Choices>> {
    let roles = user.role.as_deref();
    let choices = GRANTS.iter().filter(|grant| grant.permission.is_within(roles)).map(|grant| {
        let Permission { reach, resource, action } = grant.permission;
        Choice {
            name: grant.permission.to_string(),
            reach: reach.into(),
            resource: resource.into(),
            action: action.into(),
            endpoints: grant.endpoints,
        }
    });
    Ok(Success(Choices {
        permissions: choices.collect(),
        open: OPEN,
        per_minute: limits.of(&user.id, roles).await?,
    }))
}

/// Reads the permissions that a user has chosen, in the order of [`GRANTS`]. Nobody can give a program more than they have themselves.
fn chosen(names: &[String], roles: Option<&str>) -> Result<Vec<Permission>> {
    let is_usable = |name: &String| api_grant::find(name).is_some_and(|permission| permission.is_within(roles));
    let refused = names.iter().enumerate().filter(|(_, name)| !is_usable(name));
    let refused: Vec<_> = refused
        .map(|(index, _)| InvalidField::new(format!("permissions[{index}]"), Reason::InvalidValue))
        .collect();
    if !refused.is_empty() {
        return Err(AppError::invalid_fields(refused));
    }
    let permissions = GRANTS.iter().map(|grant| grant.permission);
    Ok(permissions.filter(|permission| names.contains(&permission.to_string())).collect())
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(tokens): State<ApiTokens>,
    ValidJson(input): ValidJson<NewToken>,
) -> Result<Success<IssuedToken>> {
    let lifetime = input.expires_in_days.map(TimeDelta::days);
    let permissions = input.permissions.map(|names| chosen(&names, user.role.as_deref())).transpose()?;
    let issued = tokens.create(&user.id, input.name, permissions.as_deref(), lifetime).await?;
    Ok(Success(issued))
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
        let is_valid = |name: Option<String>, expires_in_days| {
            NewToken {
                name,
                expires_in_days,
                permissions: None,
            }
            .validate()
            .is_ok()
        };
        assert!(is_valid(None, None));
        for (length, expected) in [(0, false), (1, true), (100, true), (101, false)] {
            assert_eq!(is_valid(Some("가".repeat(length)), None), expected, "{length}");
        }
        for (days, expected) in [(-1, false), (0, false), (1, true), (365, true), (366, false)] {
            assert_eq!(is_valid(None, Some(days)), expected, "{days}");
        }
    }

    #[test]
    fn nobody_gives_a_program_more_than_they_have() {
        let choose = |names: &[&str], roles| {
            let names: Vec<_> = names.iter().map(ToString::to_string).collect();
            chosen(&names, roles).map(|permissions| permissions.iter().map(ToString::to_string).collect::<Vec<_>>())
        };
        let own = ["own:mail:send", "own:calendar:read", "own:mail:send"];
        assert_eq!(choose(&own, None).unwrap(), ["own:calendar:read", "own:mail:send"]);
        assert_eq!(choose(&["all:post:write"], Some("editor")).unwrap(), ["all:post:write"]);
        for (name, roles) in [
            ("all:post:write", None),
            ("all:post:write", Some("user,operator")),
            ("all:trender:write", Some("operator")),
            ("all:rbms:write", Some("editor,operator")),
            ("all:user:set-role", Some("admin")),
            ("own:calendar:ban", Some("admin")),
            ("calendar:read", Some("admin")),
        ] {
            let Err(AppError::ValidationError(refused)) = choose(&["own:calendar:read", name], roles) else {
                panic!("{name} {roles:?}");
            };
            assert_eq!(
                refused.fields,
                [InvalidField::new("permissions[1]", Reason::InvalidValue)],
                "{name} {roles:?}"
            );
        }
    }
}
