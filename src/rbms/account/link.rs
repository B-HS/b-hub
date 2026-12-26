use serde::Serialize;
use sqlx::MySqlConnection;

use super::{Account, Accounts, Caller, Verified, end_sessions, has_account_already};
use crate::{
    error::retry_locked,
    extract::ForwardedFor,
    password,
    rbms::error::{Code, Result},
    time::Timestamp,
};

/// The game account of a user of the hub, as that user sees it.
#[derive(Debug, Serialize)]
pub struct LinkedAccount {
    pub id: String,
    pub name: String,
    pub linked_at: Option<i64>,
    /// Without one, the game cannot sign in to the account.
    pub has_password: bool,
}

impl Accounts {
    /// Finds the account that a user of the hub plays with.
    pub async fn of_user(&self, user_id: &str) -> sqlx::Result<Option<Account>> {
        let account = sqlx::query_as!(
            Account,
            "SELECT id, login_id, name, `rank` FROM rbms_account WHERE user_id = ?",
            user_id
        );
        account.fetch_optional(&self.database).await
    }

    /// Describes an account to its owner.
    pub async fn describe(&self, account_id: &str) -> Result<Option<LinkedAccount>> {
        let row = sqlx::query!(
            r#"SELECT login_id, name, linked_at AS "linked_at: Timestamp", password IS NOT NULL AS "has_password!: bool"
               FROM rbms_account WHERE id = ?"#,
            account_id
        );
        Ok(row.fetch_optional(&self.database).await?.map(|row| LinkedAccount {
            id: row.login_id,
            name: row.name,
            linked_at: row.linked_at.map(Timestamp::millis),
            has_password: row.has_password,
        }))
    }

    /// The address that somebody registered with, which nobody has checked.
    pub async fn email(&self, account_id: &str) -> sqlx::Result<Option<String>> {
        let email = sqlx::query_scalar!("SELECT email FROM rbms_account WHERE id = ?", account_id);
        Ok(email.fetch_optional(&self.database).await?.flatten())
    }

    /// Links an account to a user of the hub who knows its password. Nothing else proves that it is theirs: tokens lie in files, and
    /// nobody has checked the address. The first one to link an account keeps it.
    pub async fn link(&self, user_id: &str, verified: &Verified) -> Result<()> {
        let Verified { account, password } = verified;
        let now = Timestamp::now();
        let linked = sqlx::query!(
            "UPDATE rbms_account SET user_id = ?, linked_at = ?, updated_at = ? WHERE id = ? AND user_id IS NULL AND password = ?",
            user_id,
            now,
            now,
            account.id,
            password
        );
        match linked.execute(&self.database).await {
            Ok(done) if done.rows_affected() > 0 => Ok(()),
            Ok(_) if self.is_linked(&account.id).await? => Err(Code::GameAccountLinked.into()),
            // Somebody has replaced the password in the meantime.
            Ok(_) => Err(Code::Unauthorized.into()),
            Err(error) if has_account_already(&error) => Err(Code::GameAccountLinked.into()),
            Err(error) => Err(error.into()),
        }
    }

    async fn is_linked(&self, account_id: &str) -> sqlx::Result<bool> {
        let is_linked = sqlx::query_scalar!(
            r#"SELECT user_id IS NOT NULL AS "is_linked!: bool" FROM rbms_account WHERE id = ?"#,
            account_id
        );
        Ok(is_linked.fetch_optional(&self.database).await?.unwrap_or_default())
    }

    /// Leaves an account to the game alone. Without a password nobody could sign in to it anymore.
    pub async fn unlink(&self, user_id: &str) -> Result<()> {
        let unlinked = sqlx::query!(
            "UPDATE rbms_account SET user_id = NULL, linked_at = NULL, updated_at = ? WHERE user_id = ? AND password IS NOT NULL",
            Timestamp::now(),
            user_id
        );
        if unlinked.execute(&self.database).await?.rows_affected() > 0 {
            return Ok(());
        }
        let is_linked = self.of_user(user_id).await?.is_some();
        let refusal = if is_linked {
            Code::GamePasswordRequired
        } else {
            Code::GameAccountRequired
        };
        Err(refusal.into())
    }

    /// Gives the account of a user of the hub another password. Everybody who is signed in to it has to sign in again if they shall.
    pub async fn set_password(&self, user_id: &str, password: &str, revoke_others: bool, client: &ForwardedFor) -> Result<()> {
        let account = self.of_user(user_id).await?.ok_or(Code::GameAccountRequired)?;
        let password = password.to_owned();
        let password = self
            .work_on_password(Caller::Page(client), move || password::hash(&password))
            .await?;
        let is_changed = retry_locked(async || {
            let mut transaction = self.database.begin().await?;
            let changed = sqlx::query!(
                "UPDATE rbms_account SET password = ?, updated_at = ? WHERE id = ? AND user_id = ?",
                password,
                Timestamp::now(),
                account.id,
                user_id
            );
            let is_changed = changed.execute(&mut *transaction).await?.rows_affected() > 0;
            if is_changed && revoke_others {
                sign_out_everywhere(&mut transaction, &account.id).await?;
            }
            transaction.commit().await?;
            Ok(is_changed)
        })
        .await?;
        // Somebody has unlinked the account in the meantime.
        if is_changed {
            Ok(())
        } else {
            Err(Code::GameAccountRequired.into())
        }
    }
}

/// Ends the sessions of the pages and revokes the tokens of the game that somebody got with the password. The transaction has to change
/// the account before that, so that [`Accounts::hold`] waits for it.
pub async fn sign_out_everywhere(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE rbms_api_token SET revoked = TRUE WHERE account_id = ? AND revoked = FALSE",
        account_id
    )
    .execute(&mut *connection)
    .await?;
    end_sessions(connection, account_id).await
}
