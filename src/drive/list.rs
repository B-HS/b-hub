//! The list of everything in object storage that belongs to a user, whichever application it is for.
//!
//! What only an application knows about a file, such as the size of a picture, stays in its own table, which names the same key.

use sqlx::MySqlExecutor;
use uuid::Uuid;

use super::status::Purpose;
use crate::time::Timestamp;

/// A file that was just stored.
pub struct ListedFile<'a> {
    pub user_id: &'a str,
    pub purpose: Purpose,
    pub key: &'a str,
    pub name: &'a str,
    pub mime_type: &'a str,
    pub size_bytes: i64,
    /// Whether everybody can open it. The address of others is only given to those who may, and only works for a while.
    pub is_public: bool,
}

/// Writes down a file. One that was announced before counts as stored from now on.
pub async fn add_to_list(executor: impl MySqlExecutor<'_>, file: ListedFile<'_>) -> sqlx::Result<()> {
    let now = Timestamp::now();
    sqlx::query!(
        "INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, upload_status, storage_tiers, purpose,
                                   is_public, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, 'ready', 'L1', ?, ?, ?, ?) AS new
         ON DUPLICATE KEY UPDATE original_name = new.original_name, mime_type = new.mime_type, size_bytes = new.size_bytes,
                                 upload_status = 'ready', upload_token = NULL, storage_tiers = 'L1', updated_at = new.updated_at",
        file.user_id,
        file.key,
        file.name,
        file.mime_type,
        file.size_bytes,
        // The same file may be there more than once, unlike in the drive.
        format!("{}_{}", file.purpose.name(), Uuid::new_v4()),
        file.purpose,
        file.is_public,
        now,
        now
    )
    .execute(executor)
    .await
    .map(drop)
}

/// Forgets a file that is gone from object storage.
pub async fn take_off_list(executor: impl MySqlExecutor<'_>, purpose: Purpose, key: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM cloud_assets WHERE s3_key = ? AND purpose = ?", key, purpose)
        .execute(executor)
        .await
        .map(drop)
}
