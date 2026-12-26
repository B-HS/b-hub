//! The limits of the analysis. Changing one changes stored results, so a version goes up with it.

use serde::{Deserialize, Serialize};
use strum::{EnumString, IntoStaticStr, VariantArray};

/// The generation of how patterns are told apart and of the stored features of a chart.
pub const ANALYSIS_VERSION: i64 = 2;
/// The generation of the stored summary of a play.
pub const PLAY_ANALYSIS_VERSION: i64 = 3;

pub const MICROS_PER_MILLI: i64 = 1000;
pub const MICROS_PER_SECOND: f64 = 1_000_000.0;

/// A sixteenth note lasts this many microseconds divided by the tempo.
pub const S16_US_PER_BPM: f64 = 15_000_000.0;
/// The tempo gaps are measured in where the chart has none above zero.
pub const FALLBACK_BPM: f64 = 120.0;
/// How much longer than its sixteenths a gap may be, so that rounded times do not split a run.
pub const GAP_TOLERANCE_RATIO: f64 = 0.01;

pub const CHORD_MIN_KEYS: usize = 2;
pub const JACK_MAX_GAP_S16: f64 = 2.0;
pub const JACK_MIN_RUN: usize = 3;
pub const TRILL_MAX_GAP_S16: f64 = 1.0;
pub const TRILL_MIN_RUN: usize = 4;
pub const STAIR_MAX_GAP_S16: f64 = 1.0;
pub const STAIR_MIN_RUN: usize = 4;
pub const STREAM_MAX_GAP_S16: f64 = 1.0;
pub const STREAM_MIN_RUN: usize = 8;
pub const SCRATCH_LINK_S16: f64 = 1.0;
pub const SCRATCH_RUN_GAP_S16: f64 = 2.0;
pub const SCRATCH_RUN_MIN: usize = 3;
pub const LN_FOLLOW_S16: f64 = 1.0;
pub const MINE_NEAR_S16: f64 = 1.0;

pub const SOFLAN_BPM_RATIO: f64 = 1.25;
pub const SOFLAN_STOP_MIN_US: i64 = 100 * MICROS_PER_MILLI;
pub const SOFLAN_TAIL_US: i64 = 2000 * MICROS_PER_MILLI;
/// The scroll speed of a chart that never changed it.
pub const NEUTRAL_SCROLL: f64 = 1.0;

pub const DENSE_PERCENTILE: f64 = 90.0;
/// A dense window also holds more notes than this percentile of the windows, so even density is not dense.
pub const DENSE_BASELINE_PERCENTILE: f64 = 50.0;
pub const DENSITY_WINDOW_US: i64 = 1_000_000;
/// The last window of the longest chart, a day long. Later notes count in it.
pub const LAST_DENSITY_WINDOW: i64 = 24 * 60 * 60;

/// Keys 1 to 7 come first.
pub const SCRATCH_LANE: u8 = 7;
pub const LANE_NAMES: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "S"];

pub const SEGMENT_COUNT: i64 = 32;
pub const SEGMENT_TOP_TAGS: usize = 3;
pub const DENSITY_BUCKET_WIDTH: i64 = 5;
pub const DENSITY_BUCKET_TOP: i64 = 25;
/// A histogram of timing reaches so far to either side.
pub const TIMING_HISTOGRAM_RANGE_MS: i64 = 150;

pub const GAUGE_DROP_WINDOW_MS: f64 = 4000.0;
/// The share of its range that a gauge falls in a drop.
pub const GAUGE_DROP_MIN_RATIO: f64 = 0.15;
/// The notes of a drop are read from so long before it.
pub const GAUGE_DROP_LOOKBACK_MS: i64 = 1000;
/// The share of the time a note is on the lane that skins call green.
pub const GREEN_DISPLAY_FACTOR: f64 = 0.6;

pub const REPORT_RECENT_PLAYS: i64 = 100;
pub const MIN_TAG_NOTES: i64 = 300;
pub const MIN_TAG_PLAYS: i64 = 5;
pub const MIN_TIMING_PLAYS: i64 = 10;
pub const MIN_TIMING_NOTES: i64 = 2000;
/// The z value of a two-sided interval of 95%.
pub const WILSON_Z_95: f64 = 1.959_964;

pub const RATIO_DECIMALS: i32 = 4;
pub const PEAK_NPS_DECIMALS: i32 = 2;
pub const NPS_SUMMARY_DECIMALS: i32 = 1;

pub const BURST_WINDOW_US: i64 = 1_000_000;
pub const LOCAL_NPS_WINDOW_US: i64 = 2_000_000;
pub const SUSTAIN_WINDOW_US: i64 = 8_000_000;
/// How many times denser the short window of a burst is than the long one.
pub const BURST_RATIO: f64 = 1.5;
pub const SUSTAIN_MIN_NPS: f64 = 6.0;
/// The share of the local density that the long window of sustained density has.
pub const SUSTAIN_RATIO: f64 = 0.85;

/// Notes at this density or above share one bin. The others are one note per second wide.
pub const NPS_BIN_TOP: i64 = 40;
pub const PEAK_RPS_WINDOW_MS: i64 = 2000;

/// The shortest run in each group of runs of missed notes.
pub const BP_RUN_BUCKETS: [i64; 5] = [1, 2, 3, 5, 10];
pub const BP_RUN_BUCKET_KEYS: [&str; 5] = ["1", "2", "3-4", "5-9", "10+"];
pub const BP_RUN_MIN_REPORT: usize = 3;
pub const BP_RUN_TOP: usize = 8;
pub const BP_RUN_CONTEXT_MIN: usize = 2;
/// So many good notes in a row end what a run started.
pub const RECOVERY_STREAK: usize = 10;
pub const PRECEDING_NOTES: usize = 8;
pub const CONTEXT_TOP_TAGS: usize = 3;

pub const BPM_BAND_EDGES: [f64; 4] = [120.0, 150.0, 180.0, 210.0];

pub const SOFLAN_PHASE_US: i64 = 2000 * MICROS_PER_MILLI;
pub const SOFLAN_SETTLED_US: i64 = 6000 * MICROS_PER_MILLI;
/// A change of the speed settings so soon after a tempo change answers it.
pub const SOFLAN_ADJUST_WINDOW_MS: f64 = 3000.0;

pub const SUSTAIN_GAP_MAX_US: i64 = 500_000;
pub const CHART_NPS_MEDIAN: f64 = 50.0;
pub const CHART_NPS_HIGH: f64 = 90.0;
pub const CHART_COMBO_TOP: usize = 10;

/// Whose notes these are. The scratch has a hand of its own.
#[derive(Clone, Copy, Debug, Deserialize, EnumString, Eq, Hash, IntoStaticStr, Ord, PartialEq, PartialOrd, Serialize, VariantArray)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Hand {
    Left,
    Shared,
    Right,
    Scratch,
}

/// The real fingering is unknown.
pub const LANE_HANDS: [Hand; 8] = [
    Hand::Left,
    Hand::Left,
    Hand::Left,
    Hand::Shared,
    Hand::Right,
    Hand::Right,
    Hand::Right,
    Hand::Scratch,
];

#[derive(Clone, Copy, Debug, Deserialize, EnumString, Eq, Hash, IntoStaticStr, Ord, PartialEq, PartialOrd, Serialize, VariantArray)]
pub enum BpmBand {
    #[serde(rename = "<120")]
    #[strum(serialize = "<120")]
    Below120,
    #[serde(rename = "120-149")]
    #[strum(serialize = "120-149")]
    From120,
    #[serde(rename = "150-179")]
    #[strum(serialize = "150-179")]
    From150,
    #[serde(rename = "180-209")]
    #[strum(serialize = "180-209")]
    From180,
    #[serde(rename = "210+")]
    #[strum(serialize = "210+")]
    From210,
}

impl BpmBand {
    pub fn of(bpm: f64) -> Self {
        Self::VARIANTS[BPM_BAND_EDGES.iter().filter(|edge| bpm >= **edge).count()]
    }
}
