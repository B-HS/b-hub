use chrono::TimeDelta;
use serde::Serialize;
use sqlx::MySqlPool;

use crate::{time::Timestamp, token};

const LIFETIME: TimeDelta = TimeDelta::days(90);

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
    #[serde(skip)]
    pub expires_at: Option<Timestamp>,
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
    pub async fn create(&self, user_id: &str, name: Option<&str>) -> sqlx::Result<String> {
        let token = token::generate();
        sqlx::query!(
            "INSERT INTO api_token (user_id, token, name, expires_at) VALUES (?, ?, ?, ?)",
            user_id,
            token::hash(&token),
            name,
            Timestamp::now() + LIFETIME
        )
        .execute(&self.database)
        .await?;
        Ok(token)
    }

    pub async fn revoke(&self, user_id: &str, token: &str) -> sqlx::Result<()> {
        sqlx::query!("DELETE FROM api_token WHERE user_id = ? AND token = ?", user_id, token::hash(token))
            .execute(&self.database)
            .await?;
        Ok(())
    }

    pub async fn delete(&self, user_id: &str, id: i32) -> sqlx::Result<()> {
        sqlx::query!("DELETE FROM api_token WHERE user_id = ? AND id = ?", user_id, id)
            .execute(&self.database)
            .await?;
        Ok(())
    }
}
