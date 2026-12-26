//! What the AI services make of the records of players, who bring their own keys. `docs/memory/rbms.md` tells how to write a feature.
//!
//! Nothing here depends on what a feature is about. Those that read scores are in `record`, and those that read single plays in `play`.

mod credential;
#[allow(dead_code, reason = "the features are not written yet")]
mod feature;
mod play;
#[allow(dead_code, reason = "the features are not written yet")]
mod prompt;
mod provider;
pub mod record;
mod secret_box;
mod setting;
mod shape;
#[cfg(test)]
mod shared_tests;
#[allow(dead_code, reason = "the features are not written yet")]
mod table_progress;
#[cfg(test)]
pub mod testing;
mod usage;
#[allow(dead_code, reason = "the features are not written yet")]
mod weakness_profile;

use std::sync::Arc;

use sqlx::MySqlPool;

use super::RbmsConfig;
use crate::{background::Background, outbound::Outbound, services::Services};

pub use credential::{Credential, forget_all, not_found as no_credential};
#[allow(unused_imports, reason = "the features are not written yet")]
pub use feature::{Effort, Feature, Interpretation, Output, Subject, hash_input, not_enough_data};
pub use play::{CompareQuery, Shown};
#[allow(unused_imports, reason = "the features are not written yet")]
pub use prompt::{ASSIST_GRADE_RULE, DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Language, clean_line, cut_text, digest_keys, fits_line};
pub use provider::{Model, Provider};
pub use setting::{OperatorLimits, UserSetting};
#[allow(unused_imports, reason = "the features are not written yet")]
pub use shape::Shape;
#[allow(unused_imports, reason = "the features are not written yet")]
pub use table_progress::{ChartTags, LevelProgress, LevelSummary};
pub use usage::Summary;
#[allow(unused_imports, reason = "the features are not written yet")]
pub use weakness_profile::{CurrentProfile, profile_digest};

use secret_box::{NoKeys, SecretBox};

/// The keys, limits and answers of all players, and the way to the services.
#[derive(Clone)]
pub struct Ai {
    database: MySqlPool,
    outbound: Outbound,
    background: Background,
    /// Or why nobody can store a key.
    secrets: Arc<Result<SecretBox, NoKeys>>,
}

impl Ai {
    pub fn new(services: &Services, config: &RbmsConfig) -> Self {
        let secrets = SecretBox::new(config.ai_credential_keks.as_deref(), config.ai_credential_kek_current.as_deref());
        if let Err(NoKeys::Invalid) = secrets {
            tracing::warn!("the keys that wrap those for the AI services cannot be used");
        }
        Self {
            database: services.database.clone(),
            outbound: services.outbound.clone(),
            background: services.background.clone(),
            secrets: Arc::new(secrets),
        }
    }
}
