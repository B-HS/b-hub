mod account;
mod action;
mod admin;
mod attachment;
mod connect;
mod draft;
mod folder;
mod folder_name;
mod gmail;
mod imap;
mod imap_stream;
mod mailbox;
mod message;
mod outgoing;
mod remote;
mod saving;
mod sending;
mod server;
mod sync;
mod sync_log;
mod text;
mod upload;

use std::{sync::Arc, time::Duration};

use moka::sync::Cache;
use sqlx::MySqlPool;
use tokio::sync::Semaphore;

use crate::{
    PublicUrl,
    auth::ProviderCredentials,
    background::Background,
    cipher::Cipher,
    console::Console,
    drive::Drive,
    error::{AppError, Result},
    outbound::Outbound,
    storage::Storage,
};

pub use account::{AccountChanges, AccountDetail, AccountOrder, ConnectionChanges, MailAccount, NewAccount, ProviderOption, TestResult};
pub use action::{FlagChange, MessageSelection, Move, Outcome, ReadScope};
pub use admin::{
    AccountFilter, AccountOverview, AccountWithFolders, RecordFilter, SessionStatus, SyncSession, UploadFilter, UploadOrder, UploadSummary,
    UserSyncLog, UserUpload,
};
pub use draft::{Draft, DraftChanges, NewDraft};
pub use folder::Folder;
pub use message::{Message, MessageFilter, MessageSummary, Sender};
pub use remote::EmailAddress;
pub use sending::{Forwarding, NewMail, Reply, Sent};
pub use sync::{HistoricalSync, HistoricalSyncRequest, SyncRequest, SyncStart, SyncSummary};
pub use sync_log::{LogStatus, OwnLogFilter, SyncLog};
pub use text::from_html as text_of_html;
pub use upload::{MAX_FILE_BYTES, OwnUpload, StoredUpload, UploadPage, UploadedFile};

/// How long the hub remembers that a user has tried out accounts, which is longer than any test takes.
const TESTS_LIFETIME: Duration = Duration::from_mins(10);

/// Reads and writes the mailboxes that users have connected.
#[derive(Clone)]
pub struct Mail {
    database: MySqlPool,
    background: Background,
    outbound: Outbound,
    storage: Storage,
    /// Shared, because every request copies the state of the hub.
    drive: Arc<Drive>,
    google: Option<Arc<ProviderCredentials>>,
    /// Missing when no secret is configured, in which case only Gmail accounts can be connected.
    cipher: Option<Cipher>,
    state_secret: Arc<str>,
    public_url: PublicUrl,
    console: Console,
    /// Limits how many accounts each user tries out at the same time.
    tests: Cache<String, Arc<Semaphore>>,
    /// Whose turn it is to save the files of new messages.
    saving: Arc<Semaphore>,
}

pub struct MailConfig<'a> {
    pub google: Option<ProviderCredentials>,
    /// Encrypts the passwords of mail accounts.
    pub encryption_secret: Option<&'a str>,
    /// Signs the state of connections that users are about to permit.
    pub state_secret: &'a str,
    pub public_url: PublicUrl,
    pub console: Console,
}

impl Mail {
    pub fn new(
        database: MySqlPool,
        background: Background,
        outbound: Outbound,
        storage: Storage,
        drive: Drive,
        config: MailConfig<'_>,
    ) -> Self {
        Self {
            database,
            background,
            outbound,
            storage,
            drive: Arc::new(drive),
            google: config.google.map(Arc::new),
            cipher: config.encryption_secret.map(Cipher::new),
            state_secret: config.state_secret.into(),
            public_url: config.public_url,
            console: config.console,
            tests: Cache::builder().time_to_idle(TESTS_LIFETIME).build(),
            saving: Arc::new(Semaphore::new(1)),
        }
    }

    /// Whether Gmail accounts can be connected.
    pub fn is_google_configured(&self) -> bool {
        self.google.is_some()
    }

    fn cipher(&self) -> Result<&Cipher> {
        self.cipher.as_ref().ok_or(AppError::ServiceNotConfigured)
    }
}
