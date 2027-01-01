use std::collections::HashMap;

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySql, QueryBuilder, Transaction, types::Json};
use tokio::time::Instant;

use super::{
    Mail,
    folder::{self, Folder, recount, stored_id},
    mailbox::{Access, FolderPosition, Mailbox, MailboxError},
    remote::{Changes, MovedOut, RemoteMessage},
    saving::{SavingRule, tries_for},
    text,
};
use crate::{
    error::{AppError, Result, retry_locked},
    sql::{self, push_list},
    text::truncated,
    time::Timestamp,
};

/// A synchronization that takes longer was interrupted.
const LOCK_LIFETIME_MINUTES: i64 = 5;
/// Older messages that were not asked for again for longer are not being fetched any more.
const SESSION_LIFETIME_MINUTES: i64 = 30;
const DEFAULT_BATCH_SIZE: usize = 100;
const MAX_HEADER_CHARS: usize = 500;
const MAX_FILENAME_CHARS: usize = 255;
const MAX_MIME_TYPE_CHARS: usize = 100;
const MAX_CONTENT_ID_CHARS: usize = 255;
const MAX_ERROR_CHARS: usize = 2000;
/// Everybody else who needs the account waits until these are stored.
const STORED_AT_ONCE: usize = 50;
/// The state of a session that waits for the next request.
const PAUSED: &str = "paused";
/// Databases refuse statements that are too large.
const MAX_STATEMENT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct SyncRequest {
    #[garde(range(min = 1))]
    account_id: i32,
    /// Limits the synchronization to one folder.
    #[garde(inner(range(min = 1)))]
    folder_id: Option<i32>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct HistoricalSyncRequest {
    #[garde(range(min = 1))]
    account_id: i32,
    #[garde(inner(range(min = 1)))]
    folder_id: Option<i32>,
    #[serde(default = "default_batch_size")]
    #[garde(range(min = 10, max = 500))]
    batch_size: usize,
    #[garde(inner(length(chars, max = 500)))]
    cursor: Option<String>,
}

fn default_batch_size() -> usize {
    DEFAULT_BATCH_SIZE
}

/// What a synchronization changed.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSummary {
    added: usize,
    updated: usize,
    deleted: usize,
    duration_ms: i32,
    /// Whether nothing was done, because another synchronization of the account was running.
    is_skipped: bool,
}

/// What came of asking for a synchronization without waiting for it.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SyncStart {
    Started,
    AlreadyRunning,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoricalSync {
    synced: usize,
    total_estimate: Option<i32>,
    synced_so_far: i32,
    cursor: Option<String>,
    has_more: bool,
    folder_id: i32,
    session_id: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    account_id: i32,
    last_sync_at: Option<Timestamp>,
    last_sync_status: Option<String>,
    /// Missing when nothing was fetched for a while, because clients that see it here go on with it by themselves.
    historical_sync: Option<Progress>,
    latest_log: Option<LatestLog>,
    /// Why the latest synchronization failed.
    error_message: Option<String>,
    /// The folder whose older messages can still be fetched, however long ago that was interrupted.
    folder_id: Option<i32>,
    last_batch_at: Option<Timestamp>,
    has_more: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    status: String,
    total_estimate: Option<i32>,
    synced_count: Option<i32>,
    progress_percent: Option<f64>,
    started_at: Option<Timestamp>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LatestLog {
    id: i32,
    sync_type: String,
    status: String,
    messages_added: Option<i32>,
    messages_updated: Option<i32>,
    messages_deleted: Option<i32>,
    duration_ms: Option<i32>,
    started_at: Option<Timestamp>,
    completed_at: Option<Timestamp>,
}

/// How messages are told apart: Gmail gives them one identifier, while other servers number them in every folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Identity {
    Account,
    Folder,
}

struct Session {
    id: i32,
    folder_id: Option<i32>,
    is_running: bool,
    total_estimate: Option<i32>,
    synced_count: i32,
    cursor: Option<String>,
}

/// A message that was stored before.
struct Known {
    id: i32,
    folder_id: i32,
}

/// The new home of a message that left its folder, or `None` when it is in no other folder.
#[derive(Serialize)]
struct Relocation {
    id: String,
    folder_id: Option<i32>,
}

fn identity(access: &Access) -> Identity {
    match access {
        Access::Gmail(_) => Identity::Account,
        Access::Server(_) => Identity::Folder,
    }
}

/// What the record of a synchronization says about its failure.
fn describe(error: &MailboxError) -> String {
    truncated(&error.explanation(), MAX_ERROR_CHARS)
}

/// Clients are not told the reason, so that the log of the hub can have all of it.
fn provider_error(error: &MailboxError) -> AppError {
    AppError::MailProviderError(text::without_hosts(&truncated(&error.to_string(), MAX_ERROR_CHARS)))
}

/// Whether older messages are still being fetched, judging by when that happened last.
pub fn is_active(last_batch_at: Option<Timestamp>, started_at: Option<Timestamp>, now: Timestamp) -> bool {
    last_batch_at
        .or(started_at)
        .is_some_and(|at| now - at <= chrono::TimeDelta::minutes(SESSION_LIFETIME_MINUTES))
}

fn elapsed(start: Instant) -> i32 {
    start.elapsed().as_millis().try_into().unwrap_or(i32::MAX)
}

fn count(number: usize) -> i32 {
    number.try_into().unwrap_or(i32::MAX)
}

/// Chooses the folder in which a message is shown, preferring the trash and spam.
fn new_home(message: &MovedOut, folders: &[Folder]) -> Option<i32> {
    let candidates = || {
        folders.iter().filter(|folder| {
            message
                .remaining_folder_ids
                .iter()
                .any(|id| stored_id(id) == folder.remote_folder_id)
        })
    };
    let of_kind = |kind| candidates().find(|folder| folder.kind == kind);
    let home = of_kind("trash")
        .or_else(|| of_kind("spam"))
        .or_else(|| candidates().min_by_key(|folder| folder.id));
    home.map(|folder| folder.id)
}

/// Splits messages into groups that fit into one statement.
fn statements<'a>(messages: &[&'a RemoteMessage]) -> Vec<Vec<&'a RemoteMessage>> {
    let mut groups: Vec<Vec<_>> = Vec::new();
    let mut bytes = 0;
    for message in messages {
        let size = message.html.as_deref().map_or(0, str::len) + message.text.as_deref().map_or(0, str::len);
        match groups.last_mut() {
            Some(group) if bytes + size <= MAX_STATEMENT_BYTES => {
                bytes += size;
                group.push(*message);
            }
            _ => {
                bytes = size;
                groups.push(vec![*message]);
            }
        }
    }
    groups
}

impl Mail {
    /// Brings the mailbox here up to date. Does nothing while another synchronization of the account is running.
    pub async fn synchronize(&self, user_id: String, request: SyncRequest) -> Result<SyncSummary> {
        let access = self.active_access(request.account_id, &user_id).await?;
        if let Some(id) = request.folder_id {
            self.require_folder(id, request.account_id).await?;
        }
        let mail = self.clone();
        self.background
            .complete("mail synchronization", async move {
                let start = Instant::now();
                if mail.lock(request.account_id).await? {
                    let outcome = mail.synchronize_locked(&access, &request).await;
                    mail.save_attachments_later(request.account_id, user_id);
                    return outcome;
                }
                Ok(SyncSummary {
                    duration_ms: elapsed(start),
                    is_skipped: true,
                    ..SyncSummary::default()
                })
            })
            .await
    }

    /// Starts to synchronize an account for an administrator. How it went is only found in the log.
    pub async fn start_synchronizing(&self, account_id: i32) -> Result<SyncStart> {
        let owner = self.owner(account_id).await?.ok_or(AppError::MailAccountNotFound)?;
        let access = self.active_access(account_id, &owner).await?;
        let request = SyncRequest {
            account_id,
            folder_id: None,
        };
        let mail = self.clone();
        let start = async move {
            if !mail.lock(account_id).await? {
                return Ok(SyncStart::AlreadyRunning);
            }
            mail.clone().background.spawn("mail synchronization", async move {
                if let Err(error) = mail.synchronize_locked(&access, &request).await {
                    tracing::warn!(
                        error = error.report().description,
                        account_id,
                        "a mailbox could not be synchronized"
                    );
                }
                mail.save_attachments_later(account_id, owner);
            });
            Ok(SyncStart::Started)
        };
        self.background.complete("start of a mail synchronization", start).await
    }

    async fn owner(&self, account_id: i32) -> sqlx::Result<Option<String>> {
        sqlx::query_scalar!("SELECT user_id FROM mail_accounts WHERE id = ?", account_id)
            .fetch_optional(&self.database)
            .await
    }

    /// Synchronizes an account that was locked for it, and unlocks it afterwards.
    async fn synchronize_locked(&self, access: &Access, request: &SyncRequest) -> Result<SyncSummary> {
        let start = Instant::now();
        let log_id = match self.start_log(request).await {
            Ok(id) => id,
            Err(error) => {
                self.unlock(request.account_id, "error").await?;
                return Err(error.into());
            }
        };
        let mut summary = SyncSummary::default();
        let outcome = self.synchronize_folders(access, request, &mut summary).await;
        summary.duration_ms = elapsed(start);
        let status = if outcome.is_ok() { "success" } else { "error" };
        let (logged, unlocked) = tokio::join!(
            self.finish_log(log_id, status, &summary, outcome.as_ref().err()),
            self.unlock(request.account_id, status)
        );
        logged?;
        unlocked?;
        outcome.map(|()| summary).map_err(|error| provider_error(&error))
    }

    /// Adds what was stored to the summary, also when it fails after that.
    async fn synchronize_folders(&self, access: &Access, request: &SyncRequest, summary: &mut SyncSummary) -> Result<(), MailboxError> {
        let known = self.folders_of(request.account_id, None).await?;
        let mut mailbox = access.open().await?;
        let outcome = self.synchronize_open(&mut mailbox, access, &known, request, summary).await;
        mailbox.close().await;
        outcome
    }

    async fn synchronize_open(
        &self,
        mailbox: &mut Mailbox<'_>,
        access: &Access,
        known: &[Folder],
        request: &SyncRequest,
        summary: &mut SyncSummary,
    ) -> Result<(), MailboxError> {
        let is_first = known.iter().all(|folder| folder.sync_cursor.is_none());
        let folders = self.refresh_folders(request.account_id, access, mailbox, known, is_first).await?;
        let wanted: Vec<_> = folders
            .iter()
            .filter(|folder| request.folder_id.is_none_or(|id| id == folder.id))
            .collect();
        let positions: Vec<_> = wanted
            .iter()
            .map(|folder| FolderPosition {
                id: &folder.remote_folder_id,
                cursor: folder.sync_cursor.as_deref(),
            })
            .collect();
        let all_changes = mailbox.changes(&positions).await;

        let mut failure = None;
        for (folder, changes) in wanted.into_iter().zip(all_changes) {
            let stored = match changes {
                Ok(changes) => self.store_changes(access, folder, &folders, changes).await,
                Err(error) => Err(error),
            };
            match stored {
                Ok(stored) => {
                    summary.added += stored.added;
                    summary.updated += stored.updated;
                    summary.deleted += stored.deleted;
                }
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Stores what happened in a folder. Either everything is stored or nothing, so that nothing gets lost.
    pub(super) async fn store_changes(
        &self,
        access: &Access,
        folder: &Folder,
        folders: &[Folder],
        changes: Changes,
    ) -> Result<SyncSummary, MailboxError> {
        let account_id = folder.account_id();
        let identity = identity(access);
        let has_files = changes.messages.iter().any(|message| !message.attachments.is_empty());
        let rule = if has_files { self.saving_rule(account_id).await? } else { None };
        let is_saved = |message: &RemoteMessage| rule.as_ref().is_some_and(|rule: &SavingRule| rule.applies_to(folder, message));
        let mut transaction = self.begin_storing(account_id, access).await?;
        let added = store_messages(&mut transaction, account_id, folder.id, identity, &changes.messages, is_saved).await?;
        if !changes.deleted_ids.is_empty() {
            delete_messages(&mut transaction, account_id, folder.id, identity, &changes.deleted_ids).await?;
        }
        let relocations: Vec<_> = changes
            .moved_out
            .into_iter()
            .map(|message| Relocation {
                folder_id: new_home(&message, folders),
                id: message.id,
            })
            .collect();
        let homeless = relocations.iter().filter(|relocation| relocation.folder_id.is_none()).count();
        let mut changed_folders: Vec<_> = relocations.iter().filter_map(|relocation| relocation.folder_id).collect();
        changed_folders.push(folder.id);
        changed_folders.sort_unstable();
        changed_folders.dedup();
        if !relocations.is_empty() {
            relocate_messages(&mut transaction, account_id, folder.id, relocations).await?;
        }
        if let Some(cursor) = changes.cursor.filter(|cursor| folder.sync_cursor.as_ref() != Some(cursor)) {
            sqlx::query!("UPDATE mail_folders SET sync_cursor = ? WHERE id = ?", cursor, folder.id)
                .execute(&mut *transaction)
                .await?;
        }
        recount(&mut transaction, &changed_folders).await?;
        transaction.commit().await?;
        Ok(SyncSummary {
            added,
            updated: changes.messages.len() - added,
            deleted: changes.deleted_ids.len() + homeless,
            ..SyncSummary::default()
        })
    }

    async fn lock(&self, account_id: i32) -> sqlx::Result<bool> {
        let now = Timestamp::now();
        let lock = || {
            sqlx::query!(
                "
                UPDATE mail_accounts
                SET last_sync_status = 'running', last_sync_at = ?, updated_at = ?
                WHERE id = ? AND (last_sync_status IS NULL OR last_sync_status <> 'running' OR last_sync_at IS NULL OR last_sync_at < ?)
                ",
                now,
                now,
                account_id,
                now - chrono::TimeDelta::minutes(LOCK_LIFETIME_MINUTES)
            )
            .execute(&self.database)
        };
        Ok(retry_locked(lock).await?.rows_affected() > 0)
    }

    /// Others keep the account from being changed while they store its messages. An account that stays locked is not synchronized for
    /// minutes, so this tries again.
    async fn unlock(&self, account_id: i32, status: &str) -> sqlx::Result<()> {
        let now = Timestamp::now();
        let unlock = || {
            sqlx::query!(
                "UPDATE mail_accounts SET last_sync_status = ?, last_sync_at = ?, updated_at = ? WHERE id = ?",
                status,
                now,
                now,
                account_id
            )
            .execute(&self.database)
        };
        retry_locked(unlock).await.map(drop)
    }

    async fn start_log(&self, request: &SyncRequest) -> sqlx::Result<i32> {
        let interrupted = sqlx::query!(
            "UPDATE mail_sync_sessions SET status = 'error' WHERE account_id = ? AND status = 'running'",
            request.account_id
        );
        let log = sqlx::query!(
            "INSERT INTO mail_sync_logs (account_id, sync_type, status, folder_id, started_at) VALUES (?, ?, 'running', ?, ?)",
            request.account_id,
            if request.folder_id.is_some() { "folder" } else { "incremental" },
            request.folder_id,
            Timestamp::now()
        );
        let (_, log) = tokio::try_join!(interrupted.execute(&self.database), log.execute(&self.database))?;
        Ok(sql::new_id(&log))
    }

    async fn finish_log(&self, id: i32, status: &str, summary: &SyncSummary, error: Option<&MailboxError>) -> sqlx::Result<()> {
        sqlx::query!(
            "
            UPDATE mail_sync_logs
            SET status = ?, messages_added = ?, messages_updated = ?, messages_deleted = ?, duration_ms = ?, error_message = ?,
                completed_at = ?
            WHERE id = ?
            ",
            status,
            count(summary.added),
            count(summary.updated),
            count(summary.deleted),
            summary.duration_ms,
            error.map(describe),
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }

    /// Fetches some older messages of a folder. Clients call this until there are no more.
    pub async fn synchronize_history(&self, user_id: String, request: HistoricalSyncRequest) -> Result<HistoricalSync> {
        let access = self.active_access(request.account_id, &user_id).await?;
        let mail = self.clone();
        self.background
            .complete("mail history", async move { mail.fetch_history(&access, request).await })
            .await
    }

    async fn fetch_history(&self, access: &Access, request: HistoricalSyncRequest) -> Result<HistoricalSync> {
        let account_id = request.account_id;
        let session = self.session(account_id).await?;
        let known = self.folders_of(account_id, None).await?;
        let mut mailbox = access.open().await.map_err(|error| provider_error(&error))?;
        let outcome = async {
            let (folder_id, remote_folder_id) = if let Some(id) = request.folder_id {
                known
                    .iter()
                    .find(|folder| folder.id == id && !folder::is_local(&folder.remote_folder_id))
                    .map(|folder| (folder.id, folder.remote_folder_id.clone()))
            } else {
                let refreshed = self.refresh_folders(account_id, access, &mut mailbox, &known, true).await;
                let folders = refreshed.map_err(|error| provider_error(&error))?;
                let inbox = folders.iter().find(|folder| folder.kind == "inbox");
                inbox.or(folders.first()).map(|folder| (folder.id, folder.remote_folder_id.clone()))
            }
            .ok_or(AppError::MailFolderNotFound)?;
            let session = session.filter(|session| session.folder_id == Some(folder_id));
            let session = self.resume_session(account_id, folder_id, session).await?;
            let position = FolderPosition {
                id: &remote_folder_id,
                cursor: request.cursor.as_deref().or(session.cursor.as_deref()),
            };
            let stored = match mailbox.older_messages(&position, request.batch_size).await {
                Ok(batch) => {
                    let stored = self.store_history(access, account_id, folder_id, &session, batch).await;
                    stored.map_err(|error| match error {
                        MailboxError::Database(error) => error.into(),
                        error => provider_error(&error),
                    })
                }
                Err(error) => Err(provider_error(&error)),
            };
            if stored.is_err() {
                sqlx::query!("UPDATE mail_sync_sessions SET status = 'error' WHERE id = ?", session.id)
                    .execute(&self.database)
                    .await?;
            }
            stored
        }
        .await;
        mailbox.close().await;
        outcome
    }

    /// Finds the interrupted session of an account. One that is still running is given up.
    async fn session(&self, account_id: i32) -> sqlx::Result<Option<Session>> {
        let session = sqlx::query_as!(
            Session,
            r#"
            SELECT id, folder_id, status = 'running' AS "is_running!: bool", total_estimate, COALESCE(synced_count, 0) AS "synced_count!: i32",
                   `cursor`
            FROM mail_sync_sessions
            WHERE account_id = ? AND status IN ('running', 'paused')
            ORDER BY created_at DESC, id DESC
            LIMIT 1
            "#,
            account_id
        )
        .fetch_optional(&self.database)
        .await?;
        if let Some(session) = session.as_ref().filter(|session| session.is_running) {
            sqlx::query!("UPDATE mail_sync_sessions SET status = 'error' WHERE id = ?", session.id)
                .execute(&self.database)
                .await?;
        }
        Ok(session.filter(|session| !session.is_running))
    }

    async fn resume_session(&self, account_id: i32, folder_id: i32, session: Option<Session>) -> sqlx::Result<Session> {
        let now = Timestamp::now();
        if let Some(session) = session {
            sqlx::query!(
                "UPDATE mail_sync_sessions SET status = 'running', last_batch_at = ? WHERE id = ?",
                now,
                session.id
            )
            .execute(&self.database)
            .await?;
            return Ok(session);
        }
        let inserted = sqlx::query!(
            "
            INSERT INTO mail_sync_sessions (account_id, folder_id, sync_type, status, started_at)
            VALUES (?, ?, 'historical', 'running', ?)
            ",
            account_id,
            folder_id,
            now
        )
        .execute(&self.database)
        .await?;
        Ok(Session {
            id: sql::new_id(&inserted),
            folder_id: Some(folder_id),
            is_running: true,
            total_estimate: None,
            synced_count: 0,
            cursor: None,
        })
    }

    async fn store_history(
        &self,
        access: &Access,
        account_id: i32,
        folder_id: i32,
        session: &Session,
        batch: super::remote::Batch,
    ) -> Result<HistoricalSync, MailboxError> {
        // A synchronization of the account waits while messages are stored, but not for long. So all of them but the last are stored apart.
        let last = batch.messages.len().saturating_sub(1) / STORED_AT_ONCE * STORED_AT_ONCE;
        let (earlier, last) = batch.messages.split_at(last);
        let mut synced = 0;
        for messages in earlier.chunks(STORED_AT_ONCE) {
            let mut transaction = self.begin_storing(account_id, access).await?;
            synced += store_messages(&mut transaction, account_id, folder_id, identity(access), messages, |_| false).await?;
            recount(&mut transaction, &[folder_id]).await?;
            transaction.commit().await?;
        }
        let mut transaction = self.begin_storing(account_id, access).await?;
        synced += store_messages(&mut transaction, account_id, folder_id, identity(access), last, |_| false).await?;
        let synced_so_far = session.synced_count.saturating_add(count(synced));
        let total_estimate = batch.total_estimate.or(session.total_estimate);
        let has_more = batch.cursor.is_some();
        let now = Timestamp::now();
        sqlx::query!(
            "
            UPDATE mail_sync_sessions
            SET synced_count = ?, `cursor` = COALESCE(?, `cursor`), total_estimate = ?, last_batch_at = ?, status = ?, completed_at = ?
            WHERE id = ?
            ",
            synced_so_far,
            batch.cursor,
            total_estimate,
            now,
            if has_more { PAUSED } else { "completed" },
            (!has_more).then_some(now),
            session.id
        )
        .execute(&mut *transaction)
        .await?;
        recount(&mut transaction, &[folder_id]).await?;
        transaction.commit().await?;
        Ok(HistoricalSync {
            synced,
            total_estimate,
            synced_so_far,
            cursor: batch.cursor,
            has_more,
            folder_id,
            session_id: session.id,
        })
    }

    pub async fn sync_status(&self, account_id: i32, user_id: &str) -> Result<SyncStatus> {
        let mut statuses = self.sync_statuses(user_id, Some(account_id)).await?;
        statuses.pop().ok_or(AppError::MailAccountNotFound)
    }

    /// Tells how one or all accounts of a user were synchronized, in the order in which the accounts are listed.
    ///
    /// The order of the latest record names the account as well, since the index is only read backwards then.
    pub async fn sync_statuses(&self, user_id: &str, account_id: Option<i32>) -> sqlx::Result<Vec<SyncStatus>> {
        let rows = sqlx::query!(
            r#"
            SELECT account.id, account.last_sync_at, account.last_sync_status,
                   log.id AS "log_id?", log.sync_type AS "log_sync_type?", log.status AS "log_status?", log.messages_added,
                   log.messages_updated, log.messages_deleted, log.duration_ms, log.error_message, log.started_at AS log_started_at,
                   log.completed_at AS log_completed_at,
                   session.status AS "session_status?", session.folder_id, session.total_estimate, session.synced_count,
                   session.started_at AS session_started_at, session.last_batch_at
            FROM mail_accounts account
            LEFT JOIN LATERAL (
                SELECT * FROM mail_sync_logs
                WHERE account_id = account.id
                ORDER BY account_id DESC, created_at DESC, id DESC
                LIMIT 1
            ) log ON TRUE
            LEFT JOIN LATERAL (
                SELECT * FROM mail_sync_sessions
                WHERE account_id = account.id AND status IN ('running', 'paused')
                ORDER BY created_at DESC, id DESC
                LIMIT 1
            ) session ON TRUE
            WHERE account.user_id = ? AND account.id = COALESCE(?, account.id)
            ORDER BY account.sort_order, account.id
            "#,
            user_id,
            account_id
        )
        .fetch_all(&self.database)
        .await?;

        let now = Timestamp::now();
        let statuses = rows.into_iter().map(|row| {
            let is_active = is_active(row.last_batch_at, row.session_started_at, now);
            let progress = |total: i32| {
                let share = f64::from(row.synced_count.unwrap_or_default()) / f64::from(total);
                (share * 1000.0).round() / 10.0
            };
            let latest_log = match (row.log_id, row.log_sync_type, row.log_status) {
                (Some(id), Some(sync_type), Some(status)) => Some(LatestLog {
                    id,
                    sync_type,
                    status,
                    messages_added: row.messages_added,
                    messages_updated: row.messages_updated,
                    messages_deleted: row.messages_deleted,
                    duration_ms: row.duration_ms,
                    started_at: row.log_started_at,
                    completed_at: row.log_completed_at,
                }),
                _ => None,
            };
            SyncStatus {
                account_id: row.id,
                last_sync_at: row.last_sync_at,
                last_sync_status: row.last_sync_status,
                latest_log,
                error_message: row.error_message.as_deref().map(text::past_failure),
                folder_id: row.folder_id,
                last_batch_at: row.last_batch_at,
                has_more: is_active || row.session_status.as_deref() == Some(PAUSED),
                historical_sync: row.session_status.filter(|_| is_active).map(|status| Progress {
                    status,
                    total_estimate: row.total_estimate,
                    synced_count: row.synced_count,
                    progress_percent: row.total_estimate.filter(|total| *total > 0).map(progress),
                    started_at: row.session_started_at,
                }),
            }
        });
        Ok(statuses.collect())
    }
}

/// Stores messages and returns how many of them are new. Only the state of the others can have changed. Files wait to be put into the
/// drive when they came with messages for which `is_saved` is true.
async fn store_messages(
    transaction: &mut Transaction<'_, MySql>,
    account_id: i32,
    folder_id: i32,
    identity: Identity,
    messages: &[RemoteMessage],
    is_saved: impl Fn(&RemoteMessage) -> bool,
) -> sqlx::Result<usize> {
    if messages.is_empty() {
        return Ok(0);
    }
    let ids = messages.iter().map(|message| message.id.as_str());
    let known = known_messages(transaction, account_id, folder_id, identity, ids).await?;
    let (old, new): (Vec<_>, Vec<_>) = messages.iter().partition(|message| known.contains_key(&message.id));
    if !old.is_empty() {
        update_states(transaction, &old, &known).await?;
    }
    for messages in statements(&new) {
        insert_messages(transaction, account_id, folder_id, &messages).await?;
    }
    if new.iter().any(|message| !message.attachments.is_empty()) {
        insert_attachments(transaction, account_id, folder_id, &new, is_saved).await?;
    }
    Ok(new.len())
}

async fn known_messages<'a>(
    transaction: &mut Transaction<'_, MySql>,
    account_id: i32,
    folder_id: i32,
    identity: Identity,
    ids: impl Iterator<Item = &'a str>,
) -> sqlx::Result<HashMap<String, Known>> {
    let mut query = QueryBuilder::new("SELECT remote_message_id, id, folder_id FROM mail_messages WHERE account_id = ");
    query.push_bind(account_id);
    if identity == Identity::Folder {
        query.push(" AND folder_id = ").push_bind(folder_id);
    }
    query.push(" AND remote_message_id IN ");
    push_list(&mut query, ids);
    // The oldest of several copies is the one that is kept up to date.
    query.push(" ORDER BY id DESC");
    let rows: Vec<(String, i32, i32)> = query.build_query_as().fetch_all(&mut **transaction).await?;
    Ok(rows
        .into_iter()
        .map(|(remote_id, id, folder_id)| (remote_id, Known { id, folder_id }))
        .collect())
}

async fn update_states(
    transaction: &mut Transaction<'_, MySql>,
    messages: &[&RemoteMessage],
    known: &HashMap<String, Known>,
) -> sqlx::Result<()> {
    #[derive(Serialize)]
    struct State {
        id: i32,
        is_read: u8,
        is_starred: u8,
        is_draft: u8,
    }

    let states: Vec<_> = messages
        .iter()
        .filter_map(|message| {
            Some(State {
                id: known.get(&message.id)?.id,
                is_read: message.is_read.into(),
                is_starred: message.is_starred.into(),
                is_draft: message.is_draft.into(),
            })
        })
        .collect();
    sqlx::query!(
        "
        UPDATE mail_messages message
        JOIN JSON_TABLE(?, '$[*]' COLUMNS (
            id INT PATH '$.id', is_read TINYINT PATH '$.is_read', is_starred TINYINT PATH '$.is_starred', is_draft TINYINT PATH '$.is_draft'
        )) state ON state.id = message.id
        SET message.is_read = state.is_read, message.is_starred = state.is_starred, message.is_draft = state.is_draft,
            message.updated_at = ?
        ",
        Json(states) as _,
        Timestamp::now()
    )
    .execute(&mut **transaction)
    .await?;
    let mut folders: Vec<_> = known.values().map(|known| known.folder_id).collect();
    folders.sort_unstable();
    folders.dedup();
    recount(transaction, &folders).await
}

async fn insert_messages(
    transaction: &mut Transaction<'_, MySql>,
    account_id: i32,
    folder_id: i32,
    messages: &[&RemoteMessage],
) -> sqlx::Result<()> {
    let header = |value: &Option<String>| value.as_deref().map(|value| truncated(value, MAX_HEADER_CHARS));
    let mut query = QueryBuilder::new(
        "INSERT INTO mail_messages (account_id, folder_id, remote_message_id, message_id_header, thread_id, in_reply_to, \
         references_header, from_address, to_addresses, cc_addresses, bcc_addresses, subject, body_html, body_text, snippet, is_read, \
         is_starred, is_draft, has_attachments, sent_at, received_at, uid) ",
    );
    query.push_values(messages, |mut row, message| {
        let envelope = &message.envelope;
        row.push_bind(account_id)
            .push_bind(folder_id)
            .push_bind(&message.id)
            .push_bind(header(&envelope.message_id))
            .push_bind(&message.thread_id)
            .push_bind(header(&envelope.in_reply_to))
            .push_bind(&envelope.references)
            .push_bind(envelope.from.as_ref().map(Json))
            .push_bind(Json(&envelope.to))
            .push_bind(Json(&envelope.cc))
            .push_bind(Json(&envelope.bcc))
            .push_bind(&envelope.subject)
            .push_bind(&message.html)
            .push_bind(&message.text)
            .push_bind(&message.snippet)
            .push_bind(message.is_read)
            .push_bind(message.is_starred)
            .push_bind(message.is_draft)
            .push_bind(message.attachments.iter().any(|attachment| !attachment.is_inline))
            .push_bind(envelope.sent_at)
            .push_bind(message.received_at)
            .push_bind(message.uid);
    });
    query.push(" AS new ON DUPLICATE KEY UPDATE is_read = new.is_read, is_starred = new.is_starred, is_draft = new.is_draft");
    query.build().execute(&mut **transaction).await?;
    Ok(())
}

async fn insert_attachments(
    transaction: &mut Transaction<'_, MySql>,
    account_id: i32,
    folder_id: i32,
    messages: &[&RemoteMessage],
    is_saved: impl Fn(&RemoteMessage) -> bool,
) -> sqlx::Result<()> {
    let with_files = || messages.iter().filter(|message| !message.attachments.is_empty());
    let ids = with_files().map(|message| message.id.as_str());
    let stored = known_messages(transaction, account_id, folder_id, Identity::Folder, ids).await?;
    let attachments = with_files().flat_map(|message| {
        let message_id = stored.get(&message.id).map(|message| message.id);
        let is_saved = is_saved(message);
        message
            .attachments
            .iter()
            .filter_map(move |attachment| Some((message_id?, attachment, if is_saved { tries_for(attachment) } else { 0 })))
    });
    let cut = |value: &Option<String>, max_chars| value.as_deref().map(|value| truncated(value, max_chars));
    let mut query = QueryBuilder::new(
        "INSERT IGNORE INTO mail_attachments (message_id, remote_attachment_id, filename, mime_type, size_bytes, content_id, is_inline, \
         save_tries_left) ",
    );
    query.push_values(attachments, |mut row, (message_id, attachment, tries)| {
        row.push_bind(message_id)
            .push_bind(&attachment.id)
            .push_bind(cut(&attachment.filename, MAX_FILENAME_CHARS))
            .push_bind(cut(&attachment.mime_type, MAX_MIME_TYPE_CHARS))
            .push_bind(attachment.size_bytes)
            .push_bind(cut(&attachment.content_id, MAX_CONTENT_ID_CHARS))
            .push_bind(attachment.is_inline)
            .push_bind(tries);
    });
    query.build().execute(&mut **transaction).await?;
    Ok(())
}

async fn delete_messages(
    transaction: &mut Transaction<'_, MySql>,
    account_id: i32,
    folder_id: i32,
    identity: Identity,
    ids: &[String],
) -> sqlx::Result<()> {
    let mut query = QueryBuilder::new("DELETE FROM mail_messages WHERE account_id = ");
    query.push_bind(account_id);
    if identity == Identity::Folder {
        query.push(" AND folder_id = ").push_bind(folder_id);
    }
    query.push(" AND remote_message_id IN ");
    push_list(&mut query, ids);
    query.build().execute(&mut **transaction).await?;
    Ok(())
}

/// Moves messages to their new folders. Those that are already there, or in no folder at all, are deleted.
async fn relocate_messages(
    transaction: &mut Transaction<'_, MySql>,
    account_id: i32,
    folder_id: i32,
    relocations: Vec<Relocation>,
) -> sqlx::Result<()> {
    let ids: Vec<_> = relocations.iter().map(|relocation| relocation.id.clone()).collect();
    sqlx::query!(
        "
        UPDATE IGNORE mail_messages message
        JOIN JSON_TABLE(?, '$[*]' COLUMNS (id VARCHAR(500) PATH '$.id', folder_id INT PATH '$.folder_id')) relocated
          ON relocated.id = message.remote_message_id
        SET message.folder_id = relocated.folder_id, message.updated_at = ?
        WHERE message.account_id = ? AND message.folder_id = ? AND relocated.folder_id IS NOT NULL
        ",
        Json(relocations) as _,
        Timestamp::now(),
        account_id,
        folder_id
    )
    .execute(&mut **transaction)
    .await?;
    delete_messages(transaction, account_id, folder_id, Identity::Folder, &ids).await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::sleep;

    use super::*;
    use crate::{
        mail::{
            remote::{Batch, MessageState},
            server::{Endpoint, MailServer},
        },
        testing::TestServer,
    };

    fn message(uid: u32, text: String) -> RemoteMessage {
        let state = MessageState {
            uid,
            is_read: false,
            is_starred: false,
            is_draft: false,
            received_at: None,
        };
        RemoteMessage {
            text: Some(text),
            ..RemoteMessage::parse(b"Subject: a\r\n\r\n", state)
        }
    }

    #[tokio::test]
    async fn unlocks_an_account_that_is_in_use_for_longer_than_a_lock_is_waited_for() {
        let server = TestServer::start("mail_unlock").await;
        let mail = &server.state.mail;
        assert!(mail.lock(2).await.unwrap());
        let mut other = server.database.begin().await.unwrap();
        sqlx::query("SELECT id FROM mail_accounts WHERE id = 2 FOR SHARE")
            .execute(&mut *other)
            .await
            .unwrap();
        let release = async {
            sleep(Duration::from_secs(6)).await;
            other.rollback().await.unwrap();
        };
        let (unlocked, ()) = tokio::join!(mail.unlock(2, "success"), release);
        unlocked.unwrap();
        assert!(mail.lock(2).await.unwrap());
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_many_older_messages_a_few_at_a_time() {
        const FOLDER: i32 = 900;
        let server = TestServer::start("mail_history").await;
        let folder = "INSERT INTO mail_folders (id, account_id, remote_folder_id, name, type) VALUES (900, 3, 'INBOX', 'INBOX', 'inbox')";
        sqlx::query(folder).execute(&server.database).await.unwrap();
        let endpoint = || Endpoint {
            host: String::new(),
            port: 0,
            is_encrypted: false,
        };
        let access = Access::Server(MailServer {
            email: String::new(),
            username: String::new(),
            password: String::new(),
            imap: endpoint(),
            smtp: endpoint(),
            stored_credentials: None,
        });
        let mail = &server.state.mail;
        for (uids, synced, synced_so_far, cursor) in [
            (0..0, 0, 0, Some("0")),
            (0..50, 50, 50, Some("1")),
            (50..170, 120, 170, Some("2")),
            // The last ones are there already, as after a request that broke off.
            (100..201, 31, 201, None),
        ] {
            let session = mail.session(3).await.unwrap();
            let session = mail.resume_session(3, FOLDER, session).await.unwrap();
            let batch = Batch {
                messages: uids.map(|uid| message(uid, String::new())).collect(),
                cursor: cursor.map(str::to_owned),
                total_estimate: None,
            };
            let stored = mail.store_history(&access, 3, FOLDER, &session, batch).await.unwrap();
            assert_eq!((stored.synced, stored.synced_so_far), (synced, synced_so_far));
            assert_eq!(stored.has_more, cursor.is_some());
        }
        let counts: (i64, i32) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM mail_messages WHERE folder_id = 900), message_count FROM mail_folders WHERE id = 900",
        )
        .fetch_one(&server.database)
        .await
        .unwrap();
        assert_eq!(counts, (201, 201));
        server.stop().await;
    }

    #[test]
    fn gives_up_on_sessions_after_half_an_hour() {
        let now = Timestamp::now();
        let ago = |millis: i64| Some(now - chrono::TimeDelta::milliseconds(millis));
        let half_an_hour = SESSION_LIFETIME_MINUTES * 60_000;
        assert!(is_active(ago(half_an_hour), None, now));
        assert!(!is_active(ago(half_an_hour + 1), None, now));
        assert!(is_active(None, ago(half_an_hour), now));
        assert!(is_active(ago(0), ago(half_an_hour + 1), now), "the latest batch counts");
        assert!(!is_active(ago(half_an_hour + 1), ago(0), now));
        assert!(!is_active(None, None, now));
    }

    #[test]
    fn prefers_the_trash_and_then_the_oldest_folder() {
        let folders = [
            Folder::known(3, "Label_1", "custom"),
            Folder::known(1, "INBOX", "inbox"),
            Folder::known(2, "TRASH", "trash"),
        ];
        let home = |ids: &[&str]| {
            let message = MovedOut {
                id: "a".to_owned(),
                remaining_folder_ids: ids.iter().map(|id| (*id).to_owned()).collect(),
            };
            new_home(&message, &folders)
        };
        assert_eq!(home(&["Label_1", "INBOX"]), Some(1));
        assert_eq!(home(&["INBOX", "TRASH"]), Some(2));
        assert_eq!(home(&["UNREAD"]), None);
    }

    #[test]
    fn splits_large_statements() {
        let message = |size: usize| message(1, "a".repeat(size));
        let messages = [message(1), message(MAX_STATEMENT_BYTES), message(1), message(1)];
        let groups = statements(&messages.iter().collect::<Vec<_>>());
        assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 2]);
    }
}
