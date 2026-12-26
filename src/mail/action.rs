use std::collections::{BTreeMap, HashSet};

use futures_util::future::join_all;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, QueryBuilder};

use super::{
    Mail, draft, folder,
    folder::{push_ids, recount},
    mailbox::MailboxError,
    remote::Flag,
    server::Provider,
};
use crate::{
    error::{AppError, Result},
    extract::Reason,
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
            return Err(Reason::Required.into());
        }
        Ok(())
    }
}

/// What became of the messages that somebody wanted to change.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// Those that were changed here.
    updated_ids: Vec<i32>,
    /// Those that the mail server did not change, whether or not they were changed here.
    remote_failed_ids: Vec<i32>,
}

impl Outcome {
    /// Whether all messages are still as they were here.
    pub fn is_nothing(&self) -> bool {
        self.updated_ids.is_empty()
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
    provider: String,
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

/// What mail servers are asked to do with messages, apart from moving them.
#[derive(Clone, Copy)]
enum Request {
    Flag(FlagChange),
    Deletion,
}

impl Location {
    /// Whether no mail server knows the message.
    fn is_local(&self) -> bool {
        folder::is_local(&self.remote_folder_id) || draft::is_local(&self.remote_message_id)
    }

    /// Whether the identifier is a number that means something else in every folder. Those of Gmail and of drafts that are only
    /// here stay the same.
    fn is_numbered(&self) -> bool {
        self.provider != <&str>::from(Provider::Gmail) && !draft::is_local(&self.remote_message_id)
    }
}

/// Messages in the same folder. Messages that only exist here are not part of any group.
type Groups<'a> = BTreeMap<i32, BTreeMap<&'a str, Vec<&'a Location>>>;

fn by_account_and_folder(messages: &[Location]) -> Groups<'_> {
    let mut groups = Groups::new();
    for message in messages.iter().filter(|message| !message.is_local()) {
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

fn message_ids<'a>(messages: impl IntoIterator<Item = &'a Location>) -> Vec<i32> {
    messages.into_iter().map(|message| message.id).collect()
}

/// Changes to a mailbox do not fail because its mail server does not follow. Users learn which messages that concerns.
fn report(error: &impl std::fmt::Display) {
    tracing::warn!(%error, "a change could not be made on the mail server");
}

impl Mail {
    pub(super) async fn owned_messages(&self, user_id: &str, ids: &[i32]) -> Result<Vec<Location>> {
        let mut query = QueryBuilder::new(
            "SELECT message.id, message.account_id, message.folder_id, message.remote_message_id, folder.remote_folder_id, \
                    account.provider \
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
    pub async fn flag_messages(&self, user_id: &str, selection: MessageSelection, change: FlagChange) -> Result<Outcome> {
        let messages = self.owned_messages(user_id, &selection.message_ids).await?;
        let (stored, remote_failed_ids) = tokio::join!(self.store_flag(&messages, change), self.send_flag(user_id, &messages, change));
        stored?;
        Ok(Outcome {
            updated_ids: message_ids(&messages),
            remote_failed_ids,
        })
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

    /// Changes a flag on the mail servers and returns the messages for which that failed.
    pub(super) async fn send_flag(&self, user_id: &str, messages: &[Location], change: FlagChange) -> Vec<i32> {
        self.ask_servers(user_id, messages, Request::Flag(change)).await
    }

    /// Asks the mail servers of all accounts at the same time, and returns the messages for which they did not do it.
    async fn ask_servers(&self, user_id: &str, messages: &[Location], request: Request) -> Vec<i32> {
        let accounts = by_account_and_folder(messages).into_iter().map(|(account_id, folders)| async move {
            let everything = || message_ids(folders.values().flatten().copied());
            let access = match self.access(account_id, user_id).await {
                Ok(access) => access,
                Err(error) => {
                    report(&error);
                    return everything();
                }
            };
            let mut mailbox = match access.open().await {
                Ok(mailbox) => mailbox,
                Err(error) => {
                    report(&error);
                    return everything();
                }
            };
            let mut failed = Vec::new();
            for (folder_id, messages) in folders {
                let ids = remote_ids(&messages);
                let kept = match request {
                    Request::Flag(FlagChange { flag, is_set }) => {
                        mailbox.set_flag(folder_id, &ids, flag, is_set).await.map(|()| Vec::new())
                    }
                    Request::Deletion => mailbox.delete_messages(folder_id, &ids).await,
                };
                let kept = kept.unwrap_or_else(|error| {
                    report(&error);
                    ids
                });
                failed.extend(
                    messages
                        .iter()
                        .filter(|message| kept.contains(&message.remote_message_id.as_str()))
                        .map(|message| message.id),
                );
            }
            mailbox.close().await;
            failed
        });
        let mut failed = join_all(accounts).await.concat();
        failed.sort_unstable();
        failed
    }

    /// Marks all messages in a folder or an account as read, and returns how many were not read before.
    pub async fn mark_all_read(&self, user_id: &str, scope: &ReadScope) -> Result<usize> {
        let mut query = QueryBuilder::new(
            "SELECT message.id, message.account_id, message.folder_id, message.remote_message_id, folder.remote_folder_id, \
                    account.provider \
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
        let (stored, _) = tokio::join!(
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

    pub async fn move_messages(&self, user_id: String, request: Move) -> Result<Outcome> {
        let mail = self.clone();
        self.background
            .complete("move of messages", async move { mail.move_owned(&user_id, &request).await })
            .await
    }

    /// Numbers only mean something in their folder. Under its old one, a message would stand for another in the new folder, and
    /// whoever deletes it would delete that one. So numbered messages only move here when the server says how they are called now,
    /// and never to or from a folder that no server knows.
    async fn move_owned(&self, user_id: &str, request: &Move) -> Result<Outcome> {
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
        let mut remote_failed_ids = Vec::new();
        let is_local = folder::is_local(&target_id);
        remote_failed_ids.extend(message_ids(
            messages
                .iter()
                .filter(|message| message.is_numbered() && (is_local || message.is_local())),
        ));
        if !is_local {
            for folders in by_account_and_folder(&messages).into_values() {
                match self.move_on_server(account_id, user_id, &folders, &target_id).await {
                    Ok((new_ids, failed_ids)) => {
                        moved.extend(new_ids);
                        remote_failed_ids.extend(failed_ids);
                    }
                    Err(error) => {
                        report(&error);
                        remote_failed_ids.extend(message_ids(folders.values().flatten().copied()));
                    }
                }
            }
        }
        remote_failed_ids.sort_unstable();
        let is_renamed = |message: &Location| moved.iter().any(|(id, _)| *id == message.id);
        let (unnamed, stored): (Vec<_>, Vec<_>) = messages
            .into_iter()
            .partition(|message| message.is_numbered() && !is_renamed(message));
        // The next synchronization brings what the server moved without telling the new number.
        let forgotten: Vec<_> = unnamed
            .into_iter()
            .filter(|message| !remote_failed_ids.contains(&message.id))
            .collect();
        if !stored.is_empty() {
            self.store_move(&stored, &moved, request.target_folder_id).await?;
        }
        if !forgotten.is_empty() {
            self.forget_messages(&forgotten).await?;
        }
        let mut updated_ids = message_ids(stored.iter().chain(&forgotten));
        updated_ids.sort_unstable();
        Ok(Outcome {
            updated_ids,
            remote_failed_ids,
        })
    }

    /// Moves messages. Returns which of them got a new identifier, and which the server did not move.
    async fn move_on_server(
        &self,
        account_id: i32,
        user_id: &str,
        folders: &BTreeMap<&str, Vec<&Location>>,
        target_id: &str,
    ) -> Result<(Vec<(i32, String)>, Vec<i32>)> {
        let provider_error = |error: MailboxError| AppError::MailProviderError(error.to_string());
        let access = self.access(account_id, user_id).await?;
        let mut mailbox = access.open().await.map_err(provider_error)?;
        let mut moved = Vec::new();
        let mut failed = Vec::new();
        for (folder_id, messages) in folders {
            match mailbox.move_messages(folder_id, target_id, &remote_ids(messages)).await {
                Ok(mut new_ids) => moved.extend(
                    messages
                        .iter()
                        .filter_map(|message| Some((message.id, new_ids.remove(&message.remote_message_id)?))),
                ),
                Err(error) => {
                    report(&error);
                    failed.extend(message_ids(messages.iter().copied()));
                }
            }
        }
        mailbox.close().await;
        Ok((moved, failed))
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

    /// Deletes messages. Gmail keeps them in the trash for a while, other servers delete them for good. Those that a server did not
    /// delete stay here as well, since they would otherwise come back.
    pub async fn delete_messages(&self, user_id: String, selection: MessageSelection) -> Result<Outcome> {
        let mail = self.clone();
        self.background
            .complete("deletion of messages", async move { mail.delete_owned(&user_id, &selection).await })
            .await
    }

    async fn delete_owned(&self, user_id: &str, selection: &MessageSelection) -> Result<Outcome> {
        let messages = self.owned_messages(user_id, &selection.message_ids).await?;
        let remote_failed_ids = self.ask_servers(user_id, &messages, Request::Deletion).await;
        let deleted: Vec<_> = messages
            .into_iter()
            .filter(|message| !remote_failed_ids.contains(&message.id))
            .collect();
        if !deleted.is_empty() {
            self.forget_messages(&deleted).await?;
        }
        Ok(Outcome {
            updated_ids: message_ids(&deleted),
            remote_failed_ids,
        })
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
        self.discard_copies(keys);
        Ok(())
    }
}
