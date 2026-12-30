use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{Spotify, connect::PROVIDER};
use crate::{
    error::{AppError, Result},
    extract::Patch,
    sql::begin_for_user,
    time::Timestamp,
};

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyAccount {
    pub id: i32,
    pub spotify_user_id: String,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub is_active: bool,
    /// Whether there are tokens with which the account can be used, as far as Spotify has told.
    is_linked: bool,
    key_count: i64,
    widget_token_count: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AccountChanges {
    #[serde(default)]
    #[garde(inner(length(chars, max = 100)))]
    display_name: Patch<String>,
    is_active: Option<bool>,
}

macro_rules! select_accounts {
    ($condition:literal, $($argument:expr),+ $(,)?) => {
        sqlx::query_as!(
            SpotifyAccount,
            r#"SELECT id AS "id!", spotify_user_id AS "spotify_user_id!", display_name, email, is_active AS "is_active!: bool",
                      EXISTS (SELECT 1 FROM account
                              WHERE account.id = spotify_accounts.better_auth_account_id AND account.access_token IS NOT NULL
                                AND (account.refresh_token IS NOT NULL OR account.access_token_expires_at IS NULL
                                     OR account.access_token_expires_at > NOW()))
                          AS "is_linked!: bool",
                      (SELECT COUNT(*) FROM spotify_api_keys WHERE spotify_account_id = spotify_accounts.id) AS "key_count!: i64",
                      (SELECT COUNT(*) FROM spotify_widget_tokens WHERE spotify_account_id = spotify_accounts.id)
                          AS "widget_token_count!: i64",
                      created_at AS "created_at!", updated_at AS "updated_at!"
               FROM spotify_accounts WHERE "# + $condition,
            $($argument),+
        )
    };
}

impl Spotify {
    pub async fn accounts(&self, user_id: &str) -> sqlx::Result<Vec<SpotifyAccount>> {
        select_accounts!("user_id = ? ORDER BY spotify_user_id", user_id)
            .fetch_all(&self.database)
            .await
    }

    pub async fn account(&self, id: i32, user_id: &str) -> Result<SpotifyAccount> {
        select_accounts!("id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::SpotifyAccountNotFound)
    }

    /// Changes an account. An empty name is no name, so the next time the account is connected it gets the one it has at Spotify.
    pub async fn change_account(&self, id: i32, user_id: &str, changes: AccountChanges) -> Result<()> {
        let changed = sqlx::query!(
            "
            UPDATE spotify_accounts
            SET display_name = IF(?, display_name, ?), is_active = COALESCE(?, is_active), updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            changes.display_name.is_keep(),
            changes.display_name.value().filter(|name| !name.trim().is_empty()),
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

    /// Deletes an account with everything that was created for it. Its tokens go as well, unless another account uses them too.
    pub async fn delete_account(&self, id: i32, user_id: &str) -> Result<()> {
        let mut transaction = begin_for_user(&self.database, user_id).await?;
        let oauth_account_id = sqlx::query_scalar!(
            "SELECT better_auth_account_id FROM spotify_accounts WHERE id = ? AND user_id = ?",
            id,
            user_id
        )
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(AppError::SpotifyAccountNotFound)?;
        sqlx::query!("DELETE FROM spotify_accounts WHERE id = ?", id)
            .execute(&mut *transaction)
            .await?;
        let is_shared = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM spotify_accounts WHERE better_auth_account_id = ?) AS "is_shared!: bool""#,
            oauth_account_id
        )
        .fetch_one(&mut *transaction)
        .await?;
        if !is_shared {
            sqlx::query!(
                "DELETE FROM account WHERE id = ? AND user_id = ? AND provider_id = ?",
                oauth_account_id,
                user_id,
                PROVIDER
            )
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}
