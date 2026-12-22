use std::collections::{BTreeMap, HashSet};

use futures_util::future::join_all;
use garde::Validate;
use serde::Deserialize;
use sqlx::{FromRow, QueryBuilder};

use super::{
    Mail, folder,
    folder::{push_ids, recount},
    mailbox::MailboxError,
    remote::Flag,
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Databases limit the number of values in a statement.
const MAX_IDS_PER_STATEMENT: usize = 10_000;

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct MessageSelection {
    #[garde(length(min = 1, max = 100), inner(range(min = 1)))]
    message_ids: Vec<i32>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    #[garde(length(min = 1, max = 100), inner(range(min = 1)))]
    message_ids: Vec<i32>,
    #[garde(range(min = 1))]
    target_folder_id: i32,
}

/// Which messages to mark as read: those in a folder, or else those of a whole account.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct ReadScope {
    #[garde(inner(range(min = 1)), custom(required_without(self.folder_id.as_ref())))]
    account_id: Option<i32>,
    #[garde(inner(range(min = 1)))]
    folder_id: Option<i32>,
}

fn required_without(other: Option<&i32>) -> impl FnOnce(&Option<i32>, &()) -> garde::Result {
    let is_missing = other.is_none();
    move |value, ()| {
        if is_missing && value.is_none() {
            return Err(garde::Error::new("accountId or folderId is required"));
        }
        Ok(())
    }
}

/// Where a message is on its mail server.
#[derive(FromRow)]
pub struct Location {
    id: i32,
    account_id: i32,
    folder_id: i32,
    remote_message_id: String,
    remote_folder_id: String,
}

#[derive(Clone, Copy)]
pub struct FlagChange {
    flag: Flag,
    is_set: bool,
}

impl FlagChange {
    pub const READ: Self = Self {
        flag: Flag::Read,
        is_set: true,
    };
    pub const UNREAD: Self = Self {
        flag: Flag::Read,
        is_set: false,
    };
    pub const STARRED: Self = Self {
        flag: Flag::Starred,
        is_set: true,
    };
    pub const UNSTARRED: Self = Self {
        flag: Flag::Starred,
        is_set: false,
    };
}

/// Messages in the same folder. Messages that only exist here are not part of any group.
type Groups<'a> = BTreeMap<i32, BTreeMap<&'a str, Vec<&'a Location>>>;

fn by_account_and_folder(messages: &[Location]) -> Groups<'_> {
    let mut groups = Groups::new();
    for message in messages.iter().filter(|message| !folder::is_local(&message.remote_folder_id)) {
        let account = groups.entry(message.account_id).or_default();
        account.entry(&message.remote_folder_id).or_default().push(message);
    }
    groups
}

fn remote_ids<'a>(messages: &[&'a Location]) -> Vec<&'a str> {
    messages.iter().map(|message| message.remote_message_id.as_str()).collect()
}

fn folder_ids(messages: &[Location]) -> Vec<i32> {
    let mut ids: Vec<_> = messages.iter().map(|message| message.folder_id).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn message_ids(messages: &[Location]) -> Vec<i32> {
    messages.iter().map(|message| message.id).collect()
}

/// The mailbox here is what users see, so a mail server that does not follow is only worth a warning.
fn report(outcome: Result<(), impl std::fmt::Display>) {
    if let Err(error) = outcome {
        tracing::warn!(%error, "a change could not be made on the mail server");
    }
}

impl Mail {
    pub(super) async fn owned_messages(&self, user_id: &str, ids: &[i32]) -> Result<Vec<Location>> {
        let mut query = QueryBuilder::new(
            "SELECT message.id, message.account_id, message.folder_id, message.remote_message_id, folder.remote_folder_id \
             FROM mail_messages message \
             JOIN mail_accounts account ON account.id = message.account_id \
             JOIN mail_folders folder ON folder.id = message.folder_id \
             WHERE account.user_id = ",
        );
        query.push_bind(user_id).push(" AND message.id IN (");
        push_ids(&mut query, ids);
        query.push(") ORDER BY message.id");
        let messages: Vec<Location> = query.build_query_as().fetch_all(&self.database).await?;
        if messages.is_empty() {
            return Err(AppError::MailMessageNotFound);
        }
        Ok(messages)
    }

    /// Changes a flag here and on the mail server at the same time.
    pub async fn flag_messages(&self, user_id: &str, selection: MessageSelection, change: FlagChange) -> Result<()> {
        let messages = self.owned_messages(user_id, &selection.message_ids).await?;
        let (stored, ()) = tokio::join!(self.store_flag(&messages, change), self.send_flag(user_id, &messages, change));
        Ok(stored?)
    }

    pub(super) async fn store_flag(&self, messages: &[Location], change: FlagChange) -> sqlx::Result<()> {
        let mut connection = self.database.acquire().await?;
        for ids in message_ids(messages).chunks(MAX_IDS_PER_STATEMENT) {
            let mut query = QueryBuilder::new("UPDATE mail_messages SET ");
            query
                .push(match change.flag {
                    Flag::Read => "is_read = ",
                    Flag::Starred => "is_starred = ",
                })
                .push_bind(change.is_set)
                .push(", updated_at = ")
                .push_bind(Timestamp::now())
                .push(" WHERE id IN (");
            push_ids(&mut query, ids);
            query.push(")").build().execute(&mut *connection).await?;
        }
        match change.flag {
            Flag::Read => recount(&mut connection, &folder_ids(messages)).await,
            Flag::Starred => Ok(()),
        }
    }

    pub(super) async fn send_flag(&self, user_id: &str, messages: &[Location], FlagChange { flag, is_set }: FlagChange) {
        let accounts = by_account_and_folder(messages).into_iter().map(|(account_id, folders)| async move {
            let access = match self.access(account_id, user_id).await {
                Ok(access) => access,
                Err(error) => return report(Err(error)),
            };
            let mut mailbox = match access.open().await {
                Ok(mailbox) => mailbox,
                Err(error) => return report(Err(error)),
            };
            for (folder_id, messages) in folders {
                report(mailbox.set_flag(folder_id, &remote_ids(&messages), flag, is_set).await);
            }
            mailbox.close().await;
        });
        join_all(accounts).await;
    }

    /// Marks all messages in a folder or an account as read, and returns how many were not read before.
    pub async fn mark_all_read(&self, user_id: &str, scope: &ReadScope) -> Result<usize> {
        let mut query = QueryBuilder::new(
            "SELECT message.id, message.account_id, message.folder_id, message.remote_message_id, folder.remote_folder_id \
             FROM mail_messages message \
             JOIN mail_accounts account ON account.id = message.account_id \
             JOIN mail_folders folder ON folder.id = message.folder_id \
             WHERE message.is_read = 0 AND account.user_id = ",
        );
        query.push_bind(user_id);
        match scope.folder_id {
            Some(id) => query.push(" AND message.folder_id = ").push_bind(id),
            None => query.push(" AND message.account_id = ").push_bind(scope.account_id),
        };
        let messages: Vec<Location> = query.build_query_as().fetch_all(&self.database).await?;
        if messages.is_empty() {
            self.require_scope(user_id, scope).await?;
            return Ok(0);
        }
        let (stored, ()) = tokio::join!(
            self.store_flag(&messages, FlagChange::READ),
            self.send_flag(user_id, &messages, FlagChange::READ)
        );
        stored?;
        Ok(messages.len())
    }

    async fn require_scope(&self, user_id: &str, scope: &ReadScope) -> Result<()> {
        match (scope.folder_id, scope.account_id) {
            (Some(id), _) => self.folder_account(user_id, id).await.map(drop),
            (None, Some(id)) => self.require_account(id, user_id).await,
            (None, None) => Ok(()),
        }
    }

    /// Finds the account and the remote identifier of a folder.
    pub(super) async fn folder_account(&self, user_id: &str, folder_id: i32) -> Result<(i32, String)> {
        let folder = sqlx::query!(
            r#"
            SELECT folder.account_id, folder.remote_folder_id, account.user_id = ? AS "is_owned!: bool"
            FROM mail_folders folder
            JOIN mail_accounts account ON account.id = folder.account_id
            WHERE folder.id = ?
            "#,
            user_id,
            folder_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailFolderNotFound)?;
        if !folder.is_owned {
            return Err(AppError::MailAccountNotFound);
        }
        Ok((folder.account_id, folder.remote_folder_id))
    }

    pub async fn move_messages(&self, user_id: String, request: Move) -> Result<()> {
        let mail = self.clone();
        self.background
            .complete(async move { mail.move_owned(&user_id, &request).await })
            .await
    }

    async fn move_owned(&self, user_id: &str, request: &Move) -> Result<()> {
        let messages = self.owned_messages(user_id, &request.message_ids).await?;
        let target = self.folder_account(user_id, request.target_folder_id).await;
        let (account_id, target_id) = target.map_err(|error| match error {
            AppError::MailAccountNotFound => AppError::MailFolderNotFound,
            error => error,
        })?;
        if messages.iter().any(|message| message.account_id != account_id) {
            return Err(AppError::MailFolderNotFound);
        }
        let mut moved = Vec::with_capacity(messages.len());
        if !folder::is_local(&target_id) {
            for folders in by_account_and_folder(&messages).into_values() {
                match self.move_on_server(account_id, user_id, folders, &target_id).await {
                    Ok(new_ids) => moved.extend(new_ids),
                    Err(error) => report(Err(error)),
                }
            }
        }
        self.store_move(&messages, &moved, request.target_folder_id).await?;
        Ok(())
    }

    /// Moves messages and returns which of them got a new identifier.
    async fn move_on_server(
        &self,
        account_id: i32,
        user_id: &str,
        folders: BTreeMap<&str, Vec<&Location>>,
        target_id: &str,
    ) -> Result<Vec<(i32, String)>> {
        let provider_error = |error: MailboxError| AppError::MailProviderError(error.to_string());
        let access = self.access(account_id, user_id).await?;
        let mut mailbox = access.open().await.map_err(provider_error)?;
        let mut moved = Vec::new();
        for (folder_id, messages) in folders {
            match mailbox.move_messages(folder_id, target_id, &remote_ids(&messages)).await {
                Ok(mut new_ids) => moved.extend(
                    messages
                        .iter()
                        .filter_map(|message| Some((message.id, new_ids.remove(&message.remote_message_id)?))),
                ),
                Err(error) => report(Err(error)),
            }
        }
        mailbox.close().await;
        Ok(moved)
    }

    /// Moves messages here. When a synchronization already brought one of them to the new folder, that copy is replaced.
    async fn store_move(&self, messages: &[Location], moved: &[(i32, String)], target_folder_id: i32) -> sqlx::Result<()> {
        let mut seen = HashSet::new();
        let (kept, duplicates): (Vec<_>, Vec<_>) = messages
            .iter()
            .map(|message| {
                let new_id = moved.iter().find(|(id, _)| *id == message.id).map(|(_, new_id)| new_id.as_str());
                (message, new_id)
            })
            .partition(|(message, new_id)| seen.insert(new_id.unwrap_or(&message.remote_message_id)));
        let mut transaction = self.database.begin().await?;
        let mut query = QueryBuilder::new("DELETE FROM mail_messages WHERE (folder_id = ");
        query.push_bind(target_folder_id).push(" AND remote_message_id IN (");
        let mut list = query.separated(", ");
        for (message, new_id) in &kept {
            list.push_bind(new_id.unwrap_or(&message.remote_message_id));
        }
        query.push(") AND id NOT IN (");
        push_ids(&mut query, &message_ids(messages));
        query.push("))");
        if !duplicates.is_empty() {
            query.push(" OR id IN (");
            push_ids(&mut query, &duplicates.iter().map(|(message, _)| message.id).collect::<Vec<_>>());
            query.push(")");
        }
        query.build().execute(&mut *transaction).await?;

        let mut query = QueryBuilder::new("UPDATE mail_messages SET folder_id = ");
        query
            .push_bind(target_folder_id)
            .push(", updated_at = ")
            .push_bind(Timestamp::now());
        if !moved.is_empty() {
            // Servers that give messages a new identifier number them, so it is the number as well.
            for column in ["remote_message_id", "uid"] {
                query.push(", ").push(column).push(" = CASE id");
                for (id, new_id) in moved {
                    query.push(" WHEN ").push_bind(*id).push(" THEN ").push_bind(new_id);
                }
                query.push(" ELSE ").push(column).push(" END");
            }
        }
        query.push(" WHERE id IN (");
        push_ids(&mut query, &kept.iter().map(|(message, _)| message.id).collect::<Vec<_>>());
        query.push(")").build().execute(&mut *transaction).await?;

        let mut folders = folder_ids(messages);
        if !folders.contains(&target_folder_id) {
            folders.push(target_folder_id);
        }
        recount(&mut transaction, &folders).await?;
        transaction.commit().await
    }

    /// Deletes messages. Gmail keeps them in the trash for a while, other servers delete them for good.
    pub async fn delete_messages(&self, user_id: String, selection: MessageSelection) -> Result<()> {
        let mail = self.clone();
        self.background
            .complete(async move { mail.delete_owned(&user_id, &selection).await })
            .await
    }

    async fn delete_owned(&self, user_id: &str, selection: &MessageSelection) -> Result<()> {
        let messages = self.owned_messages(user_id, &selection.message_ids).await?;
        for (account_id, folders) in by_account_and_folder(&messages) {
            let access = match self.access(account_id, user_id).await {
                Ok(access) => access,
                Err(error) => {
                    report(Err(error));
                    continue;
                }
            };
            match access.open().await {
                Ok(mut mailbox) => {
                    for (folder_id, messages) in folders {
                        report(mailbox.delete_messages(folder_id, &remote_ids(&messages)).await);
                    }
                    mailbox.close().await;
                }
                Err(error) => report(Err(error)),
            }
        }
        self.forget_messages(&messages).await?;
        Ok(())
    }

    async fn forget_messages(&self, messages: &[Location]) -> sqlx::Result<()> {
        let ids = message_ids(messages);
        let mut connection = self.database.acquire().await?;
        let mut query = QueryBuilder::new("SELECT r2_key FROM mail_attachments WHERE r2_key IS NOT NULL AND message_id IN (");
        push_ids(&mut query, &ids);
        let keys: Vec<String> = query.push(")").build_query_scalar().fetch_all(&mut *connection).await?;
        let mut query = QueryBuilder::new("DELETE FROM mail_messages WHERE id IN (");
        push_ids(&mut query, &ids);
        query.push(")").build().execute(&mut *connection).await?;
        recount(&mut connection, &folder_ids(messages)).await?;
        if !keys.is_empty() {
            let storage = self.storage.clone();
            self.background.spawn(async move {
                for key in keys {
                    if let Err(error) = storage.delete(&key).await {
                        tracing::warn!(%error, key, "the copy of a deleted attachment could not be deleted");
                    }
                }
            });
        }
        Ok(())
    }
}
