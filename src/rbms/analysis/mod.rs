//! What the server works out from how charts were played: patterns, the summary of a play, and the weaknesses of a player.
//!
//! Nothing here reads a database. Stored summaries and features of the original have to be repeated to the last digit, so the order
//! of additions and the places of roundings are those of the original.

pub mod bp_runs;
pub mod chart_features;
pub mod constants;
pub mod gauge;
pub mod local_density;
pub mod number;
pub mod pattern_tags;
pub mod play_cells;
pub mod play_metrics;
pub mod profile_stats;
pub mod record;
pub mod sample;
pub mod tag_combos;
pub mod trace_analysis;
pub mod training_kinds;
pub mod weakness_key;
pub mod weakness_profile;

#[cfg(test)]
mod tests;

use serde::Serialize;

use crate::javascript::json;

/// Writes a result the way the original stored it, where `2.0` is `2`.
pub fn to_json<T: Serialize>(result: &T) -> serde_json::Result<String> {
    Ok(json::to_string(&serde_json::to_value(result)?))
}
