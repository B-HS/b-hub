//! How others see an account.

mod list;
mod own;
mod show;

use serde::Serialize;
use sqlx::{MySqlConnection, MySqlPool};

use super::{
    error::{IidxError, Result},
    file::file_url,
};
use crate::time::Timestamp;

pub use list::{ListedProfile, UserList};
pub use own::{MyProfile, ProfileInput};
pub use show::{Profile, ProfileRecords};

const DEFAULT_HANDLE_PREFIX: &str = "user_";
const DEFAULT_HANDLE_ID_LENGTH: usize = 12;
const MIN_HANDLE_LENGTH: usize = 3;
const MAX_HANDLE_LENGTH: usize = 20;

/// Who somebody is, as the browser extension wants to know it.
#[derive(Debug, Serialize)]
pub struct Identity {
    pub id: String,
    pub name: String,
    pub handle: String,
}

/// Somebody as they appear next to what they wrote, also when their profile is not public.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    handle: String,
    name: String,
    avatar_url: Option<String>,
    is_public: bool,
}

impl Person {
    pub fn new(handle: String, name: String, avatar_key: Option<&str>, is_public: bool) -> Self {
        Self {
            handle,
            name,
            avatar_url: avatar_key.map(file_url),
            is_public,
        }
    }
}

/// Whether something can be a handle.
pub fn is_handle(handle: &str) -> bool {
    (MIN_HANDLE_LENGTH..=MAX_HANDLE_LENGTH).contains(&handle.len())
        && handle.bytes().all(|letter| matches!(letter, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// The handle that an account has until its owner chooses another one.
pub fn default_handle(account_id: &str) -> String {
    let digits: String = account_id
        .chars()
        .filter(|&char| char != '-')
        .take(DEFAULT_HANDLE_ID_LENGTH)
        .collect();
    format!("{DEFAULT_HANDLE_PREFIX}{}", digits.to_ascii_lowercase())
}

pub async fn insert_profile(connection: &mut MySqlConnection, account_id: &str, handle: &str, now: Timestamp) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO iidx_profile (account_id, handle, created_at, updated_at) VALUES (?, ?, ?, ?)",
        account_id,
        handle,
        now,
        now
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Finds out who an account is. Accounts that were moved here can lack a profile, which they get now.
pub async fn identify(database: &MySqlPool, account_id: &str) -> Result<Identity> {
    if let Some(identity) = find_identity(database, account_id).await? {
        return Ok(identity);
    }
    ensure_profile(&mut *database.acquire().await?, account_id).await?;
    find_identity(database, account_id)
        .await?
        .ok_or(IidxError::ProfileUnavailable(None))
}

/// Gives an account a profile if it has none.
pub async fn ensure_profile(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<()> {
    let has_profile = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM iidx_profile WHERE account_id = ?) AS "has_profile!: bool""#,
        account_id
    );
    if has_profile.fetch_one(&mut *connection).await? {
        return Ok(());
    }
    let now = Timestamp::now();
    // The profile may be there by now. Somebody else may also have the handle, and then there is still none.
    sqlx::query!(
        "INSERT INTO iidx_profile (account_id, handle, created_at, updated_at) SELECT id, ?, ?, ? FROM iidx_account WHERE id = ?
         ON DUPLICATE KEY UPDATE handle = iidx_profile.handle",
        default_handle(account_id),
        now,
        now,
        account_id
    )
    .execute(connection)
    .await?;
    Ok(())
}

async fn find_identity(database: &MySqlPool, account_id: &str) -> sqlx::Result<Option<Identity>> {
    sqlx::query_as!(
        Identity,
        "SELECT iidx_account.id, iidx_account.name, iidx_profile.handle
         FROM iidx_account JOIN iidx_profile ON iidx_profile.account_id = iidx_account.id WHERE iidx_account.id = ?",
        account_id
    )
    .fetch_optional(database)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_can_be_a_handle() {
        for handle in ["abc", "a_1", "user_3f2b8c1e5a47", "___", "012", &"a".repeat(20)] {
            assert!(is_handle(handle), "{handle}");
        }
        for handle in [
            "",
            "ab",
            "Abc",
            "a-b",
            "a.b",
            "a b",
            "한글핸들",
            "abc/",
            "abc\n",
            " abc",
            &"a".repeat(21),
        ] {
            assert!(!is_handle(handle), "{handle}");
        }
    }

    #[test]
    fn makes_the_handle_from_the_id() {
        assert_eq!(default_handle("0A000000-0000-4000-8000-000000000001"), "user_0a0000000000");
    }
}
