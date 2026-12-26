//! How good players are, by their best results on the charts of a difficulty table. Bundle S3 writes this.

use std::collections::HashMap;

use super::{Rbms, error::Result};

/// The points of a player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RankPoints {
    /// Also counts what was played with an automatic turntable.
    pub total: f64,
    pub normal: f64,
}

/// The points of everybody, which are kept for a minute and only calculated once at a time.
#[derive(Clone, Default)]
pub struct Ratings {}

impl Rbms {
    /// The points of accounts by their id. Those without a result are missing, and until this is written that is everybody.
    #[allow(clippy::unused_async, reason = "bundle S3 reads the database here")]
    pub async fn rank_points_of(&self, _account_ids: &[&str]) -> Result<HashMap<String, RankPoints>> {
        Ok(HashMap::new())
    }

    /// The points of everybody who has a result.
    #[allow(clippy::unused_async, reason = "bundle S3 reads the database here")]
    pub async fn rank_points(&self) -> Result<HashMap<String, RankPoints>> {
        Ok(HashMap::new())
    }
}
