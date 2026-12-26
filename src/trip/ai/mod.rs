//! Answers questions about trips and proposes changes to them, with the keys that users have for the services of others.

mod conversation;
mod failure;
mod key;
mod proposal;
mod provider;
mod runner;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;

use std::{str::FromStr, sync::Arc, time::Duration};

use moka::sync::Cache;
use serde::Serialize;
use tokio::sync::Semaphore;

use super::input::{Checked, Fields, INVALID};
use key::{KeyCipher, KnownModels};

pub use conversation::{Conversation, NewJob, QueuedJob};
pub use key::{KeyStatus, NewKey};
pub use proposal::{Applied, Decided, Decision};
pub use provider::Model;
#[cfg(test)]
pub use runner::JobOutcome;
pub use runner::RetriedJob;

/// How many questions one server asks at the same time.
const MAX_RUNNING: usize = 2;
const MODELS_KEPT_FOR: Duration = Duration::from_mins(10);
const MAX_KNOWN_LISTS: u64 = 1000;

/// A service that answers questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, sqlx::Type, strum::EnumString, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Provider {
    OpenAi,
    Anthropic,
    Ollama,
}

/// How much a model thinks before it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type, strum::EnumString)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
}

/// What a user wants from a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type, strum::EnumString)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum JobKind {
    Question,
    Proposal,
}

/// What the application needs to work with models.
pub struct Assistant {
    /// Missing when no key can be stored or read.
    cipher: Option<KeyCipher>,
    models: Cache<(String, Provider), KnownModels>,
    turns: Semaphore,
}

impl Assistant {
    pub fn new(encryption_key: Option<&str>) -> Arc<Self> {
        let cipher = encryption_key.and_then(KeyCipher::new);
        if encryption_key.is_some() && cipher.is_none() {
            tracing::warn!("TRIP_APP_ENCRYPTION_KEY cannot be used, so the AI of the trips is off");
        }
        Arc::new(Self {
            cipher,
            models: Cache::builder().max_capacity(MAX_KNOWN_LISTS).time_to_live(MODELS_KEPT_FOR).build(),
            turns: Semaphore::new(MAX_RUNNING),
        })
    }
}

/// Reads one of several words from a body.
fn word<T: FromStr>(fields: Fields<'_>, name: &str) -> Checked<T> {
    let word = fields.get(name).and_then(|value| value.as_str()?.parse().ok());
    word.ok_or(INVALID)
}
