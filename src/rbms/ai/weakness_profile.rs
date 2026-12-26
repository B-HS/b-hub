//! The weaknesses of a player in the last 90 days, which are kept until the plays that they come from change. No AI is asked for them.
//! Bundle S11b writes this.

use serde_json::Value;

use crate::rbms::{
    Rbms,
    analysis::{
        record::Record,
        weakness_profile::{Measurement, WeaknessProfile},
    },
    error::{RbmsError, Result},
};

/// A profile and what it was made from, for whoever has to name it later.
#[derive(Debug)]
pub struct CurrentProfile {
    pub profile: WeaknessProfile,
    pub fingerprint: String,
    pub computed_at: i64,
}

impl Rbms {
    #[allow(clippy::unused_async, reason = "bundle S11b reads the database here")]
    pub async fn weakness_profile(&self, _account_id: &str) -> Result<CurrentProfile> {
        Err(RbmsError::unwritten())
    }

    /// Measures some of the keys of a profile in the plays since then, in milliseconds. One without enough plays has no value.
    #[allow(clippy::unused_async, reason = "bundle S11b reads the database here")]
    pub async fn measure_weaknesses(&self, _account_id: &str, _since: i64, _keys: &[&str]) -> Result<Record<String, Option<Measurement>>> {
        Err(RbmsError::unwritten())
    }
}

/// What the AI is told of a profile.
pub fn profile_digest(_profile: &WeaknessProfile) -> Result<Value> {
    Err(RbmsError::unwritten())
}
