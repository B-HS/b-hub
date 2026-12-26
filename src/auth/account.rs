use serde::Serialize;

use super::{Auth, AuthError, ProviderId};
use crate::{error::retry_locked, time::Timestamp};

/// An identity at a provider that signs in to a user of this server.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedAccount {
    id: String,
    provider_id: String,
    account_id: String,
    user_id: String,
    scopes: Vec<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl Auth {
    pub async fn linked_accounts(&self, user_id: &str) -> Result<Vec<LinkedAccount>, AuthError> {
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
    pub async fn unlink_account(&self, user_id: &str, id: &str) -> Result<(), AuthError> {
        retry_locked(|| self.try_to_unlink(user_id, id)).await?
    }

    /// Other requests to unlink an account of the same user wait until this one is done.
    async fn try_to_unlink(&self, user_id: &str, id: &str) -> sqlx::Result<Result<(), AuthError>> {
        let mut transaction = self.pool.begin().await?;
        sqlx::query!("SELECT id FROM user WHERE id = ? FOR UPDATE", user_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let accounts = sqlx::query!("SELECT id, provider_id FROM account WHERE user_id = ?", user_id)
            .fetch_all(&mut *transaction)
            .await?;
        if accounts.len() == 1 {
            return Ok(Err(AuthError::LastAccount));
        }
        let Some(unlinked) = accounts.iter().find(|account| account.id == id) else {
            return Ok(Err(AuthError::AccountNotFound));
        };
        let can_sign_in_with = |provider: &str| ProviderId::parse(provider).is_some();
        let is_replaceable = accounts
            .iter()
            .any(|account| account.id != id && can_sign_in_with(&account.provider_id));
        if can_sign_in_with(&unlinked.provider_id) && !is_replaceable {
            return Ok(Err(AuthError::LastAccount));
        }
        sqlx::query!("DELETE FROM account WHERE id = ?", id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(Ok(()))
    }
}
