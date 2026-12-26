//! What happens to the rows and files of somebody who leaves.

use sqlx::{MySqlConnection, MySqlPool};

use crate::{
    iidx::file::file_url,
    site::Site,
    site_session::end_all_of_account,
    storage::{Storage, StorageError},
    time::Timestamp,
};

/// What became of files whose rows are gone.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DeletedFiles {
    pub deleted: usize,
    /// Those that a post of somebody else still shows.
    pub kept: Vec<String>,
    pub failed: Vec<String>,
}

/// Deletes an account and everything that belongs to it. Returns the keys of its files, which are still stored. The caller has locked the
/// account, so nothing is added meanwhile.
pub async fn delete_rows(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<Vec<String>> {
    // The comments go with the account, but the posts of others would still count them.
    sqlx::query!(
        "UPDATE iidx_post SET comment_count =
             (SELECT COUNT(*) FROM iidx_comment WHERE iidx_comment.post_id = iidx_post.id AND iidx_comment.author_id <> ?)
         WHERE author_id <> ? AND id IN (SELECT post_id FROM iidx_comment WHERE author_id = ?)",
        account_id,
        account_id,
        account_id
    )
    .execute(&mut *connection)
    .await?;
    let keys = sqlx::query_scalar!("SELECT `key` FROM iidx_file WHERE owner_id = ? ORDER BY `key`", account_id)
        .fetch_all(&mut *connection)
        .await?;
    end_all_of_account(&mut *connection, Site::Iidx, account_id, None).await?;
    sqlx::query!("DELETE FROM iidx_account WHERE id = ?", account_id)
        .execute(connection)
        .await?;
    Ok(keys)
}

/// Prepares the account of a user of the hub for that user being deleted. With a password it stays, and without one nobody could sign in
/// to it anymore. Returns the keys of files that are to be deleted after the transaction.
pub async fn release(connection: &mut MySqlConnection, user_id: &str) -> sqlx::Result<Vec<String>> {
    let account = sqlx::query!(
        r#"SELECT account.id, account.password IS NOT NULL AS "has_password!: bool",
                  COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?) AS "is_banned!: bool"
           FROM iidx_account account JOIN user ON user.id = account.user_id WHERE account.user_id = ? FOR UPDATE"#,
        Timestamp::now(),
        user_id
    );
    let Some(account) = account.fetch_optional(&mut *connection).await? else {
        return Ok(Vec::new());
    };
    if !account.has_password {
        return delete_rows(connection, &account.id).await;
    }
    // Without the user nothing says anymore that the account is banned, so the password must not work again.
    sqlx::query!(
        "UPDATE iidx_account SET user_id = NULL, linked_at = NULL, password = IF(?, NULL, password), updated_at = ? WHERE id = ?",
        account.is_banned,
        Timestamp::now(),
        account.id
    )
    .execute(&mut *connection)
    .await?;
    end_all_of_account(connection, Site::Iidx, &account.id, None).await?;
    Ok(Vec::new())
}

/// Whether a post of somebody else shows a file.
pub async fn is_shown_by_others(database: &MySqlPool, account_id: &str, key: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM iidx_post WHERE author_id <> ? AND INSTR(content, ?) > 0) AS "is_shown!: bool""#,
        account_id,
        file_url(key)
    )
    .fetch_one(database)
    .await
}

/// Deletes the files of an account that is gone, except for those that remaining posts show.
pub async fn delete_files(database: &MySqlPool, storage: &Storage, account_id: &str, keys: Vec<String>) -> DeletedFiles {
    let mut files = DeletedFiles::default();
    for key in keys {
        match delete_file(database, storage, account_id, &key).await {
            Ok(true) => files.deleted += 1,
            Ok(false) => files.kept.push(key),
            Err(error) => {
                tracing::warn!(%error, key, "a file without a record could not be deleted");
                files.failed.push(key);
            }
        }
    }
    files
}

#[derive(Debug, thiserror::Error)]
enum FileError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Storage(#[from] StorageError),
}

async fn delete_file(database: &MySqlPool, storage: &Storage, account_id: &str, key: &str) -> Result<bool, FileError> {
    if is_shown_by_others(database, account_id, key).await? {
        return Ok(false);
    }
    storage.delete(key).await?;
    Ok(true)
}
