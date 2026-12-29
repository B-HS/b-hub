use chrono::TimeDelta;
use serde::{Serialize, Serializer};
use sqlx::{MySqlPool, types::Json};

use crate::{
    access::Permission,
    api_grant, api_limit,
    auth::User,
    error::{AppError, Result},
    time::Timestamp,
    token,
};

/// What tokens begin with, so that people and programs that look for leaked secrets recognize them. Older tokens have nothing there.
const PREFIX: &str = "hub_";
/// How much of a token lists show, so that its owner recognizes it.
const SHOWN_LENGTH: usize = 4;

const LIFETIME: TimeDelta = TimeDelta::days(90);
const MAX_PER_USER: i64 = 20;
const LAST_USED_PRECISION: TimeDelta = TimeDelta::minutes(5);

/// The tokens with which programs act for a user.
#[derive(Clone)]
pub struct ApiTokens {
    database: MySqlPool,
}

/// The names of the permissions of a token, as they are stored. Tokens from before there were permissions have none stored.
#[derive(Clone, Debug)]
pub struct StoredPermissions(Option<Json<Vec<String>>>);

/// The program behind a request, by its token.
pub struct Program {
    pub user: User,
    pub permissions: Vec<Permission>,
    /// How many requests all programs of the user may send in a minute, unless there is no limit.
    pub per_minute: Option<u32>,
    /// What the user has called the token.
    pub name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiToken {
    pub id: i32,
    pub name: Option<String>,
    pub last4: Option<String>,
    pub permissions: StoredPermissions,
    pub created_at: Timestamp,
    pub last_used_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
}

/// A token at the only moment at which it can be shown.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuedToken {
    pub token: String,
    id: u64,
    name: Option<String>,
    last4: String,
    permissions: StoredPermissions,
    expires_at: Timestamp,
    created_at: Timestamp,
}

impl From<Option<Json<Vec<String>>>> for StoredPermissions {
    fn from(names: Option<Json<Vec<String>>>) -> Self {
        Self(names)
    }
}

impl StoredPermissions {
    /// The permissions that still exist. One that the hub has dropped since opens nothing.
    fn known(&self) -> Vec<Permission> {
        match &self.0 {
            Some(names) => names.iter().filter_map(|name| api_grant::find(name)).collect(),
            None => vec![api_grant::RBMS],
        }
    }
}

impl Serialize for StoredPermissions {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.known().iter().map(ToString::to_string))
    }
}

/// Whether a credential claims to be one of these tokens. Other programs send theirs in the same header.
pub fn is_api_token(token: &str) -> bool {
    token.starts_with(PREFIX)
}

/// The hash that a token is stored by. It leaves out the prefix, so that a server from before there were permissions, which hashes all of
/// the token, does not take it for one that may do everything.
fn stored_hash(token: &str) -> String {
    token::hash(token.strip_prefix(PREFIX).unwrap_or(token))
}

impl ApiTokens {
    pub fn new(database: MySqlPool) -> Self {
        Self { database }
    }

    pub async fn list(&self, user_id: &str) -> sqlx::Result<Vec<ApiToken>> {
        sqlx::query_as!(
            ApiToken,
            r#"
            SELECT id, name, last4, permissions AS "permissions: Json<Vec<String>>", created_at, last_used_at, expires_at
            FROM api_token WHERE user_id = ? ORDER BY id
            "#,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    /// Finds the program that a token belongs to, unless the token has run out or its user is banned. The roles and the limit are those of
    /// this moment, so that a change counts for the next request.
    pub async fn authenticate(&self, token: &str) -> sqlx::Result<Option<Program>> {
        let (token_hash, now) = (stored_hash(token), Timestamp::now());
        let found = sqlx::query!(
            r#"
            SELECT user.id, user.name, user.email, user.email_verified AS "email_verified: bool", user.image,
                   user.created_at AS "created_at: Timestamp", user.updated_at AS "updated_at: Timestamp", user.role,
                   user.banned AS "banned: bool", user.ban_reason, user.ban_expires AS "ban_expires: Timestamp",
                   api_token.name AS token_name, api_token.permissions AS "permissions: Json<Vec<String>>", api_limit.requests_per_minute AS "own_limit?: u32",
                   (SELECT requests_per_minute FROM api_limit_default) AS "default_limit: u32"
            FROM api_token JOIN user ON user.id = api_token.user_id LEFT JOIN api_limit ON api_limit.user_id = user.id
            WHERE api_token.token = ? AND (api_token.expires_at IS NULL OR api_token.expires_at > ?)
                  AND NOT (COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?))
            "#,
            token_hash,
            now,
            now
        )
        .fetch_optional(&self.database)
        .await?;
        let Some(found) = found else {
            return Ok(None);
        };
        sqlx::query!(
            "UPDATE api_token SET last_used_at = ? WHERE token = ? AND (last_used_at IS NULL OR last_used_at <= ?)",
            now,
            token_hash,
            now - LAST_USED_PRECISION
        )
        .execute(&self.database)
        .await?;
        Ok(Some(Program {
            per_minute: api_limit::effective(found.role.as_deref(), found.own_limit, found.default_limit),
            permissions: StoredPermissions(found.permissions).known(),
            name: found.token_name,
            user: User {
                id: found.id,
                name: found.name,
                email: found.email,
                email_verified: found.email_verified,
                image: found.image,
                created_at: found.created_at,
                updated_at: found.updated_at,
                role: found.role,
                banned: found.banned,
                ban_reason: found.ban_reason,
                ban_expires: found.ban_expires,
            },
        }))
    }

    /// Creates a token and returns it. Only its hash is stored.
    ///
    /// Callers from before there were permissions name none. Their tokens can do what those could: administer the game.
    pub async fn create(
        &self,
        user_id: &str,
        name: Option<String>,
        permissions: Option<&[Permission]>,
        lifetime: Option<TimeDelta>,
    ) -> Result<IssuedToken> {
        let token = format!("{PREFIX}{}", token::generate());
        let last4 = token[token.len() - SHOWN_LENGTH..].to_owned();
        let permissions = permissions.map(|permissions| Json(permissions.iter().map(ToString::to_string).collect::<Vec<_>>()));
        let created_at = Timestamp::now();
        let expires_at = created_at + lifetime.unwrap_or(LIFETIME);
        let mut transaction = self.database.begin().await?;
        // Requests of the same user wait for each other here, so that together they cannot exceed the limit either.
        sqlx::query!("SELECT id FROM user WHERE id = ? FOR UPDATE", user_id)
            .fetch_one(&mut *transaction)
            .await?;
        let existing = sqlx::query_scalar!("SELECT COUNT(*) FROM api_token WHERE user_id = ?", user_id)
            .fetch_one(&mut *transaction)
            .await?;
        if existing >= MAX_PER_USER {
            return Err(AppError::CredentialLimitExceeded);
        }
        let inserted = sqlx::query!(
            "INSERT INTO api_token (user_id, token, last4, name, permissions, expires_at, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            user_id,
            stored_hash(&token),
            last4,
            name,
            permissions,
            expires_at,
            created_at
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(IssuedToken {
            token,
            id: inserted.last_insert_id(),
            name,
            last4,
            permissions: StoredPermissions(permissions),
            expires_at,
            created_at,
        })
    }

    pub async fn revoke(&self, user_id: &str, token: &str) -> sqlx::Result<()> {
        sqlx::query!("DELETE FROM api_token WHERE user_id = ? AND token = ?", user_id, stored_hash(token))
            .execute(&self.database)
            .await?;
        Ok(())
    }

    /// Returns whether the user had the token.
    pub async fn delete(&self, user_id: &str, id: i32) -> sqlx::Result<bool> {
        let deleted = sqlx::query!("DELETE FROM api_token WHERE user_id = ? AND id = ?", user_id, id)
            .execute(&self.database)
            .await?;
        Ok(deleted.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_server_does_not_know_new_tokens() {
        assert_eq!(stored_hash("older"), token::hash("older"));
        assert_ne!(stored_hash("hub_newer"), token::hash("hub_newer"));
        assert!(is_api_token("hub_newer"));
        assert!(!is_api_token("older"));
    }

    #[test]
    fn stored_names_that_are_gone_open_nothing() {
        let known = |names: &[&str]| StoredPermissions(Some(Json(names.iter().map(ToString::to_string).collect()))).known();
        assert_eq!(known(&["own:nothing:read", "all:rbms:write"]), [api_grant::RBMS]);
        assert_eq!(known(&[]), []);
        assert_eq!(StoredPermissions(None).known(), [api_grant::RBMS]);
    }
}
