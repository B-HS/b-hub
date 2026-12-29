mod admin;
mod attachment;
mod chat;
mod codex;
mod connection;
mod model;
mod prompt;
mod provider;
mod session;
mod stream;

use std::sync::Arc;

use moka::sync::Cache;
use sqlx::MySqlPool;
use tokio::sync::Mutex;

use crate::{
    background::Background,
    cipher::Cipher,
    error::{AppError, Result},
    logs::Logs,
    outbound::Outbound,
    storage::Storage,
};

pub use admin::{ConnectionQuery, OwnedConnection, PromptOverview, PromptQuery, SessionOverview, SessionQuery};
pub use attachment::{StoredAttachment, UploadedImage};
pub use chat::{Answer, ChatEvent, NewCompletion, NewMessage};
pub use connection::{Connection, ConnectionChanges, NewConnection, NewStatus};
pub use model::Model;
pub use prompt::{NewPrompt, Prompt, PromptChanges, PromptFilter};
pub use provider::{ChatMessage, ProviderName, Question, Role};
pub use session::{Message, NewSession, Session, SessionChanges, SessionFilter};

const MAX_RENEWAL_LOCKS: u64 = 1000;

/// Talks to language models with the credentials that users have stored.
#[derive(Clone)]
pub struct Ai {
    database: MySqlPool,
    background: Background,
    outbound: Outbound,
    storage: Storage,
    logs: Logs,
    /// Missing when no secret is configured, in which case nothing can be connected.
    cipher: Option<Cipher>,
    /// Makes sure that the token of a connection is renewed once, because every renewal invalidates the last one.
    renewals: Cache<i32, Arc<Mutex<()>>>,
}

impl Ai {
    pub fn new(
        database: MySqlPool,
        background: Background,
        outbound: Outbound,
        storage: Storage,
        logs: Logs,
        secret: Option<&str>,
    ) -> Self {
        Self {
            database,
            background,
            outbound,
            storage,
            logs,
            cipher: secret.map(Cipher::new),
            renewals: Cache::new(MAX_RENEWAL_LOCKS),
        }
    }

    /// Whether credentials can be stored.
    pub fn is_configured(&self) -> bool {
        self.cipher.is_some()
    }

    fn cipher(&self) -> Result<&Cipher> {
        self.cipher.as_ref().ok_or(AppError::ServiceNotConfigured)
    }
}
