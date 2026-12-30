use serde::Serialize;

use super::{Auth, AuthError, ProviderId, User};
use crate::{error::retry_locked, sql::begin_for_user, time::Timestamp};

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

    /// Finds the user who signs in with an identity at a provider, unless they are banned.
    pub async fn user_with_identity(&self, provider: ProviderId, account_id: &str) -> Result<Option<User>, AuthError> {
        let user = sqlx::query_as!(
            User,
            r#"
            SELECT user.id, user.name, user.email, user.email_verified AS "email_verified: bool", user.image, user.created_at,
                   user.updated_at, user.role, user.banned AS "banned: bool", user.ban_reason, user.ban_expires
            FROM account JOIN user ON user.id = account.user_id
            WHERE account.provider_id = ? AND account.account_id = ?
            "#,
            provider.as_str(),
            account_id
        )
        .fetch_optional(&self.pool)
        .await?;
        match user {
            Some(user) if user.banned == Some(true) && self.is_banned(&user.id).await? => Ok(None),
            user => Ok(user),
        }
    }

    /// What a provider knows a user by. Of several accounts there it is the one that was linked first.
    pub async fn identity_at(&self, provider: ProviderId, user_id: &str) -> Result<Option<String>, AuthError> {
        let id = sqlx::query_scalar!(
            "SELECT account_id FROM account WHERE provider_id = ? AND user_id = ? ORDER BY created_at, id LIMIT 1",
            provider.as_str(),
            user_id
        );
        Ok(id.fetch_optional(&self.pool).await?)
    }

    /// Unlinks an account, unless it is the only one left to sign in with.
    pub async fn unlink_account(&self, user_id: &str, id: &str) -> Result<(), AuthError> {
        retry_locked(|| self.try_to_unlink(user_id, id)).await?
    }

    /// Other requests to unlink an account of the same user wait until this one is done.
    async fn try_to_unlink(&self, user_id: &str, id: &str) -> sqlx::Result<Result<(), AuthError>> {
        let mut transaction = match begin_for_user(&self.pool, user_id).await {
            Err(sqlx::Error::RowNotFound) => return Ok(Err(AuthError::AccountNotFound)),
            begun => begun?,
        };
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
