use garde::Validate;
use serde::{Deserialize, Serialize};

use super::Spotify;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyAccount {
    pub id: i32,
    pub spotify_user_id: String,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub is_active: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AccountChanges {
    #[garde(inner(length(chars, max = 100)))]
    display_name: Option<String>,
    is_active: Option<bool>,
}

impl Spotify {
    pub async fn accounts(&self, user_id: &str) -> sqlx::Result<Vec<SpotifyAccount>> {
        sqlx::query_as!(
            SpotifyAccount,
            r#"
            SELECT id, spotify_user_id, display_name, email, is_active AS "is_active: bool", created_at, updated_at
            FROM spotify_accounts
            WHERE user_id = ?
            ORDER BY spotify_user_id
            "#,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    pub async fn account(&self, id: i32, user_id: &str) -> Result<SpotifyAccount> {
        sqlx::query_as!(
            SpotifyAccount,
            r#"
            SELECT id, spotify_user_id, display_name, email, is_active AS "is_active: bool", created_at, updated_at
            FROM spotify_accounts
            WHERE id = ? AND user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::SpotifyAccountNotFound)
    }

    pub async fn change_account(&self, id: i32, user_id: &str, changes: AccountChanges) -> Result<()> {
        let changed = sqlx::query!(
            "
            UPDATE spotify_accounts
            SET display_name = COALESCE(?, display_name), is_active = COALESCE(?, is_active), updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            changes.display_name,
            changes.is_active,
            Timestamp::now(),
            id,
            user_id
        )
        .execute(&self.database)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::SpotifyAccountNotFound);
        }
        Ok(())
    }

    pub async fn delete_account(&self, id: i32, user_id: &str) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM spotify_accounts WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::SpotifyAccountNotFound);
        }
        Ok(())
    }
}
