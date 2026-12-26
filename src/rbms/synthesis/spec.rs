use chrono::DateTime;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    kind::PatternKind,
    plan::CorrectedPlan,
    timing::{BEATS_PER_MEASURE, MEASURE_TICKS, SECONDS_PER_MINUTE},
};
use crate::javascript::{json, number::round};

/// Goes up with every change that moves a note or a byte, because the same specification has to give the same chart.
pub const GENERATOR_VERSION: u32 = 3;

pub const WARMUP_KEY: &str = "warmup";
pub const MIN_NPS: f64 = 2.0;
pub const MAX_NPS: f64 = 60.0;
pub const MAX_REST_NPS: f64 = 3.0;
/// The most notes in a row that gained keys.
pub const MAX_FILLED_ROW_NOTES: usize = 3;
pub const BURST_HIGH: f64 = 1.6;
/// How many beats a note is held.
pub const HOLD_BEATS: u32 = 2;
/// A trill of eight rows is followed by an empty cell, so that two of them do not read as one.
const TRILL_FILL: f64 = 8.0 / 9.0;

const ID_PREFIX: &str = "tc_";
const SHORT_ID_LENGTH: usize = 8;

/// Which keys a section leans on.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneHint {
    All,
    Left,
    Right,
    Center,
    Wide,
    Adjacent,
}

/// How the density moves over the minute.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Flat,
    Rising,
    Dip,
    FrontDip,
}

/// How hard a chart is for its player.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Intensity {
    Build,
    Push,
    Over,
}

impl Intensity {
    fn title(self) -> &'static str {
        match self {
            Self::Build => "BUILD",
            Self::Push => "PUSH",
            Self::Over => "OVER",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionField {
    FocusKey,
    Kind,
    BaseBpm,
    BpmRatio,
    Weight,
    Measures,
    TargetNps,
    ChordSize,
    ScratchRatio,
    LnRatio,
    Level,
    ChordFill,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
pub enum CorrectionValue {
    Number(f64),
    Text(String),
}

impl From<f64> for CorrectionValue {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<PatternKind> for CorrectionValue {
    fn from(kind: PatternKind) -> Self {
        Self::Text(<&str>::from(kind).to_owned())
    }
}

/// A value that the server changed.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Correction {
    /// The number of the section in the plan as it was asked for, or nothing for the whole chart.
    pub section: Option<u32>,
    pub field: CorrectionField,
    pub from: Option<CorrectionValue>,
    pub to: Option<CorrectionValue>,
}

/// A section before its notes are laid.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SectionPlan {
    pub index: u32,
    pub focus_key: String,
    pub kind: PatternKind,
    pub lane_hint: LaneHint,
    pub chord_size: u32,
    pub scratch_ratio: f64,
    pub ln_ratio: f64,
    pub bpm: f64,
    pub measure_from: u32,
    pub measure_count: u32,
    pub intent: String,
}

/// How many cells pass in a second when a measure has so many.
pub fn cells_per_second(grid: u32, bpm: f64) -> f64 {
    (f64::from(grid) * bpm) / (BEATS_PER_MEASURE * SECONDS_PER_MINUTE)
}

impl SectionPlan {
    /// The density of a chart is measured without its warm-up.
    pub fn is_warmup(&self) -> bool {
        self.focus_key == WARMUP_KEY
    }

    pub fn start_tick(&self) -> u32 {
        self.measure_from * MEASURE_TICKS
    }

    pub fn end_tick(&self) -> u32 {
        (self.measure_from + self.measure_count) * MEASURE_TICKS
    }

    /// How many notes a row has on average.
    pub fn notes_per_row(&self) -> f64 {
        match self.kind {
            PatternKind::ChordStream | PatternKind::ChordJack => f64::from(self.chord_size),
            PatternKind::ScratchSolo | PatternKind::ScratchRun => 1.0,
            PatternKind::ScratchMixed | PatternKind::LnRelease => 2.0,
            _ => 1.0 + self.scratch_ratio,
        }
    }

    /// The notes in a second that are laid besides the rows.
    pub fn extra_nps(&self) -> f64 {
        match self.kind {
            PatternKind::LnHold => self.bpm / SECONDS_PER_MINUTE / f64::from(HOLD_BEATS),
            _ => 0.0,
        }
    }

    /// Which part of its cells a section can use.
    pub fn run_fill(&self) -> f64 {
        if self.kind == PatternKind::Trill { TRILL_FILL } else { 1.0 }
    }

    /// The density with a row on every cell of the finest grid.
    pub fn max_nps(&self) -> f64 {
        if self.kind == PatternKind::Rest {
            return MAX_REST_NPS;
        }
        let finest = *self.kind.grids().last().expect("every kind has a grid");
        let cells = cells_per_second(finest, self.bpm) * self.run_fill();
        let peak = if self.kind == PatternKind::Burst { BURST_HIGH } else { 1.0 };
        let rows = (cells * self.notes_per_row()) / peak;
        MAX_NPS.min(rows + self.extra_nps())
    }

    /// Like [`SectionPlan::max_nps`], but with the keys that rows can gain.
    pub fn filled_max_nps(&self) -> f64 {
        let max_nps = self.max_nps();
        if !self.kind.gains_chords() {
            return max_nps;
        }
        let filled = MAX_FILLED_ROW_NOTES as f64 + self.scratch_ratio;
        MAX_NPS.min((max_nps * filled) / self.notes_per_row())
    }
}

/// The density that a chart is held to. The unit is the 90th percentile of the notes in a second, taken over two seconds.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PlanBounds {
    pub limit_nps: f64,
    pub p90_min: f64,
    pub p90_max: f64,
    pub level: f64,
    pub p90_target: f64,
    pub shape: Shape,
}

/// What a chart is made of. The seed decides everything that is random.
#[derive(Clone, Debug)]
pub struct SpecInput {
    pub generator_version: u32,
    pub seed: u32,
    pub base_bpm: u32,
    pub title: String,
    pub subtitle: String,
    pub bounds: PlanBounds,
    pub sections: Vec<SectionPlan>,
    pub corrections: Vec<Correction>,
}

/// A section with what was laid. Times are in microseconds.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Section {
    #[serde(flatten)]
    pub plan: SectionPlan,
    pub target_nps: f64,
    pub from_us: i64,
    pub to_us: i64,
    /// The finest grid that a measure uses.
    pub grid: u32,
    pub actual_nps: f64,
    /// The rows in a second. The first generator did not store them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_rps: Option<f64>,
    pub notes: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SpecBounds {
    #[serde(flatten)]
    pub plan: PlanBounds,
    pub mean_nps: f64,
    pub noise_seed: u32,
}

/// What is stored of a chart besides its bytes. Whole numbers only look like those of the original server when this is written with
/// [`json::to_string`].
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Spec {
    pub generator_version: u32,
    pub seed: u32,
    pub base_bpm: u32,
    pub title: String,
    pub subtitle: String,
    pub play_level: u32,
    /// The first generator did not have any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<SpecBounds>,
    pub sections: Vec<Section>,
    pub corrections: Vec<Correction>,
}

/// Who a chart is made for, and when.
#[derive(Clone, Copy, Debug)]
pub struct NewChart<'a> {
    pub id: &'a str,
    pub account_id: &'a str,
    /// In milliseconds.
    pub created_at: i64,
    pub intensity: Intensity,
}

impl SpecInput {
    pub fn new(chart: &NewChart<'_>, corrected: CorrectedPlan) -> Self {
        let seed = seed(chart, &corrected);
        let CorrectedPlan { layout, corrections } = corrected;
        Self {
            generator_version: GENERATOR_VERSION,
            seed,
            base_bpm: layout.base_bpm,
            title: title(chart.created_at, chart.intensity),
            subtitle: format!("[{}]", short_id(chart.id)),
            bounds: layout.bounds,
            sections: layout.sections,
            corrections,
        }
    }
}

fn seed(chart: &NewChart<'_>, corrected: &CorrectedPlan) -> u32 {
    let layout = serde_json::to_value(&corrected.layout).expect("a plan can be written as JSON");
    let text = format!("{}:{}:{}", chart.account_id, chart.created_at, json::to_sorted_string(&layout));
    let digest = Sha256::digest(text);
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]])
}

/// The part of an id that subtitles and names of files carry.
pub fn short_id(id: &str) -> &str {
    let id = id.strip_prefix(ID_PREFIX).unwrap_or(id);
    id.get(..SHORT_ID_LENGTH).unwrap_or(id)
}

/// Titles are public with the scores, so they do not name a weakness.
fn title(created_at: i64, intensity: Intensity) -> String {
    let day = DateTime::from_timestamp_millis(created_at).unwrap_or_default().format("%Y-%m-%d");
    format!("R-BMS Training · {day} · {}", intensity.title())
}

/// Rounds to the two decimal places that densities are stored with.
pub fn round_nps(value: f64) -> f64 {
    round(value * 100.0) / 100.0
}
