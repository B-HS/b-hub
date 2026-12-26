//! How far a player has come in the difficulty table that comes with the server. The AI looks at no other table. Bundle S11a writes this.

use std::collections::HashMap;

use serde::Serialize;

use crate::rbms::{
    Rbms,
    analysis::record::Record,
    error::{RbmsError, Result},
};

/// A level as the features tell the AI and the pages about it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LevelProgress {
    pub key: String,
    pub level: String,
    pub charts: u32,
    pub played: u32,
    pub cleared: u32,
    pub hard_or_better: u32,
    pub clear_rate: f64,
}

/// The levels that have charts, in the order of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelSummary {
    pub levels: Vec<LevelProgress>,
    /// The place of the level to challenge next.
    pub frontier: Option<usize>,
}

/// The share that every tag has in the notes of a chart.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartTags {
    pub shares: Record<String, f64>,
    /// Whether the chart was looked at by an older version of the analysis.
    pub is_stale: bool,
}

impl Rbms {
    #[allow(clippy::unused_async, reason = "bundle S11a reads the database here")]
    pub async fn level_summary(&self, _account_id: &str) -> Result<LevelSummary> {
        Err(RbmsError::unwritten())
    }

    /// The tags of the charts that somebody has uploaded the pattern of, by their MD5.
    #[allow(clippy::unused_async, reason = "bundle S11a reads the database here")]
    pub async fn chart_tags(&self, _md5s: &[&str]) -> Result<HashMap<String, ChartTags>> {
        Err(RbmsError::unwritten())
    }

    /// The symbol of the table and the level that a chart has there, such as `★12`.
    #[allow(clippy::unused_self, reason = "bundle S11a looks into the table here")]
    pub fn level_label(&self, _md5: &str) -> Result<Option<String>> {
        Err(RbmsError::unwritten())
    }
}
