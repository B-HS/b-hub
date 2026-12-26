//! What the game sends about a run, and what somebody asks about the results. The original server decides what is accepted.

use garde::Validate;
use serde::{Deserialize, Deserializer};
use serde_json::Number;

use super::{
    play::{Arrangement, Gauge, Judge, Lamp},
    value::{
        Count, Cut, Extra, Hex, Object, Seed, deserialize_object, deserialize_optional_text_integer, deserialize_single,
        deserialize_text_flag, deserialize_text_integer, deserialize_trimmed,
    },
};
use crate::{
    extract::Reason,
    javascript::number::{deserialize_integer, integer},
};

const MAX_LEVEL: i64 = 1000;
const MAX_REPLAY_ID_LENGTH: usize = 36;
const MAX_MODE_LENGTH: usize = 16;
const DEFAULT_LIMIT: u32 = 50;

/// The hashes that a client knows a chart by.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ChartId {
    #[serde(default)]
    pub md5: Hex<32>,
    #[serde(default)]
    pub sha256: Hex<64>,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct ScoreSubmission {
    #[serde(default = "first_version", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1))]
    pub api_version: i64,
    pub chart: Object<SubmittedChart>,
    #[serde(deserialize_with = "deserialize_object")]
    pub player: PlayerId,
    #[serde(default)]
    pub mode: Cut<16>,
    pub clear: Lamp,
    /// Zero means that the server works it out, as with all other numbers here.
    pub ex_score: Count,
    #[serde(default)]
    pub max_ex_score: Count,
    #[serde(deserialize_with = "deserialize_object")]
    pub judge: Judge,
    #[serde(default)]
    pub max_combo: Count,
    #[serde(default)]
    pub total_notes: Count,
    #[serde(default)]
    pub passnotes: Count,
    #[serde(default)]
    pub minbp: Count,
    #[serde(default, deserialize_with = "deserialize_single")]
    pub gauge_value: f64,
    #[serde(deserialize_with = "deserialize_object")]
    pub options: PlayOptions,
    /// In milliseconds.
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 0))]
    pub played_at: i64,
    #[serde(default)]
    pub client: Cut<64>,
    #[garde(custom(check_replay_id))]
    pub replay_id: Option<String>,
    #[serde(default)]
    pub seed: Seed,
    #[serde(default)]
    pub judge_algorithm: Cut<16>,
    #[serde(default)]
    pub rule: Cut<16>,
    #[serde(default)]
    pub skin: Cut<64>,
    pub client_build_sha256: Option<Hex<64>>,
    pub client_platform: Option<Cut<32>>,
    #[serde(default)]
    pub extra: Extra,
}

#[derive(Debug, Deserialize)]
pub struct SubmittedChart {
    #[serde(default)]
    pub md5: Hex<32>,
    #[serde(default)]
    pub sha256: Hex<64>,
    #[serde(default, deserialize_with = "deserialize_trimmed")]
    pub title: Cut<255>,
    #[serde(default, deserialize_with = "deserialize_trimmed")]
    pub artist: Cut<255>,
    #[serde(default, deserialize_with = "deserialize_level")]
    pub level: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct PlayerId {
    pub id: String,
}

#[derive(Debug, Deserialize)]
pub struct PlayOptions {
    pub gauge: Gauge,
    pub random: Arrangement,
    pub random_p2: Option<Arrangement>,
    pub scratch_auto: bool,
    #[serde(deserialize_with = "deserialize_integer")]
    pub lntype: i32,
    pub input_device: Cut<32>,
    /// What helped the player, by names that the game makes up.
    pub assist: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_integer")]
    pub option: i64,
    #[serde(default, deserialize_with = "deserialize_integer")]
    pub judge_rate: i32,
    #[serde(default, deserialize_with = "deserialize_integer")]
    pub offset_ms: i32,
    #[serde(default)]
    pub constant: bool,
    #[serde(default)]
    pub hispeed: f64,
    #[serde(default, deserialize_with = "deserialize_single")]
    pub lift: f64,
    #[serde(default, deserialize_with = "deserialize_single")]
    pub lane_cover: f64,
    #[serde(default)]
    pub total_override: f64,
    #[serde(default)]
    pub autoplay: bool,
    #[serde(default)]
    pub auto_offset: bool,
    #[serde(default)]
    pub scratch_left: bool,
    #[serde(default)]
    pub green_number: f64,
}

/// Which results of a chart or a course to list.
#[derive(Debug, Deserialize, Validate)]
pub struct RankingQuery {
    #[serde(default = "default_limit", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 500))]
    pub limit: u32,
    #[serde(default = "first_page", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1))]
    pub page: u64,
    /// Lists only this player and their rivals.
    #[garde(skip)]
    pub rival_of: Option<String>,
    /// Lists only those whose best result was played with this kind of long notes.
    #[serde(default, deserialize_with = "deserialize_optional_text_integer")]
    #[garde(inner(range(min = 0, max = 2)))]
    pub lnmode: Option<i32>,
    #[serde(default, deserialize_with = "deserialize_text_flag")]
    #[garde(skip)]
    pub include_scratch_auto: bool,
}

/// Whose best result to show.
#[derive(Debug, Deserialize, Validate)]
pub struct BestQuery {
    #[garde(length(min = 1))]
    pub player: String,
    #[serde(default, deserialize_with = "deserialize_optional_text_integer")]
    #[garde(inner(range(min = 0, max = 2)))]
    pub lnmode: Option<i32>,
    #[serde(default, deserialize_with = "deserialize_text_flag")]
    #[garde(skip)]
    pub include_scratch_auto: bool,
}

/// Which runs of a player to list.
#[derive(Debug, Deserialize, Validate)]
pub struct HistoryQuery {
    /// In milliseconds.
    #[serde(default, deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 0))]
    pub since: i64,
    #[garde(custom(check_mode))]
    pub mode: Option<String>,
    #[serde(default = "default_limit", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 100))]
    pub limit: u32,
    #[serde(default = "first_page", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1))]
    pub page: u64,
}

pub const fn first_version() -> i64 {
    1
}

const fn first_page() -> u64 {
    1
}

const fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

/// How many rows come before a page.
pub fn offset(page: u64, limit: u32) -> u64 {
    (page - 1).saturating_mul(limit.into())
}

/// Charts can have any level. One that cannot be stored is left out.
fn deserialize_level<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i32>, D::Error> {
    let level = Option::<Number>::deserialize(deserializer)?;
    let level = level.as_ref().and_then(integer).filter(|level| (0..=MAX_LEVEL).contains(level));
    Ok(level.and_then(|level| level.try_into().ok()))
}

/// Refuses a text with more characters than this. Like the original server, this counts an emoji once.
pub fn check_length(text: Option<&str>, max: usize) -> garde::Result {
    if text.is_some_and(|text| text.chars().count() > max) {
        Err(Reason::TooLong.with_limit(max))
    } else {
        Ok(())
    }
}

#[allow(clippy::ref_option, reason = "garde passes fields like this")]
pub fn check_replay_id(id: &Option<String>, (): &()) -> garde::Result {
    check_length(id.as_deref(), MAX_REPLAY_ID_LENGTH)
}

#[allow(clippy::ref_option, reason = "garde passes fields like this")]
fn check_mode(mode: &Option<String>, (): &()) -> garde::Result {
    check_length(mode.as_deref(), MAX_MODE_LENGTH)
}
