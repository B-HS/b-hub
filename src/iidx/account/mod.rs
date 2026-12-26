//! The accounts of the site. Everything that somebody stores here belongs to one, whichever way they sign in.

mod command;
mod delete;
pub mod input;
mod link;

use std::sync::Arc;

use sqlx::{MySql, MySqlConnection, MySqlPool, Transaction, error::DatabaseError};
use uuid::Uuid;

use super::{
    error::{IidxError, Result},
    limits::{Limit, Limits},
    profile::{default_handle, insert_profile},
};
use crate::{
    domain::Domain,
    error::{error_number, is_duplicate},
    extract::ForwardedFor,
    heavy::{self, Lane},
    password,
    site_session::AccountSession,
    time::Timestamp,
};

pub use command::manage_accounts;
pub use delete::{delete_files, release};
pub use link::LinkedAccount;

/// The indexes that keep accounts apart, as the database names them in an error.
const ONE_PER_USER: &str = "uq_iidx_account_user";
const ONE_PER_ADDRESS: &str = "uq_iidx_account_email";
/// The number of the error for rows that refer to something that is not there.
const MISSING_PARENT: u16 = 1452;

#[derive(Clone)]
pub struct Accounts {
    database: MySqlPool,
    limits: Arc<Limits>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub name: String,
    /// What somebody signs in with. Nobody has checked that it belongs to them, so nothing may depend on it.
    pub email: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// An account with the password that somebody just proved to know, or that it was created with. Checking takes a while, so whoever signs
/// them in has to [hold](Accounts::hold) that password first.
pub struct Verified {
    pub account: Account,
    /// The hash, as it was stored when the password was checked.
    password: String,
}

struct StoredAccount {
    account: Account,
    password: Option<String>,
    is_user_banned: bool,
}

/// What a new account begins with: an address and a password, or the user of the hub that it is linked to.
#[derive(Default)]
struct NewAccount<'a> {
    name: &'a str,
    email: Option<&'a str>,
    password: Option<&'a str>,
    user_id: Option<&'a str>,
}

impl Accounts {
    pub fn new(database: MySqlPool, limits: Arc<Limits>) -> Self {
        Self { database, limits }
    }

    /// Creates an account that somebody signs in to with an address, unless that is taken.
    pub async fn register(&self, input: &input::SignUp, client: &ForwardedFor) -> Result<Verified> {
        let email = input.email.to_ascii_lowercase();
        if self.find(&email).await?.is_some() {
            return Err(IidxError::UserAlreadyExistsUseAnotherEmail);
        }
        self.limits.count_client(Limit::NewAccount, client)?;
        let password = hash(input.password.clone()).await?;
        let new = NewAccount {
            name: &input.name,
            email: Some(&email),
            password: Some(&password),
            user_id: None,
        };
        let account = self.insert(&new).await?;
        Ok(Verified { account, password })
    }

    /// Creates an account for a user of the hub, who signs in to it from there alone.
    pub async fn create_for_user(&self, user_id: &str, name: &str) -> Result<Account> {
        let new = NewAccount {
            name,
            user_id: Some(user_id),
            ..NewAccount::default()
        };
        self.insert(&new).await
    }

    /// Creates an account together with its profile.
    async fn insert(&self, new: &NewAccount<'_>) -> Result<Account> {
        loop {
            match self.try_insert(new).await {
                Ok(account) => return Ok(account),
                Err(error) if is_taken(&error, ONE_PER_ADDRESS) => return Err(IidxError::UserAlreadyExistsUseAnotherEmail),
                Err(error) if is_taken(&error, ONE_PER_USER) => return Err(IidxError::AccountLinked),
                // The handle is made from the id. Another one leads to another handle.
                Err(error) if is_duplicate(&error) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    async fn try_insert(&self, new: &NewAccount<'_>) -> sqlx::Result<Account> {
        let now = Timestamp::now();
        let account = Account {
            id: Uuid::new_v4().to_string(),
            name: new.name.to_owned(),
            email: new.email.map(str::to_owned),
            created_at: now,
            updated_at: now,
        };
        let mut transaction = self.database.begin().await?;
        sqlx::query!(
            "INSERT INTO iidx_account (id, user_id, email, password, name, linked_at, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            account.id,
            new.user_id,
            new.email,
            new.password,
            new.name,
            new.user_id.map(|_| now),
            now,
            now
        )
        .execute(&mut *transaction)
        .await?;
        insert_profile(&mut transaction, &account.id, &default_handle(&account.id), now).await?;
        transaction.commit().await?;
        Ok(account)
    }

    /// Finds the account that an address and a password belong to. An unknown address takes as long as a wrong password.
    pub async fn sign_in(&self, email: &str, password: &str, client: &ForwardedFor) -> Result<Verified> {
        let email = email.to_ascii_lowercase();
        let stored = self.find(&email).await?;
        // Nobody has an address that is longer than what is stored, so the rest of it need not be remembered.
        let unknown = email.get(..input::MAX_STORED_LENGTH).unwrap_or(&email);
        let key = stored.as_ref().map_or(unknown, |stored| &stored.account.id);
        let attempt = self.limits.count_password(key, client)?;
        let password = password.to_owned();
        let expected = stored.as_ref().and_then(|stored| stored.password.clone());
        let checked = heavy::run(Domain::Iidx, Lane::Page, move || password::verify(&password, expected.as_deref())).await;
        // Only wrong passwords count, and nobody knows whether this one was if there was no time to look.
        if !matches!(checked, Ok(false)) {
            attempt.forget();
        }
        let is_correct = checked?;
        let Some(StoredAccount {
            account,
            password: Some(password),
            is_user_banned,
        }) = stored.filter(|_| is_correct)
        else {
            return Err(IidxError::InvalidEmailOrPassword);
        };
        if is_user_banned {
            return Err(IidxError::BannedUser);
        }
        Ok(Verified { account, password })
    }

    /// Keeps the password of an account as it is until the transaction ends, or refuses if it is no longer the one that was checked.
    /// Whoever replaces a password ends what was signed in after they have the account to themselves, so nothing slips through.
    pub async fn hold(&self, verified: &Verified) -> Result<Transaction<'static, MySql>> {
        let mut transaction = self.database.begin().await?;
        let password = sqlx::query_scalar!("SELECT password FROM iidx_account WHERE id = ? FOR SHARE", verified.account.id);
        let password = password.fetch_optional(&mut *transaction).await?.flatten();
        if password.as_ref() == Some(&verified.password) {
            Ok(transaction)
        } else {
            Err(IidxError::InvalidEmailOrPassword)
        }
    }

    /// Finds the account of somebody who signed in with its password. Nobody has it while the user of the hub that it is linked to is
    /// banned.
    pub async fn of_session(&self, session: &AccountSession) -> sqlx::Result<Option<Account>> {
        let account = sqlx::query_as!(
            Account,
            "SELECT account.id, account.name, account.email, account.created_at, account.updated_at
             FROM iidx_account account LEFT JOIN user ON user.id = account.user_id
             WHERE account.id = ? AND NOT (COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?))",
            session.account_id,
            Timestamp::now()
        );
        account.fetch_optional(&self.database).await
    }

    /// Finds the account that is linked to a user of the hub.
    pub async fn of_user(&self, user_id: &str) -> sqlx::Result<Option<Account>> {
        let account = sqlx::query_as!(
            Account,
            "SELECT account.id, account.name, account.email, account.created_at, account.updated_at
             FROM iidx_account account JOIN user ON user.id = account.user_id
             WHERE account.user_id = ? AND NOT (COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?))",
            user_id,
            Timestamp::now()
        );
        account.fetch_optional(&self.database).await
    }

    /// The database compares addresses byte by byte, so one that only looks alike finds nobody.
    async fn find(&self, email: &str) -> sqlx::Result<Option<StoredAccount>> {
        let row = sqlx::query!(
            r#"SELECT account.id, account.name, account.email, account.password, account.created_at, account.updated_at,
                      COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?) AS "is_user_banned!: bool"
               FROM iidx_account account LEFT JOIN user ON user.id = account.user_id WHERE account.email = ?"#,
            Timestamp::now(),
            email
        );
        Ok(row.fetch_optional(&self.database).await?.map(|row| StoredAccount {
            account: Account {
                id: row.id,
                name: row.name,
                email: row.email,
                created_at: row.created_at,
                updated_at: row.updated_at,
            },
            password: row.password,
            is_user_banned: row.is_user_banned,
        }))
    }
}

/// Keeps an account to one transaction until that ends, or tells that it is gone. Whatever is decided by what somebody has stored needs
/// this as its first statement, because two requests would otherwise decide by the same.
pub async fn lock_account(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<bool> {
    let account = sqlx::query_scalar!("SELECT id FROM iidx_account WHERE id = ? FOR UPDATE", account_id);
    Ok(account.fetch_optional(connection).await?.is_some())
}

/// Whether something was not stored because an account that it refers to has been deleted in the meantime.
pub fn is_gone(error: &sqlx::Error) -> bool {
    error_number(error) == Some(MISSING_PARENT)
}

/// Prepares a password for storage, which takes long and much memory on purpose. No connection to the database may be held meanwhile.
async fn hash(password: String) -> Result<String> {
    Ok(heavy::run(Domain::Iidx, Lane::Page, move || password::hash(&password)).await?)
}

/// Whether something was not stored because of what one of the indexes keeps apart.
fn is_taken(error: &sqlx::Error, index: &str) -> bool {
    is_duplicate(error)
        && error
            .as_database_error()
            .map(DatabaseError::message)
            .is_some_and(|message| message.contains(index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iidx::testing::IidxServer;

    #[tokio::test]
    async fn remembers_only_the_beginning_of_an_address_that_nobody_can_have() {
        let server = IidxServer::start("iidx_long_address").await;
        let client = ForwardedFor(Some("203.0.113.1".to_owned()));
        let accounts = &server.iidx().accounts;
        let beginning = "a".repeat(input::MAX_STORED_LENGTH);
        while accounts.limits.count_password(&beginning, &client).is_ok() {}
        for (address, expected) in [
            (format!("{beginning}@example.test"), "TOO_MANY_ATTEMPTS"),
            (format!("{beginning}{}@example.test", "b".repeat(9000)), "TOO_MANY_ATTEMPTS"),
            ("nobody@example.test".to_owned(), "INVALID_EMAIL_OR_PASSWORD"),
        ] {
            let refused = accounts.sign_in(&address, "wrong", &client).await.err().unwrap();
            assert_eq!(refused.code(), expected);
        }
        server.stop().await;
    }
}
