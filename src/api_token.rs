use chrono::TimeDelta;
use serde::Serialize;
use sqlx::MySqlPool;

use crate::{
    error::{AppError, Result},
    time::Timestamp,
    token,
};

const LIFETIME: TimeDelta = TimeDelta::days(90);
const MAX_PER_USER: i64 = 20;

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
