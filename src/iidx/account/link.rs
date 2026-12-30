use serde::Serialize;
use sqlx::MySqlConnection;

use super::{Accounts, ONE_PER_USER, Verified, delete::delete_rows, hash};
use crate::{
    error::{is_duplicate_of, retry_locked},
    iidx::{
        error::{IidxError, Result},
        profile::identify,
    },
    site::Site,
    site_session::end_all_of_account,
    time::Timestamp,
};

/// An account as its owner sees it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedAccount {
    handle: String,
    email: Option<String>,
    /// Without one, the account can only be reached through the hub.
    has_password: bool,
    linked_at: Option<Timestamp>,
    /// Whether another account may take the place of this one.
    is_empty: bool,
}

/// Why somebody may have an account.
#[derive(Clone, Copy)]
pub enum Proof<'a> {
    /// They knew the password, which was stored as this.
    Password(&'a str),
    /// An administrator says so. Whoever knows the password may be somebody else, so it no longer works.
    Administrator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linking {
    Linked,
    /// The account is linked to somebody else than expected, or gone.
    OwnerDiffers,
    PasswordDiffers,
    /// The user has another account, and something is stored in it.
    HasAccount,
}

/// Whether nothing is lost with an account. The connection has to keep others from adding something if that matters.
pub async fn is_empty(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<bool> {
    let is_empty = sqlx::query_scalar!(
        r#"SELECT password IS NULL
               AND NOT EXISTS (SELECT 1 FROM iidx_record WHERE account_id = account.id)
               AND NOT EXISTS (SELECT 1 FROM iidx_record_history WHERE account_id = account.id)
               AND NOT EXISTS (SELECT 1 FROM iidx_import WHERE account_id = account.id)
               AND NOT EXISTS (SELECT 1 FROM iidx_post WHERE author_id = account.id)
               AND NOT EXISTS (SELECT 1 FROM iidx_comment WHERE author_id = account.id)
               AND NOT EXISTS (SELECT 1 FROM iidx_file WHERE owner_id = account.id)
               AND NOT EXISTS (SELECT 1 FROM iidx_follow WHERE follower_id = account.id OR followee_id = account.id)
               AND NOT EXISTS (SELECT 1 FROM iidx_block WHERE blocker_id = account.id OR blocked_id = account.id) AS "is_empty!: bool"
           FROM iidx_account account WHERE id = ?"#,
        account_id
    );
    Ok(is_empty.fetch_optional(connection).await?.unwrap_or_default())
}

impl Accounts {
    /// Describes an account to its owner.
    pub async fn describe(&self, account_id: &str) -> Result<Option<LinkedAccount>> {
        let row = sqlx::query!(
            r#"SELECT email, linked_at AS "linked_at: Timestamp", password IS NOT NULL AS "has_password!: bool" FROM iidx_account WHERE id = ?"#,
            account_id
        );
        let Some(row) = row.fetch_optional(&self.database).await? else {
            return Ok(None);
        };
        let handle = identify(&self.database, account_id).await?.handle;
        let mut connection = self.database.acquire().await?;
        Ok(Some(LinkedAccount {
            handle,
            email: row.email,
            has_password: row.has_password,
            linked_at: row.linked_at,
            is_empty: is_empty(&mut connection, account_id).await?,
        }))
    }

    /// Links an account to a user of the hub who knows its password. Nothing else proves that it is theirs, because nobody has checked
    /// the address. The first one to link an account keeps it.
    pub async fn link(&self, user_id: &str, verified: &Verified) -> Result<()> {
        match self
            .attach(&verified.account.id, None, user_id, Proof::Password(&verified.password))
            .await?
        {
            Linking::Linked => Ok(()),
            Linking::OwnerDiffers | Linking::HasAccount => Err(IidxError::AccountLinked),
            Linking::PasswordDiffers => Err(IidxError::InvalidEmailOrPassword),
        }
    }

    /// Gives an account to a user of the hub, if the one who has it now is the expected one. An account of the user in which nothing is
    /// stored makes way for it.
    pub async fn attach(&self, account_id: &str, owner: Option<&str>, user_id: &str, proof: Proof<'_>) -> sqlx::Result<Linking> {
        let attached = retry_locked(|| self.try_attach(account_id, owner, user_id, proof)).await;
        match attached {
            // Another request has just given the user an account.
            Err(error) if is_duplicate_of(&error, ONE_PER_USER) => Ok(Linking::HasAccount),
            outcome => outcome,
        }
    }

    async fn try_attach(&self, account_id: &str, owner: Option<&str>, user_id: &str, proof: Proof<'_>) -> sqlx::Result<Linking> {
        let current = sqlx::query_scalar!("SELECT id FROM iidx_account WHERE user_id = ?", user_id);
        let current = current.fetch_optional(&self.database).await?;
        let mut transaction = self.database.begin().await?;
        // Everybody who needs both locks them in the same order. What belongs to an account waits for this as well. Nothing may be read
        // before, because the transaction would go on seeing what was stored at that time.
        let locked = sqlx::query!(
            "SELECT id, user_id, password FROM iidx_account WHERE id IN (?, ?) ORDER BY id FOR UPDATE",
            account_id,
            current.as_deref().unwrap_or(account_id)
        );
        let locked = locked.fetch_all(&mut *transaction).await?;
        let Some(account) = locked.iter().find(|row| row.id == account_id && row.user_id.as_deref() == owner) else {
            return Ok(Linking::OwnerDiffers);
        };
        if let Proof::Password(password) = proof
            && account.password.as_deref() != Some(password)
        {
            return Ok(Linking::PasswordDiffers);
        }
        if let Some(previous) = locked.iter().find(|row| row.user_id.as_deref() == Some(user_id)) {
            if !is_empty(&mut transaction, &previous.id).await? {
                return Ok(Linking::HasAccount);
            }
            delete_rows(&mut transaction, &previous.id).await?;
        }
        let is_password_kept = matches!(proof, Proof::Password(_));
        let now = Timestamp::now();
        sqlx::query!(
            "UPDATE iidx_account SET user_id = ?, linked_at = ?, updated_at = ?, password = IF(?, password, NULL) WHERE id = ?",
            user_id,
            now,
            now,
            is_password_kept,
            account_id
        )
        .execute(&mut *transaction)
        .await?;
        if !is_password_kept {
            end_all_of_account(&mut transaction, Site::Iidx, account_id, None).await?;
        }
        transaction.commit().await?;
        Ok(Linking::Linked)
    }

    /// Leaves an account to its password alone.
    pub async fn unlink(&self, user_id: &str) -> Result<()> {
        let unlinked = sqlx::query!(
            "UPDATE iidx_account SET user_id = NULL, linked_at = NULL, updated_at = ? WHERE user_id = ? AND password IS NOT NULL",
            Timestamp::now(),
            user_id
        );
        if unlinked.execute(&self.database).await?.rows_affected() > 0 {
            return Ok(());
        }
        let is_linked = self.of_user(user_id).await?.is_some();
        Err(if is_linked {
            IidxError::PasswordRequired
        } else {
            IidxError::AccountRequired
        })
    }

    /// Gives the account of a user of the hub another password. Everybody who is signed in with the one before has to sign in again if
    /// they shall.
    pub async fn set_password(&self, user_id: &str, password: String, revoke_others: bool) -> Result<()> {
        let account = self.of_user(user_id).await?.ok_or(IidxError::AccountRequired)?;
        if account.email.is_none() {
            return Err(IidxError::EmailRequired);
        }
        let password = hash(password).await?;
        let is_changed = retry_locked(async || {
            let mut transaction = self.database.begin().await?;
            let changed = sqlx::query!(
                "UPDATE iidx_account SET password = ?, updated_at = ? WHERE id = ? AND user_id = ?",
                password,
                Timestamp::now(),
                account.id,
                user_id
            );
            let is_changed = changed.execute(&mut *transaction).await?.rows_affected() > 0;
            if is_changed && revoke_others {
                end_all_of_account(&mut transaction, Site::Iidx, &account.id, None).await?;
            }
            transaction.commit().await?;
            Ok(is_changed)
        })
        .await?;
        // Somebody has unlinked the account in the meantime.
        if is_changed { Ok(()) } else { Err(IidxError::AccountRequired) }
    }
}
