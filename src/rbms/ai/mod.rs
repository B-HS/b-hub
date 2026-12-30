//! What the AI services make of the records of players, who bring their own keys. `docs/memory/rbms.md` tells how to write a feature.
//!
//! Nothing here depends on what a feature is about. Those that read scores are in `record`, and those that read single plays in `play`.

mod credential;
mod feature;
mod play;
mod prompt;
mod provider;
pub mod record;
mod secret_box;
mod setting;
mod shape;
#[cfg(test)]
mod shared_tests;
mod table_progress;
#[cfg(test)]
pub mod testing;
mod usage;
mod weakness_profile;

use std::sync::Arc;

use sqlx::MySqlPool;

use super::RbmsConfig;
use crate::{ai::Keys, background::Background, outbound::Outbound, services::Services};

pub use credential::{Credential, forget_all, not_found as no_credential};
pub use feature::{Effort, Feature, Interpretation, Notice, Output, Subject, hash_input, not_enough_data};
pub use play::CompareQuery;
pub use prompt::{ASSIST_GRADE_RULE, DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Language, clean_line, cut_text, digest_keys, fits_line};
pub use provider::{Model, Provider};
pub use setting::{OperatorLimits, UserSetting};
pub use shape::Shape;
pub use table_progress::{ChartTags, LevelProgress, LevelSummary};
pub use usage::Summary;
pub use weakness_profile::{CurrentProfile, profile_digest};

use secret_box::{NoKeys, SecretBox};

/// The keys, limits and answers of all players, and the way to the services.
#[derive(Clone)]
pub struct Ai {
    database: MySqlPool,
    outbound: Outbound,
    background: Background,
    keys: Keys,
    /// Reads the keys that were stored here before, or why that is impossible.
    former: Arc<Result<SecretBox, NoKeys>>,
}

impl Ai {
    pub fn new(services: &Services, config: &RbmsConfig) -> Self {
        let former = SecretBox::new(config.ai_credential_keks.as_deref(), config.ai_credential_kek_current.as_deref());
        if let Err(NoKeys::Invalid) = former {
            tracing::warn!("the keys that rbms has stored itself stay unread, because those that wrap them cannot be used");
        }
        Self {
            database: services.database.clone(),
            outbound: services.outbound.clone(),
            background: services.background.clone(),
            keys: services.ai_keys.clone(),
            former: Arc::new(former),
        }
    }
}
