//! What administrators see of the mailboxes of users: how they are doing, but neither messages nor how to reach them.

use chrono::{Datelike, TimeDelta};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{
    Mail,
    server::Provider,
    sync::is_active,
    sync_log::{LOG_COLUMNS, LOG_ORDER, LogStatus, MAX_RECORDS, SyncLog, default_records},
    text,
    upload::{UPLOAD_COLUMNS, Upload},
};
use crate::{
    error::{AppError, Result},
    extract::Reason,
    listing::{Conditions, Listing, MAX_LIMIT, Order, Paging, Until, default_limit, first_page},
    response::Page,
    time::Timestamp,
};

const MAX_ID_CHARS: usize = 36;
const MAX_SEARCH_CHARS: usize = 255;
const MAX_DAYS: u32 = 3650;
/// The database knows no year after this one.
const LAST_YEAR: i32 = 9999;

/// How the latest synchronization of an account went.
#[derive(Clone, Copy, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
enum AccountStatus {
    /// There was none yet.
    Pending,
    Running,
    Success,
    Error,
}

#[derive(Clone, Copy, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum SessionStatus {
    Running,
    Paused,
    Completed,
    Error,
}

#[derive(Clone, Copy, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
enum SyncType {
    Incremental,
    Folder,
    Historical,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AccountFilter {
    #[garde(inner(length(chars, max = MAX_SEARCH_CHARS)))]
    q: Option<String>,
    #[garde(inner(length(chars, min = 1, max = MAX_ID_CHARS)))]
    user_id: Option<String>,
    provider: Option<Provider>,
    is_active: Option<bool>,
    last_sync_status: Option<AccountStatus>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

/// Which records of synchronizations to list, whose states are named by `S`.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct RecordFilter<S> {
    #[garde(inner(range(min = 1)))]
    account_id: Option<i32>,
    #[garde(inner(length(chars, min = 1, max = MAX_ID_CHARS)))]
    user_id: Option<String>,
    status: Option<S>,
    sync_type: Option<SyncType>,
    #[garde(inner(custom(known_to_database)))]
    from: Option<Timestamp>,
    #[garde(inner(custom(known_to_database)))]
    to: Option<Until>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_records")]
    #[garde(range(min = 1, max = MAX_RECORDS))]
    limit: u32,
}

fn known_to_database<T: Copy + Into<Timestamp>>(time: &T, (): &()) -> garde::Result {
    let time: Timestamp = (*time).into();
    if !(0..=LAST_YEAR).contains(&time.utc().year()) {
        return Err(Reason::OutOfRange.into());
    }
    Ok(())
}

/// Which uploads to list or to sum up.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct UploadFilter {
    #[garde(inner(length(chars, max = MAX_SEARCH_CHARS)))]
    q: Option<String>,
    #[garde(inner(length(chars, min = 1, max = MAX_ID_CHARS)))]
    user_id: Option<String>,
    #[garde(inner(range(min = 1, max = MAX_DAYS)))]
    older_than_days: Option<u32>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum UploadSort {
    #[default]
    CreatedAt,
    Size,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct UploadOrder {
    #[serde(default)]
    sort: UploadSort,
    #[serde(default)]
    order: Order,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

/// The servers of an account, which may be part of what they said. They are left out of every answer.
#[derive(FromRow)]
struct Servers {
    provider: String,
    imap_host: Option<String>,
    smtp_host: Option<String>,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountOverview {
    id: i32,
    user_id: String,
    user_email: String,
    #[sqlx(flatten)]
    #[serde(skip)]
    servers: Servers,
    provider: String,
    email: String,
    is_active: bool,
    last_sync_at: Option<Timestamp>,
    last_sync_status: Option<String>,
    /// Why the latest synchronization failed.
    last_error: Option<String>,
    folder_count: i64,
    message_count: i64,
    created_at: Timestamp,
}

/// A folder with what is stored of it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderOverview {
    id: i32,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    message_count: i64,
    unread_count: i64,
    last_received_at: Option<Timestamp>,
}

#[derive(Serialize)]
pub struct AccountWithFolders {
    #[serde(flatten)]
    account: AccountOverview,
    folders: Vec<FolderOverview>,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserSyncLog {
    #[sqlx(flatten)]
    #[serde(flatten)]
    log: SyncLog,
    user_id: String,
    user_email: String,
    #[sqlx(flatten)]
    #[serde(skip)]
    servers: Servers,
}

/// One round of fetching the older messages of a folder.
#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSession {
    id: i32,
    account_id: i32,
    account_email: String,
    user_id: String,
    user_email: String,
    folder_id: Option<i32>,
    folder_name: Option<String>,
    sync_type: String,
    status: String,
    /// Whether it did not get to its end, but nothing was fetched for a while.
    #[sqlx(skip)]
    is_stalled: bool,
    synced_count: i32,
    total_estimate: Option<i32>,
    started_at: Option<Timestamp>,
    last_batch_at: Option<Timestamp>,
    completed_at: Option<Timestamp>,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserUpload {
    #[sqlx(flatten)]
    #[serde(flatten)]
    upload: Upload,
    user_id: String,
    user_email: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadSummary {
    count: i64,
    total_bytes: i64,
}

impl Servers {
    /// Leaves the servers out of what went wrong with them.
    fn hide_in(&self, message: &mut Option<String>) {
        let Some(shown) = message else {
            return;
        };
        let defaults = self.provider.parse::<Provider>().ok().map(Provider::servers);
        let defaults = defaults.iter().flat_map(|(imap, smtp)| [imap.host.as_str(), smtp.host.as_str()]);
        let chosen = [&self.imap_host, &self.smtp_host].into_iter().filter_map(|host| host.as_deref());
        *shown = text::past_failure_elsewhere(shown, defaults.chain(chosen));
    }
}

impl SyncSession {
    fn mark_stalled(&mut self, now: Timestamp) {
        let is_open = [SessionStatus::Running, SessionStatus::Paused]
            .into_iter()
            .any(|status| <&str>::from(status) == self.status);
        self.is_stalled = is_open && !is_active(self.last_batch_at, self.started_at, now);
    }
}

impl<S: Copy + Into<&'static str>> RecordFilter<S> {
    /// Applies to a table of records with the given name and time.
    fn apply(&self, records: &mut Conditions<'_>, table: &str, time: &str) {
        records.equals(&format!("{table}.account_id"), self.account_id);
        records.equals("account.user_id", self.user_id.clone());
        records.equals(&format!("{table}.status"), self.status.map(Into::into));
        records.equals(&format!("{table}.sync_type"), self.sync_type.map(<&'static str>::from));
        records.between(time, self.from, self.to.map(Timestamp::from));
    }
}

impl UploadFilter {
    fn apply(&self, uploads: &mut Conditions<'_>) {
        let days = self.older_than_days.map(|days| TimeDelta::days(days.into()));
        uploads.contains(&["upload.filename"], self.q.as_deref());
        uploads.equals("upload.user_id", self.user_id.clone());
        uploads.between("upload.created_at", None, days.map(|days| Timestamp::now() - days));
    }
}

/// The order of the latest record names the account as well, since the index is only read backwards then.
const ACCOUNT_COLUMNS: &str = "account.id, account.user_id, user.email AS user_email, account.provider, account.email, \
     account.imap_host, account.smtp_host, account.is_active, account.last_sync_at, account.last_sync_status, account.created_at, \
     (SELECT log.error_message FROM mail_sync_logs log WHERE log.account_id = account.id \
      ORDER BY log.account_id DESC, log.created_at DESC, log.id DESC LIMIT 1) AS last_error, \
     (SELECT COUNT(*) FROM mail_folders folder WHERE folder.account_id = account.id) AS folder_count, \
     (SELECT COUNT(*) FROM mail_messages message WHERE message.account_id = account.id) AS message_count";

impl Mail {
    async fn overviews(&self, paging: Paging, filter: impl Fn(&mut Conditions<'_>)) -> sqlx::Result<Page<AccountOverview>> {
        let listing = Listing {
            columns: ACCOUNT_COLUMNS,
            from: "mail_accounts account JOIN user ON user.id = account.user_id",
            order: &Order::Desc.by("account.created_at", "account.id"),
        };
        let mut found: Page<AccountOverview> = listing.page(&self.database, paging, filter).await?;
        for account in &mut found.items {
            account.servers.hide_in(&mut account.last_error);
        }
        Ok(found)
    }

    pub async fn all_accounts(&self, filter: AccountFilter) -> sqlx::Result<Page<AccountOverview>> {
        self.overviews(Paging::new(filter.page, filter.limit), |accounts| {
            accounts.contains(&["account.email", "user.email"], filter.q.as_deref());
            accounts.equals("account.user_id", filter.user_id.clone());
            accounts.equals("account.provider", filter.provider.map(<&'static str>::from));
            accounts.equals("account.is_active", filter.is_active);
            accounts.equals("account.last_sync_status", filter.last_sync_status.map(<&'static str>::from));
        })
        .await
    }

    pub async fn account_of_anyone(&self, id: i32) -> Result<AccountWithFolders> {
        let only = Paging::new(first_page(), 1);
        let (found, folders) = tokio::try_join!(
            self.overviews(only, |accounts| accounts.equals("account.id", Some(id))),
            self.counted_folders(id)
        )?;
        let account = found.items.into_iter().next().ok_or(AppError::MailAccountNotFound)?;
        Ok(AccountWithFolders { account, folders })
    }

    /// Counts what is stored, since folders remember what their mail server counted until they are synchronized.
    async fn counted_folders(&self, account_id: i32) -> sqlx::Result<Vec<FolderOverview>> {
        sqlx::query_as!(
            FolderOverview,
            r#"
            SELECT folder.id, folder.name, folder.type AS kind, COALESCE(everything.total, 0) AS "message_count!: i64",
                   COALESCE(unread.total, 0) AS "unread_count!: i64", everything.last_received_at AS "last_received_at: Timestamp"
            FROM mail_folders folder
            LEFT JOIN (
                SELECT folder_id, COUNT(*) AS total, MAX(received_at) AS last_received_at
                FROM mail_messages
                WHERE account_id = ?
                GROUP BY folder_id
            ) everything ON everything.folder_id = folder.id
            LEFT JOIN (
                SELECT /*+ INDEX(mail_messages idx_mail_messages_account_read) */ folder_id, COUNT(*) AS total
                FROM mail_messages
                WHERE account_id = ? AND is_read = 0
                GROUP BY folder_id
            ) unread ON unread.folder_id = folder.id
            WHERE folder.account_id = ?
            ORDER BY folder.remote_folder_id, folder.id
            "#,
            account_id,
            account_id,
            account_id
        )
        .fetch_all(&self.database)
        .await
    }

    /// Turns an account on or off. Accounts that are off are neither synchronized nor do they send anything.
    pub async fn switch_account(&self, id: i32, is_active: bool) -> Result<()> {
        let changed = sqlx::query!(
            "UPDATE mail_accounts SET is_active = ?, updated_at = ? WHERE id = ?",
            is_active,
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::MailAccountNotFound);
        }
        Ok(())
    }

    pub async fn all_sync_logs(&self, filter: RecordFilter<LogStatus>) -> sqlx::Result<Page<UserSyncLog>> {
        let (column, id) = LOG_ORDER;
        let listing = Listing {
            columns: &format!(
                "{LOG_COLUMNS}, account.user_id, user.email AS user_email, account.provider, account.imap_host, account.smtp_host"
            ),
            from: "mail_sync_logs log JOIN mail_accounts account ON account.id = log.account_id JOIN user ON user.id = account.user_id \
                   LEFT JOIN mail_folders folder ON folder.id = log.folder_id AND folder.account_id = log.account_id",
            order: &Order::Desc.by(column, id),
        };
        let paging = Paging::new(filter.page, filter.limit);
        let filter = |logs: &mut Conditions<'_>| filter.apply(logs, "log", column);
        let mut found: Page<UserSyncLog> = listing.page(&self.database, paging, filter).await?;
        for UserSyncLog { log, servers, .. } in &mut found.items {
            servers.hide_in(&mut log.error_message);
        }
        Ok(found)
    }

    pub async fn all_sync_sessions(&self, filter: RecordFilter<SessionStatus>) -> sqlx::Result<Page<SyncSession>> {
        const TIME: &str = "COALESCE(session.started_at, session.created_at)";
        let listing = Listing {
            columns: "session.id, session.account_id, account.email AS account_email, account.user_id, user.email AS user_email, \
                      session.folder_id, folder.name AS folder_name, session.sync_type, session.status, \
                      COALESCE(session.synced_count, 0) AS synced_count, session.total_estimate, session.started_at, \
                      session.last_batch_at, session.completed_at",
            from: "mail_sync_sessions session JOIN mail_accounts account ON account.id = session.account_id \
                   JOIN user ON user.id = account.user_id \
                   LEFT JOIN mail_folders folder ON folder.id = session.folder_id AND folder.account_id = session.account_id",
            order: &Order::Desc.by(TIME, "session.id"),
        };
        let paging = Paging::new(filter.page, filter.limit);
        let filter = |sessions: &mut Conditions<'_>| filter.apply(sessions, "session", TIME);
        let mut found: Page<SyncSession> = listing.page(&self.database, paging, filter).await?;
        let now = Timestamp::now();
        for session in &mut found.items {
            session.mark_stalled(now);
        }
        Ok(found)
    }

    pub async fn all_uploads(&self, filter: UploadFilter, order: UploadOrder) -> sqlx::Result<Page<UserUpload>> {
        let column = match order.sort {
            UploadSort::CreatedAt => "upload.created_at",
            UploadSort::Size => "upload.size_bytes",
        };
        let listing = Listing {
            columns: &format!("{UPLOAD_COLUMNS}, upload.user_id, user.email AS user_email"),
            from: "mail_uploads upload JOIN user ON user.id = upload.user_id",
            order: &order.order.by(column, "upload.id"),
        };
        let paging = Paging::new(order.page, order.limit);
        listing.page(&self.database, paging, |uploads| filter.apply(uploads)).await
    }

    pub async fn summarize_uploads(&self, filter: UploadFilter) -> sqlx::Result<UploadSummary> {
        let listing = Listing {
            columns: "CAST(COALESCE(SUM(upload.size_bytes), 0) AS SIGNED)",
            from: "mail_uploads upload",
            order: "NULL",
        };
        let only = Paging::new(first_page(), 1);
        let (sums, count): (Vec<(i64,)>, _) = listing.fetch(&self.database, only, |uploads| filter.apply(uploads)).await?;
        Ok(UploadSummary {
            count,
            total_bytes: sums.first().map_or(0, |(bytes,)| *bytes),
        })
    }

    pub async fn delete_upload_of_anyone(&self, id: i32) -> Result<()> {
        self.delete_upload_of(None, id).await
    }
}
