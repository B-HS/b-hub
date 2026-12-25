use serde::Serialize;
use sqlx::{MySqlConnection, QueryBuilder};

use super::{
    Mail, draft,
    mailbox::{Access, Mailbox, MailboxError},
    remote::{FolderCounts, RemoteFolder},
    text,
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

const MAX_REMOTE_ID_CHARS: usize = 255;
const MAX_NAME_CHARS: usize = 255;
/// Folders that only exist here, such as the one for drafts.
const LOCAL_PREFIX: &str = "__local_";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: i32,
    pub account_id: i32,
    pub remote_folder_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub parent_id: Option<i32>,
    pub message_count: i32,
    pub unread_count: i32,
    pub uid_validity: Option<i32>,
    pub sync_cursor: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Folder {
    pub fn account_id(&self) -> i32 {
        self.account_id
    }

    #[cfg(test)]
    pub fn known(id: i32, remote_folder_id: &str, kind: &str) -> Self {
        Self {
            id,
            account_id: 1,
            remote_folder_id: remote_folder_id.to_owned(),
            name: remote_folder_id.to_owned(),
            kind: kind.to_owned(),
            parent_id: None,
            message_count: 0,
            unread_count: 0,
            uid_validity: None,
            sync_cursor: None,
            created_at: Timestamp::now(),
            updated_at: Timestamp::now(),
        }
    }
}

pub fn is_local(remote_folder_id: &str) -> bool {
    remote_folder_id.starts_with(LOCAL_PREFIX)
}

/// The part of a remote identifier that is stored.
pub fn stored_id(remote_folder_id: &str) -> String {
    text::truncated(remote_folder_id, MAX_REMOTE_ID_CHARS)
}

impl Mail {
    pub async fn folders(&self, account_id: i32, user_id: &str) -> Result<Vec<Folder>> {
        let folders = self.folders_of(account_id, Some(user_id)).await?;
        if folders.is_empty() {
            self.require_account(account_id, user_id).await?;
        }
        Ok(folders)
    }

    pub(super) async fn folders_of(&self, account_id: i32, user_id: Option<&str>) -> sqlx::Result<Vec<Folder>> {
        sqlx::query_as!(
            Folder,
            "
            SELECT folder.id, folder.account_id, folder.remote_folder_id, folder.name, folder.type AS kind, folder.parent_id,
                   folder.message_count, folder.unread_count, folder.uid_validity, folder.sync_cursor, folder.created_at,
                   folder.updated_at
            FROM mail_folders folder
            JOIN mail_accounts account ON account.id = folder.account_id
            WHERE folder.account_id = ? AND account.user_id = COALESCE(?, account.user_id)
            ORDER BY folder.remote_folder_id
            ",
            account_id,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    /// Makes sure that a folder belongs to an account.
    pub(super) async fn require_folder(&self, id: i32, account_id: i32) -> Result<()> {
        sqlx::query_scalar!("SELECT id FROM mail_folders WHERE id = ? AND account_id = ?", id, account_id)
            .fetch_optional(&self.database)
            .await?
            .map(drop)
            .ok_or(AppError::MailFolderNotFound)
    }

    /// Stores the folders of a mailbox, and returns those that can be synchronized.
    pub(super) async fn refresh_folders(
        &self,
        account_id: i32,
        access: &Access,
        mailbox: &mut Mailbox<'_>,
        known: &[Folder],
        counts_new: bool,
    ) -> Result<Vec<Folder>, MailboxError> {
        let remote = mailbox.folders().await?;
        let is_known = |id: &str| known.iter().any(|folder| folder.remote_folder_id == id);
        let new: Vec<_> = remote
            .iter()
            .filter(|folder| !is_known(&stored_id(&folder.id)))
            .map(|folder| folder.id.as_str())
            .collect();
        let counts = if counts_new { mailbox.counts(&new).await? } else { Vec::new() };
        let count_of = |folder: &RemoteFolder| {
            let position = new.iter().position(|id| *id == folder.id);
            position.and_then(|position| counts.get(position).copied()).unwrap_or_default()
        };
        if !remote.is_empty() {
            let mut query = QueryBuilder::new(
                "INSERT INTO mail_folders (account_id, remote_folder_id, name, type, message_count, unread_count, updated_at) ",
            );
            let now = Timestamp::now();
            query.push_values(&remote, |mut row, folder| {
                let FolderCounts { messages, unread } = count_of(folder);
                let kind: &str = folder.kind.into();
                row.push_bind(account_id)
                    .push_bind(stored_id(&folder.id))
                    .push_bind(text::truncated(&folder.name, MAX_NAME_CHARS))
                    .push_bind(kind)
                    .push_bind(messages)
                    .push_bind(unread)
                    .push_bind(now);
            });
            query.push(" AS new ON DUPLICATE KEY UPDATE name = new.name, type = new.type, updated_at = new.updated_at");
            let mut transaction = self.begin_storing(account_id, access).await?;
            query.build().execute(&mut *transaction).await?;
            transaction.commit().await?;
        }
        let mut folders = self.folders_of(account_id, None).await?;
        folders.retain(|folder| {
            !is_local(&folder.remote_folder_id) && remote.iter().any(|remote| stored_id(&remote.id) == folder.remote_folder_id)
        });
        Ok(folders)
    }
}

/// Forgets everything that came from a mailbox, because its account gets another one. Drafts that are only here stay.
/// Returns the copies of attachments that nothing refers to any more.
pub async fn forget_mailbox(connection: &mut MySqlConnection, account_id: i32) -> sqlx::Result<Vec<String>> {
    let copies = sqlx::query_scalar!(
        r#"
        SELECT attachment.r2_key AS "r2_key!"
        FROM mail_attachments attachment
        JOIN mail_messages message ON message.id = attachment.message_id
        WHERE message.account_id = ? AND message.remote_message_id NOT LIKE ? AND attachment.r2_key IS NOT NULL
        "#,
        account_id,
        draft::LOCAL_ID_PATTERN
    )
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query!(
        "DELETE FROM mail_messages WHERE account_id = ? AND remote_message_id NOT LIKE ?",
        account_id,
        draft::LOCAL_ID_PATTERN
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query!(
        "DELETE FROM mail_folders WHERE account_id = ? AND id NOT IN (SELECT folder_id FROM mail_messages WHERE account_id = ?)",
        account_id,
        account_id
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query!("UPDATE mail_folders SET sync_cursor = NULL WHERE account_id = ?", account_id)
        .execute(&mut *connection)
        .await?;
    let kept = sqlx::query_scalar!("SELECT id FROM mail_folders WHERE account_id = ?", account_id)
        .fetch_all(&mut *connection)
        .await?;
    recount(connection, &kept).await?;
    // Their position is a number of the old mailbox.
    sqlx::query!(
        "UPDATE mail_sync_sessions SET status = 'error' WHERE account_id = ? AND status IN ('running', 'paused')",
        account_id
    )
    .execute(connection)
    .await?;
    Ok(copies)
}

/// Counts the messages in folders again.
pub async fn recount(connection: &mut MySqlConnection, folder_ids: &[i32]) -> sqlx::Result<()> {
    if folder_ids.is_empty() {
        return Ok(());
    }
    let mut query = QueryBuilder::new(
        "
        UPDATE mail_folders folder
        LEFT JOIN (
            SELECT folder_id, COUNT(*) AS total, SUM(is_read = 0) AS unread FROM mail_messages WHERE folder_id IN (",
    );
    push_ids(&mut query, folder_ids);
    query.push(
        ") GROUP BY folder_id
        ) counted ON counted.folder_id = folder.id
        SET folder.message_count = COALESCE(counted.total, 0), folder.unread_count = COALESCE(counted.unread, 0), folder.updated_at = ",
    );
    query.push_bind(Timestamp::now()).push(" WHERE folder.id IN (");
    push_ids(&mut query, folder_ids);
    query.push(")").build().execute(connection).await?;
    Ok(())
}

pub fn push_ids(query: &mut QueryBuilder<sqlx::MySql>, ids: &[i32]) {
    let mut list = query.separated(", ");
    for id in ids {
        list.push_bind(*id);
    }
}
