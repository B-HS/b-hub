//! The accounts that players sign in to the game with. They stay as they are whatever happens to the user of the hub that they are
//! linked to.

mod command;
pub mod input;
mod link;
mod token;

use std::sync::Arc;

use sqlx::{MySql, MySqlConnection, MySqlPool, Transaction, error::DatabaseError};

use super::{
    error::{Code, Result},
    limits::Limits,
};
use crate::{
    domain::Domain,
    error::is_duplicate,
    extract::ForwardedFor,
    heavy::{self, Lane},
    password,
    site::Site,
    site_session::{AccountSession, end_all_of_account},
    time::Timestamp,
    token::generate_short,
};

pub use command::change_account_link;
pub use link::LinkedAccount;
pub use token::{IssuedToken, bearer_token};

/// The index that keeps a user from having two accounts, as the database names it in an error.
const ONE_PER_USER: &str = "rbms_account_user_id_unique";

#[derive(Clone)]
pub struct Accounts {
    database: MySqlPool,
    limits: Arc<Limits>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    /// What others see, and what addresses contain.
    pub login_id: String,
    pub name: String,
    pub rank: String,
}

struct StoredAccount {
    account: Account,
    password: Option<String>,
    is_user_banned: bool,
}

/// An account with the password that somebody just proved to know, or that it was created with. Checking takes a while, so whoever signs
/// them in has to [hold](Accounts::hold) that password first.
pub struct Verified {
    pub account: Account,
    /// The hash, as it was stored when the password was checked.
    password: String,
}

/// Who asks for a password to be checked or prepared.
#[derive(Clone, Copy)]
pub enum Caller<'a> {
    Game,
    /// The pages take their turns one by one, so that somebody who signs in from the game never waits for more than one of them. Wrong
    /// passwords are counted by the address of the visitor.
    Page(&'a ForwardedFor),
}

pub struct NewAccount<'a> {
    pub login_id: &'a str,
    pub password: &'a str,
    /// The name is the same as the id without one.
    pub name: Option<&'a str>,
    /// Nobody has checked that it belongs to the player, so nothing may depend on it.
    pub email: Option<&'a str>,
    /// The user of the hub that the account is linked to from the beginning.
    pub user_id: Option<&'a str>,
}

impl Accounts {
    pub fn new(database: MySqlPool, limits: Arc<Limits>) -> Self {
        Self { database, limits }
    }

    /// Creates an account, unless the id or the address is taken.
    pub async fn register(&self, new: NewAccount<'_>, caller: Caller<'_>) -> Result<Verified> {
        let email = new.email.map(str::to_lowercase);
        let is_taken = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM rbms_account WHERE login_id = ? OR email = ?) AS "is_taken!: bool""#,
            new.login_id,
            email
        );
        if is_taken.fetch_one(&self.database).await? {
            return Err(Code::IrAccountExists.into());
        }
        let password = new.password.to_owned();
        let password = self.work_on_password(caller, move || password::hash(&password)).await?;
        let account = Account {
            id: generate_short(),
            login_id: new.login_id.to_owned(),
            name: new.name.unwrap_or(new.login_id).to_owned(),
            rank: String::new(),
        };
        let linked_at = new.user_id.map(|_| Timestamp::now());
        let inserted = sqlx::query!(
            "INSERT INTO rbms_account (id, user_id, login_id, password, name, email, linked_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            account.id,
            new.user_id,
            account.login_id,
            password,
            account.name,
            email,
            linked_at
        );
        match inserted.execute(&self.database).await {
            Ok(_) => Ok(Verified { account, password }),
            Err(error) if has_account_already(&error) => Err(Code::GameAccountLinked.into()),
            Err(error) if is_duplicate(&error) => Err(Code::IrAccountExists.into()),
            Err(error) => Err(error.into()),
        }
    }

    /// Finds the account that an id and a password belong to. An unknown id takes as long as a wrong password.
    pub async fn sign_in(&self, login_id: &str, password: &str, caller: Caller<'_>) -> Result<Verified> {
        let stored = self.find(login_id).await?;
        let attempt = match caller {
            Caller::Page(client) if input::is_login_id(login_id) => {
                let lowercase = login_id.to_ascii_lowercase();
                let key = stored.as_ref().map_or(lowercase.as_str(), |stored| &stored.account.id);
                Some(self.limits.count_password(key, client)?)
            }
            _ => None,
        };
        let password = password.to_owned();
        let expected = stored.as_ref().and_then(|stored| stored.password.clone());
        let checked = self
            .work_on_password(caller, move || password::verify(&password, expected.as_deref()))
            .await;
        // Only wrong passwords count, and nobody knows whether this one was if there was no time to look.
        if let Some(attempt) = attempt
            && !matches!(checked, Ok(false))
        {
            attempt.forget();
        }
        let is_correct = checked?;
        let Some(StoredAccount {
            account,
            password: Some(password),
            is_user_banned,
        }) = stored.filter(|_| is_correct)
        else {
            return Err(Code::Unauthorized.into());
        };
        // Whatever happens to the user of the hub, the game stays signed in.
        if is_user_banned && matches!(caller, Caller::Page(_)) {
            return Err(Code::Forbidden.into());
        }
        Ok(Verified { account, password })
    }

    /// Keeps the password of an account as it is until the transaction ends, or refuses if it is no longer the one that was checked.
    /// Whoever replaces a password ends what was signed in after they have the account to themselves, so nothing slips through.
    pub async fn hold(&self, verified: &Verified) -> Result<Transaction<'static, MySql>> {
        let mut transaction = self.database.begin().await?;
        let password = sqlx::query_scalar!("SELECT password FROM rbms_account WHERE id = ? FOR SHARE", verified.account.id);
        let password = password.fetch_optional(&mut *transaction).await?.flatten();
        if password.as_ref() == Some(&verified.password) {
            Ok(transaction)
        } else {
            Err(Code::Unauthorized.into())
        }
    }

    /// Finds the account of somebody who signed in to the pages with its password. Nobody has it while the user of the hub that it is
    /// linked to is banned.
    pub async fn of_session(&self, session: &AccountSession) -> sqlx::Result<Option<Account>> {
        let account = sqlx::query_as!(
            Account,
            "SELECT account.id, account.login_id, account.name, account.`rank`
             FROM rbms_account account LEFT JOIN user ON user.id = account.user_id
             WHERE account.id = ? AND NOT (COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?))",
            session.account_id,
            Timestamp::now()
        );
        account.fetch_optional(&self.database).await
    }

    /// The database takes many letters for the same one, so whatever is no id has to be turned away before.
    async fn find(&self, login_id: &str) -> Result<Option<StoredAccount>> {
        if !input::is_login_id(login_id) {
            return Ok(None);
        }
        let row = sqlx::query!(
            r#"SELECT account.id, account.login_id, account.name, account.`rank`, account.password,
                      COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?) AS "is_user_banned!: bool"
               FROM rbms_account account LEFT JOIN user ON user.id = account.user_id WHERE account.login_id = ?"#,
            Timestamp::now(),
            login_id
        );
        Ok(row.fetch_optional(&self.database).await?.map(|row| StoredAccount {
            account: Account {
                id: row.id,
                login_id: row.login_id,
                name: row.name,
                rank: row.rank,
            },
            password: row.password,
            is_user_banned: row.is_user_banned,
        }))
    }

    /// Runs what takes long and much memory on purpose. No connection to the database may be held meanwhile.
    #[allow(clippy::unused_self, reason = "everything about accounts is found at the same place")]
    async fn work_on_password<T: Send + 'static>(&self, caller: Caller<'_>, work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        let lane = match caller {
            Caller::Game => Lane::Password,
            Caller::Page(_) => Lane::Page,
        };
        Ok(heavy::run(Domain::Rbms, lane, work).await?)
    }
}

/// Ends the sessions of everybody who signed in to the pages with the password of an account.
pub async fn end_sessions(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<()> {
    end_all_of_account(connection, Site::Rbms, account_id, None).await
}

/// Whether a user of the hub was about to get a second account.
fn has_account_already(error: &sqlx::Error) -> bool {
    is_duplicate(error)
        && error
            .as_database_error()
            .map(DatabaseError::message)
            .is_some_and(|message| message.contains(ONE_PER_USER))
}
