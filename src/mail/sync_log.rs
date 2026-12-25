//! The records that synchronizations leave.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{Mail, text};
use crate::{
    error::Result,
    listing::{Listing, Order, Paging, first_page},
    response::Page,
    time::Timestamp,
};

/// The columns of a [`SyncLog`].
pub const LOG_COLUMNS: &str = "log.id, log.account_id, account.email AS account_email, log.folder_id, folder.name AS folder_name, \
     log.sync_type, log.status, log.messages_added, log.messages_updated, log.messages_deleted, log.duration_ms, log.error_message, \
     log.started_at, log.completed_at, log.created_at";
/// The latest records come first.
pub const LOG_ORDER: (&str, &str) = ("log.created_at", "log.id");
/// Records are read in bulk, so there are more on a page than of other things.
pub const MAX_RECORDS: u32 = 200;
const DEFAULT_RECORDS: u32 = 30;

pub fn default_records() -> u32 {
    DEFAULT_RECORDS
}

/// How far a synchronization has got.
#[derive(Clone, Copy, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum LogStatus {
    Running,
    Success,
    Error,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLog {
    id: i32,
    account_id: i32,
    account_email: String,
    /// Missing when all folders were synchronized.
    folder_id: Option<i32>,
    folder_name: Option<String>,
    sync_type: String,
    status: String,
    messages_added: Option<i32>,
    messages_updated: Option<i32>,
    messages_deleted: Option<i32>,
    duration_ms: Option<i32>,
    pub error_message: Option<String>,
    started_at: Option<Timestamp>,
    completed_at: Option<Timestamp>,
    created_at: Timestamp,
}

/// Which of the own records to list.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct OwnLogFilter {
    #[garde(inner(range(min = 1)))]
    account_id: Option<i32>,
    status: Option<LogStatus>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_records")]
    #[garde(range(min = 1, max = MAX_RECORDS))]
    limit: u32,
}

impl Mail {
    /// Lists how the accounts of a user were synchronized.
    pub async fn sync_logs(&self, user_id: &str, filter: OwnLogFilter) -> Result<Page<SyncLog>> {
        if let Some(id) = filter.account_id {
            self.require_account(id, user_id).await?;
        }
        let (column, id) = LOG_ORDER;
        let listing = Listing {
            columns: LOG_COLUMNS,
            from: "mail_sync_logs log JOIN mail_accounts account ON account.id = log.account_id \
                   LEFT JOIN mail_folders folder ON folder.id = log.folder_id AND folder.account_id = log.account_id",
            order: &Order::Desc.by(column, id),
        };
        let paging = Paging::new(filter.page, filter.limit);
        let mut found: Page<SyncLog> = listing
            .page(&self.database, paging, |logs| {
                logs.equals("account.user_id", Some(user_id.to_owned()));
                logs.equals("log.account_id", filter.account_id);
                logs.equals("log.status", filter.status.map(<&'static str>::from));
            })
            .await?;
        for log in &mut found.items {
            log.error_message = log.error_message.as_deref().map(text::past_failure);
        }
        Ok(found)
    }
}
