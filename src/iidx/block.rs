//! Whose posts and comments somebody does not want to see.

use serde::Serialize;

use super::{
    Iidx,
    account::lock_account,
    error::{IidxError, Result},
    file::file_url,
    profile::is_handle,
};
use crate::{
    error::{is_missing_parent, retry_locked},
    time::Timestamp,
};

#[derive(Debug, Serialize)]
pub struct BlockList {
    users: Vec<BlockedUser>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BlockedUser {
    handle: String,
    name: String,
    avatar_url: Option<String>,
}

impl Iidx {
    /// Lists whom somebody blocked, the last one first.
    pub async fn blocks(&self, account_id: &str) -> Result<BlockList> {
        let rows = sqlx::query!(
            "SELECT profile.handle, account.name, profile.avatar_key
             FROM iidx_block block JOIN iidx_account account ON account.id = block.blocked_id
             JOIN iidx_profile profile ON profile.account_id = block.blocked_id
             WHERE block.blocker_id = ? ORDER BY block.created_at DESC, profile.handle DESC",
            account_id
        );
        let rows = rows.fetch_all(&self.services.database).await?;
        let users = rows.into_iter().map(|row| BlockedUser {
            handle: row.handle,
            name: row.name,
            avatar_url: row.avatar_key.as_deref().map(file_url),
        });
        Ok(BlockList { users: users.collect() })
    }

    /// Blocks somebody or stops doing so, also when their profile is not public. Doing it twice is the same as once.
    pub async fn set_block(&self, account_id: &str, handle: &str, is_blocked: bool) -> Result<BlockList> {
        if !is_handle(handle) {
            return Err(IidxError::InvalidHandle);
        }
        let blocked_id = sqlx::query_scalar!("SELECT account_id FROM iidx_profile WHERE handle = ?", handle);
        let blocked_id = blocked_id.fetch_optional(&self.services.database).await?;
        let blocked_id = blocked_id.ok_or(IidxError::UserNotFound)?;
        if blocked_id == account_id {
            return Err(IidxError::CannotBlockSelf);
        }
        if is_blocked {
            retry_locked(|| self.try_block(account_id, &blocked_id)).await??;
        } else {
            sqlx::query!(
                "DELETE FROM iidx_block WHERE blocker_id = ? AND blocked_id = ?",
                account_id,
                blocked_id
            )
            .execute(&self.services.database)
            .await?;
        }
        self.blocks(account_id).await
    }

    async fn try_block(&self, blocker_id: &str, blocked_id: &str) -> sqlx::Result<Result<()>> {
        let mut transaction = self.services.database.begin().await?;
        if !lock_account(&mut transaction, blocker_id).await? {
            return Ok(Err(IidxError::AuthRequired));
        }
        let blocked = sqlx::query!(
            "INSERT INTO iidx_block (blocker_id, blocked_id, created_at) VALUES (?, ?, ?)
             ON DUPLICATE KEY UPDATE created_at = iidx_block.created_at",
            blocker_id,
            blocked_id,
            Timestamp::now()
        );
        match blocked.execute(&mut *transaction).await {
            Err(error) if is_missing_parent(&error) => return Ok(Err(IidxError::UserNotFound)),
            outcome => outcome?,
        };
        transaction.commit().await?;
        Ok(Ok(()))
    }
}
