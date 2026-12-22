use garde::Validate;
use serde::{Deserialize, Serialize};

use super::Spotify;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
    token,
};

/// A key or a widget to create for one of the accounts of a user.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewCredential {
    spotify_account_id: i32,
    #[garde(inner(length(chars, max = 100)))]
    name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySummary {
    pub id: i32,
    pub spotify_account_id: i32,
    pub name: Option<String>,
    pub expires_at: Option<Timestamp>,
    pub last_used_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetTokenSummary {
    pub id: i32,
    pub spotify_account_id: i32,
    pub name: Option<String>,
    pub is_active: bool,
    pub created_at: Timestamp,
}

impl Spotify {
    pub async fn keys(&self, user_id: &str) -> sqlx::Result<Vec<KeySummary>> {
        sqlx::query_as!(
            KeySummary,
            "
            SELECT id, spotify_account_id, name, expires_at, last_used_at, created_at
            FROM spotify_api_keys
            WHERE user_id = ?
            ORDER BY id
            ",
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    /// Creates a key and returns it. It cannot be shown again.
    pub async fn create_key(&self, user_id: &str, new: NewCredential) -> Result<String> {
        let key = token::generate();
        let created = sqlx::query!(
            "
            INSERT INTO spotify_api_keys (user_id, spotify_account_id, token, name)
            SELECT user_id, id, ?, ? FROM spotify_accounts WHERE id = ? AND user_id = ?
            ",
            token::hash(&key),
            new.name,
            new.spotify_account_id,
            user_id
        )
        .execute(&self.database)
        .await?;
        if created.rows_affected() == 0 {
            return Err(AppError::SpotifyAccountNotFound);
        }
        Ok(key)
    }

    pub async fn delete_key(&self, id: i32, user_id: &str) -> sqlx::Result<()> {
        sqlx::query!("DELETE FROM spotify_api_keys WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await
            .map(drop)
    }

    pub async fn widget_tokens(&self, user_id: &str) -> sqlx::Result<Vec<WidgetTokenSummary>> {
        sqlx::query_as!(
            WidgetTokenSummary,
            r#"
            SELECT id, spotify_account_id, name, is_active AS "is_active: bool", created_at
            FROM spotify_widget_tokens
            WHERE user_id = ?
            ORDER BY id
            "#,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    pub async fn create_widget_token(&self, user_id: &str, new: NewCredential) -> Result<String> {
        let token = token::generate_short();
        let created = sqlx::query!(
            "
            INSERT INTO spotify_widget_tokens (user_id, spotify_account_id, token, name)
            SELECT user_id, id, ?, ? FROM spotify_accounts WHERE id = ? AND user_id = ?
            ",
            token::hash(&token),
            new.name,
            new.spotify_account_id,
            user_id
        )
        .execute(&self.database)
        .await?;
        if created.rows_affected() == 0 {
            return Err(AppError::SpotifyAccountNotFound);
        }
        Ok(token)
    }

    pub async fn activate_widget_token(&self, id: i32, user_id: &str, is_active: bool) -> sqlx::Result<()> {
        sqlx::query!(
            "UPDATE spotify_widget_tokens SET is_active = ?, updated_at = ? WHERE id = ? AND user_id = ?",
            is_active,
            Timestamp::now(),
            id,
            user_id
        )
        .execute(&self.database)
        .await
        .map(drop)
    }

    pub async fn delete_widget_token(&self, id: i32, user_id: &str) -> sqlx::Result<()> {
        sqlx::query!("DELETE FROM spotify_widget_tokens WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await
            .map(drop)
    }
}
