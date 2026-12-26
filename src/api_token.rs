use chrono::TimeDelta;
use serde::Serialize;
use sqlx::MySqlPool;

use crate::{
    auth::User,
    error::{AppError, Result},
    time::Timestamp,
    token,
};

const LIFETIME: TimeDelta = TimeDelta::days(90);
const MAX_PER_USER: i64 = 20;
const LAST_USED_PRECISION: TimeDelta = TimeDelta::minutes(5);

/// The tokens with which programs act for a user.
#[derive(Clone)]
pub struct ApiTokens {
    database: MySqlPool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiToken {
    pub id: i32,
    pub name: Option<String>,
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
    expires_at: Timestamp,
    created_at: Timestamp,
}

impl ApiTokens {
    pub fn new(database: MySqlPool) -> Self {
        Self { database }
    }

    pub async fn list(&self, user_id: &str) -> sqlx::Result<Vec<ApiToken>> {
        sqlx::query_as!(
            ApiToken,
            "SELECT id, name, created_at, last_used_at, expires_at FROM api_token WHERE user_id = ? ORDER BY id",
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    /// Finds the user that a program acts for, unless the token has run out or the user is banned.
    pub async fn authenticate(&self, token: &str) -> sqlx::Result<Option<User>> {
        let (token_hash, now) = (token::hash(token), Timestamp::now());
        let user = sqlx::query_as!(
            User,
            r#"
            SELECT user.id, user.name, user.email, user.email_verified AS "email_verified: bool", user.image, user.created_at,
                   user.updated_at, user.role, user.banned AS "banned: bool", user.ban_reason, user.ban_expires
            FROM api_token JOIN user ON user.id = api_token.user_id
            WHERE api_token.token = ? AND (api_token.expires_at IS NULL OR api_token.expires_at > ?)
                  AND NOT (COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?))
            "#,
            token_hash,
            now,
            now
        )
        .fetch_optional(&self.database)
        .await?;
        if user.is_some() {
            sqlx::query!(
                "UPDATE api_token SET last_used_at = ? WHERE token = ? AND (last_used_at IS NULL OR last_used_at <= ?)",
                now,
                token_hash,
                now - LAST_USED_PRECISION
            )
            .execute(&self.database)
            .await?;
        }
        Ok(user)
    }

    /// Creates a token and returns it. Only its hash is stored.
    pub async fn create(&self, user_id: &str, name: Option<String>, lifetime: Option<TimeDelta>) -> Result<IssuedToken> {
        let token = token::generate();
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
            "INSERT INTO api_token (user_id, token, name, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
            user_id,
            token::hash(&token),
            name,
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
            expires_at,
            created_at,
        })
    }

    pub async fn revoke(&self, user_id: &str, token: &str) -> sqlx::Result<()> {
        sqlx::query!("DELETE FROM api_token WHERE user_id = ? AND token = ?", user_id, token::hash(token))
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
