use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{Auth, AuthError, session::serialize_millis};

/// An identity at a provider that signs in to a user of this server.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LinkedAccount {
    id: String,
    provider_id: String,
    account_id: String,
    user_id: String,
    scopes: Vec<String>,
    #[serde(serialize_with = "serialize_millis")]
    created_at: DateTime<Utc>,
    #[serde(serialize_with = "serialize_millis")]
    updated_at: DateTime<Utc>,
}

impl Auth {
    pub(crate) async fn linked_accounts(&self, user_id: &str) -> Result<Vec<LinkedAccount>, AuthError> {
        let rows = sqlx::query!(
            "SELECT id, provider_id, account_id, user_id, scope, created_at, updated_at FROM account WHERE user_id = ? ORDER BY id",
            user_id
        )
        .fetch_all(&self.pool)
        .await?;
        let accounts = rows.into_iter().map(|row| LinkedAccount {
            id: row.id,
            provider_id: row.provider_id,
            account_id: row.account_id,
            user_id: row.user_id,
            scopes: row.scope.map_or(Vec::new(), |scope| scope.split(',').map(str::to_owned).collect()),
            created_at: row.created_at,
            updated_at: row.updated_at,
        });
        Ok(accounts.collect())
    }

    /// Unlinks an account, unless it is the only one left to sign in with.
    pub(crate) async fn unlink_account(&self, user_id: &str, id: &str) -> Result<(), AuthError> {
        let accounts = self.linked_accounts(user_id).await?;
        if accounts.len() == 1 {
            return Err(AuthError::LastAccount);
        }
        if !accounts.iter().any(|account| account.id == id) {
            return Err(AuthError::AccountNotFound);
        }
        sqlx::query!("DELETE FROM account WHERE id = ?", id).execute(&self.pool).await?;
        Ok(())
    }
}
