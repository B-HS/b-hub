use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::Spotify;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
    token,
};

/// As many keys, and as many widgets, as a user may have at the same time.
const MAX_KEYS: i64 = 20;
const MAX_WIDGET_TOKENS: i64 = 20;

/// A key to create for one of the accounts of a user. It works forever unless it is given a lifetime.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewKey {
    spotify_account_id: i32,
    #[garde(inner(length(chars, max = 100)))]
    name: Option<String>,
    #[garde(inner(range(min = 1, max = 365)))]
    expires_in_days: Option<i64>,
}

/// A widget to create for one of the accounts of a user. Widgets are switched off instead of ending by themselves.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewWidgetToken {
    spotify_account_id: i32,
    #[garde(inner(length(chars, max = 100)))]
    name: Option<String>,
}

/// A new key. Only its hash is stored, so it cannot be shown again.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedKey {
    pub key: String,
    id: i32,
    name: Option<String>,
    expires_at: Option<Timestamp>,
    created_at: Timestamp,
}

/// A new widget. Only the hash of its token is stored, so the addresses cannot be shown again.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWidgetToken {
    pub token: String,
    id: i32,
    name: Option<String>,
    created_at: Timestamp,
    urls: WidgetUrls,
}

/// Where a widget is found: as an image, as a page to embed, and as what other programs read.
#[derive(Serialize)]
struct WidgetUrls {
    image: String,
    widget: String,
    data: String,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct KeySummary {
    pub id: i32,
    pub spotify_account_id: i32,
    pub name: Option<String>,
    pub expires_at: Option<Timestamp>,
    pub last_used_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

#[derive(Serialize, FromRow)]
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

    pub async fn create_key(&self, user_id: &str, new: NewKey) -> Result<CreatedKey> {
        let mut transaction = self.begin_for(user_id).await?;
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM spotify_api_keys WHERE user_id = ?", user_id);
        if count.fetch_one(&mut *transaction).await? >= MAX_KEYS {
            return Err(AppError::CredentialLimitExceeded);
        }
        let key = token::generate();
        let created_at = Timestamp::now();
        let expires_at = new.expires_in_days.map(|days| created_at + TimeDelta::days(days));
        let inserted = sqlx::query!(
            "
            INSERT INTO spotify_api_keys (user_id, spotify_account_id, token, name, expires_at, created_at)
            SELECT user_id, id, ?, ?, ?, ? FROM spotify_accounts WHERE id = ? AND user_id = ?
            ",
            token::hash(&key),
            new.name,
            expires_at,
            created_at,
            new.spotify_account_id,
            user_id
        )
        .execute(&mut *transaction)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(AppError::SpotifyAccountNotFound);
        }
        transaction.commit().await?;
        Ok(CreatedKey {
            key,
            id: i32::try_from(inserted.last_insert_id()).expect("id is an INT column"),
            name: new.name,
            expires_at,
            created_at,
        })
    }

    pub async fn delete_key(&self, id: i32, user_id: &str) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM spotify_api_keys WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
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

    pub async fn create_widget_token(&self, user_id: &str, new: NewWidgetToken) -> Result<CreatedWidgetToken> {
        let mut transaction = self.begin_for(user_id).await?;
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM spotify_widget_tokens WHERE user_id = ?", user_id);
        if count.fetch_one(&mut *transaction).await? >= MAX_WIDGET_TOKENS {
            return Err(AppError::CredentialLimitExceeded);
        }
        let token = token::generate_short();
        let created_at = Timestamp::now();
        let inserted = sqlx::query!(
            "
            INSERT INTO spotify_widget_tokens (user_id, spotify_account_id, token, name, created_at, updated_at)
            SELECT user_id, id, ?, ?, ?, ? FROM spotify_accounts WHERE id = ? AND user_id = ?
            ",
            token::hash(&token),
            new.name,
            created_at,
            created_at,
            new.spotify_account_id,
            user_id
        )
        .execute(&mut *transaction)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(AppError::SpotifyAccountNotFound);
        }
        transaction.commit().await?;
        Ok(CreatedWidgetToken {
            urls: WidgetUrls {
                image: self.widget_address(&token, ""),
                widget: self.widget_address(&token, "/widget"),
                data: self.widget_address(&token, "/data"),
            },
            token,
            id: i32::try_from(inserted.last_insert_id()).expect("id is an INT column"),
            name: new.name,
            created_at,
        })
    }

    pub async fn activate_widget_token(&self, id: i32, user_id: &str, is_active: bool) -> Result<()> {
        let changed = sqlx::query!(
            "UPDATE spotify_widget_tokens SET is_active = ?, updated_at = ? WHERE id = ? AND user_id = ?",
            is_active,
            Timestamp::now(),
            id,
            user_id
        )
        .execute(&self.database)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::SpotifyWidgetTokenNotFound);
        }
        Ok(())
    }

    pub async fn delete_widget_token(&self, id: i32, user_id: &str) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM spotify_widget_tokens WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::SpotifyWidgetTokenNotFound);
        }
        Ok(())
    }
}
