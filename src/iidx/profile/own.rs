use garde::Validate;
use serde::{Deserialize, Serialize};

use super::{ensure_profile, is_handle};
use crate::{
    error::{is_duplicate, retry_locked},
    extract::Reason,
    iidx::{
        Iidx,
        account::lock_account,
        error::{IidxError, Result},
        file::{Purpose, file_url, is_own_file, read_key},
    },
    javascript::text::deserialize_trimmed,
    time::Timestamp,
};

const MAX_NAME_LENGTH: usize = 40;
const MAX_BIO_LENGTH: usize = 300;

/// A profile as its owner edits it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MyProfile {
    user_id: String,
    handle: String,
    name: String,
    bio: String,
    avatar_key: Option<String>,
    avatar_url: Option<String>,
    is_public: bool,
}

/// Everything that people say about themselves. Nothing may be missing.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileInput {
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(length(chars, min = 1, max = MAX_NAME_LENGTH))]
    name: String,
    #[garde(custom(check_handle))]
    handle: String,
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(length(chars, max = MAX_BIO_LENGTH))]
    bio: String,
    #[garde(skip)]
    is_public: bool,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(custom(check_key)))]
    avatar_key: Option<String>,
}

fn check_handle(handle: &str, (): &()) -> garde::Result {
    if is_handle(handle) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

/// Whether the file belongs to a profile is only looked up later.
fn check_key(key: &str, (): &()) -> garde::Result {
    match read_key(key) {
        Some(_) => Ok(()),
        None => Err(Reason::InvalidFormat.into()),
    }
}

impl Iidx {
    pub async fn my_profile(&self, account_id: &str) -> Result<MyProfile> {
        ensure_profile(&mut *self.services.database.acquire().await?, account_id).await?;
        let row = sqlx::query!(
            r#"SELECT profile.handle, account.name, profile.bio, profile.avatar_key, profile.is_public AS "is_public: bool"
               FROM iidx_profile profile JOIN iidx_account account ON account.id = profile.account_id WHERE account.id = ?"#,
            account_id
        );
        let row = row.fetch_optional(&self.services.database).await?;
        let row = row.ok_or(IidxError::ProfileUnavailable(None))?;
        Ok(MyProfile {
            user_id: account_id.to_owned(),
            handle: row.handle,
            name: row.name,
            bio: row.bio,
            avatar_url: row.avatar_key.as_deref().map(file_url),
            avatar_key: row.avatar_key,
            is_public: row.is_public,
        })
    }

    /// Stores a profile, and deletes the picture that it had before if it has another one now.
    pub async fn save_profile(&self, account_id: &str, input: &ProfileInput) -> Result<MyProfile> {
        let saved = retry_locked(|| self.try_save_profile(account_id, input)).await;
        let previous = match saved {
            // The index decides about handles, also between two people who want the same at once.
            Err(error) if is_duplicate(&error) => return Err(IidxError::HandleTaken),
            outcome => outcome??,
        };
        if let Some(previous) = previous.filter(|previous| input.avatar_key.as_ref() != Some(previous)) {
            self.discard_file(account_id.to_owned(), previous).await;
        }
        self.my_profile(account_id).await
    }

    /// Returns the key of the picture that the profile had.
    async fn try_save_profile(&self, account_id: &str, input: &ProfileInput) -> sqlx::Result<Result<Option<String>>> {
        let mut transaction = self.services.database.begin().await?;
        if !lock_account(&mut transaction, account_id).await? {
            return Ok(Err(IidxError::AuthRequired));
        }
        ensure_profile(&mut transaction, account_id).await?;
        if let Some(key) = &input.avatar_key
            && !is_own_file(&mut transaction, account_id, key, Purpose::Avatar).await?
        {
            return Ok(Err(IidxError::InvalidAvatar));
        }
        let previous = sqlx::query_scalar!("SELECT avatar_key FROM iidx_profile WHERE account_id = ? FOR UPDATE", account_id);
        let Some(previous) = previous.fetch_optional(&mut *transaction).await? else {
            return Ok(Err(IidxError::ProfileUnavailable(None)));
        };
        let now = Timestamp::now();
        sqlx::query!(
            "UPDATE iidx_profile SET handle = ?, bio = ?, avatar_key = ?, is_public = ?, updated_at = ? WHERE account_id = ?",
            input.handle,
            input.bio,
            input.avatar_key,
            input.is_public,
            now,
            account_id
        )
        .execute(&mut *transaction)
        .await?;
        sqlx::query!(
            "UPDATE iidx_account SET name = ?, updated_at = ? WHERE id = ?",
            input.name,
            now,
            account_id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Ok(previous))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{extract::parse_json, golden, testing::assert_agreed};

    #[test]
    fn accepts_what_the_original_accepts() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/profile-input.json")) {
            let read = parse_json::<ProfileInput>(input.to_string().as_bytes()).ok();
            assert_eq!(output, json!(read.map(|read| (read.name, read.bio))), "{input}");
        }
    }

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("iidx.profileNameLength", MAX_NAME_LENGTH);
        assert_agreed("iidx.profileBioLength", MAX_BIO_LENGTH);
    }
}
