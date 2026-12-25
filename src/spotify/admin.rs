//! What administrators see and change of the accounts that users have connected. Keys and tokens themselves are left out.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{KeySummary, Spotify, SpotifyAccount, WidgetTokenSummary};
use crate::{
    error::{AppError, Result},
    listing::{Listing, MAX_LIMIT, Paging, default_limit, first_page},
    response::Page,
    time::Timestamp,
};

const ACCOUNTS: Listing<'_> = Listing {
    columns: "spotify_accounts.id, spotify_accounts.user_id, user.email AS user_email, spotify_accounts.spotify_user_id, \
              spotify_accounts.display_name, spotify_accounts.email, spotify_accounts.is_active, \
              EXISTS (SELECT 1 FROM account \
                      WHERE account.id = spotify_accounts.better_auth_account_id AND account.access_token IS NOT NULL \
                        AND (account.refresh_token IS NOT NULL OR account.access_token_expires_at IS NULL \
                             OR account.access_token_expires_at > NOW())) AS is_linked, \
              (SELECT COUNT(*) FROM spotify_api_keys WHERE spotify_account_id = spotify_accounts.id) AS key_count, \
              (SELECT COUNT(*) FROM spotify_widget_tokens WHERE spotify_account_id = spotify_accounts.id) AS widget_token_count, \
              spotify_accounts.created_at, spotify_accounts.updated_at",
    from: "spotify_accounts JOIN user ON user.id = spotify_accounts.user_id",
    order: "spotify_accounts.created_at DESC, spotify_accounts.id DESC",
};
const KEYS: Listing<'_> = Listing {
    columns: "spotify_api_keys.id, spotify_api_keys.user_id, user.email AS user_email, spotify_api_keys.spotify_account_id, \
              COALESCE(spotify_accounts.display_name, spotify_accounts.spotify_user_id) AS account_name, spotify_api_keys.name, \
              spotify_api_keys.expires_at, spotify_api_keys.last_used_at, spotify_api_keys.created_at",
    from: "spotify_api_keys JOIN user ON user.id = spotify_api_keys.user_id \
           JOIN spotify_accounts ON spotify_accounts.id = spotify_api_keys.spotify_account_id",
    order: "spotify_api_keys.created_at DESC, spotify_api_keys.id DESC",
};
const WIDGET_TOKENS: Listing<'_> = Listing {
    columns: "spotify_widget_tokens.id, spotify_widget_tokens.user_id, user.email AS user_email, \
              spotify_widget_tokens.spotify_account_id, \
              COALESCE(spotify_accounts.display_name, spotify_accounts.spotify_user_id) AS account_name, spotify_widget_tokens.name, \
              spotify_widget_tokens.is_active, spotify_widget_tokens.created_at, spotify_widget_tokens.updated_at",
    from: "spotify_widget_tokens JOIN user ON user.id = spotify_widget_tokens.user_id \
           JOIN spotify_accounts ON spotify_accounts.id = spotify_widget_tokens.spotify_account_id",
    order: "spotify_widget_tokens.created_at DESC, spotify_widget_tokens.id DESC",
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AccountQuery {
    q: Option<String>,
    user_id: Option<String>,
    is_active: Option<bool>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct KeyQuery {
    q: Option<String>,
    user_id: Option<String>,
    account_id: Option<i32>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct WidgetTokenQuery {
    q: Option<String>,
    user_id: Option<String>,
    account_id: Option<i32>,
    is_active: Option<bool>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

/// An account with the user it belongs to.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct OwnedAccount {
    user_id: String,
    user_email: String,
    #[serde(flatten)]
    #[sqlx(flatten)]
    account: SpotifyAccount,
}

/// A key with the user and the account it belongs to.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct OwnedKey {
    user_id: String,
    user_email: String,
    account_name: String,
    #[serde(flatten)]
    #[sqlx(flatten)]
    key: KeySummary,
}

/// A widget with the user and the account it belongs to.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct OwnedWidgetToken {
    user_id: String,
    user_email: String,
    account_name: String,
    #[serde(flatten)]
    #[sqlx(flatten)]
    token: WidgetTokenSummary,
    updated_at: Timestamp,
}

impl Spotify {
    pub async fn all_accounts(&self, query: &AccountQuery) -> sqlx::Result<Page<OwnedAccount>> {
        ACCOUNTS
            .page(&self.database, Paging::new(query.page, query.limit), |rows| {
                rows.contains(
                    &["user.email", "spotify_accounts.email", "spotify_accounts.display_name"],
                    query.q.as_deref(),
                );
                rows.equals("spotify_accounts.user_id", query.user_id.clone());
                rows.equals("spotify_accounts.is_active", query.is_active);
            })
            .await
    }

    pub async fn all_keys(&self, query: &KeyQuery) -> sqlx::Result<Page<OwnedKey>> {
        KEYS.page(&self.database, Paging::new(query.page, query.limit), |rows| {
            rows.contains(&["user.email", "spotify_api_keys.name"], query.q.as_deref());
            rows.equals("spotify_api_keys.user_id", query.user_id.clone());
            rows.equals("spotify_api_keys.spotify_account_id", query.account_id);
        })
        .await
    }

    pub async fn all_widget_tokens(&self, query: &WidgetTokenQuery) -> sqlx::Result<Page<OwnedWidgetToken>> {
        WIDGET_TOKENS
            .page(&self.database, Paging::new(query.page, query.limit), |rows| {
                rows.contains(&["user.email", "spotify_widget_tokens.name"], query.q.as_deref());
                rows.equals("spotify_widget_tokens.user_id", query.user_id.clone());
                rows.equals("spotify_widget_tokens.spotify_account_id", query.account_id);
                rows.equals("spotify_widget_tokens.is_active", query.is_active);
            })
            .await
    }

    /// Deletes a key, whoever it belongs to.
    pub async fn delete_any_key(&self, id: i32) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM spotify_api_keys WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    /// Switches a widget on or off, whoever it belongs to.
    pub async fn activate_any_widget_token(&self, id: i32, is_active: bool) -> Result<()> {
        let changed = sqlx::query!(
            "UPDATE spotify_widget_tokens SET is_active = ?, updated_at = ? WHERE id = ?",
            is_active,
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::SpotifyWidgetTokenNotFound);
        }
        Ok(())
    }
}
