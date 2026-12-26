//! What the game sends about how a run went note by note. The game decides about the form, and the original server about what is accepted.

use garde::{Path, Report, Validate};
use serde::{Deserialize, Deserializer, Serialize};
use strum::{EnumString, IntoStaticStr};

use super::list::{Item, MAX_NOTES, MAX_TIME_US, TempoChange, Whole, Within, deserialize_list, deserialize_name, deserialize_within};
use crate::{
    extract::Reason,
    javascript::number::{deserialize_integer, deserialize_optional_integer},
    rbms::{
        analysis::trace_analysis::{
            Trace, TraceEmptyPoors, TraceGauge, TraceGaugeBounds, TraceNotes, TraceSpeed, TraceSpeedChange, TraceSpeeds,
        },
        chart::ChartHashes,
        score::{
            play::Arrangement,
            value::{Object, deserialize_object},
        },
    },
};

const FORMAT: &str = "rbms-trace";
const MAX_ID_LENGTH: usize = 36;
const MAX_MODE_LENGTH: usize = 16;
const MAX_LANES: usize = 64;
const MAX_GAUGES: usize = 16;
/// One every half a second for a whole day.
const MAX_SAMPLES: usize = 172_800;
const MAX_CHANGES: usize = 4096;

type Lane = Within<u8, 0, 63>;
type Time = Within<i64, 0, MAX_TIME_US>;

/// The body of an upload. It is stored with these fields in this order.
#[derive(Debug, Deserialize, Serialize, Validate)]
#[garde(allow_unvalidated)]
pub struct TraceUpload {
    #[garde(custom(check_format))]
    format: String,
    #[serde(deserialize_with = "deserialize_within::<_, _, 1, 1>")]
    pub version: i32,
    /// The run that was judged like this.
    #[garde(length(chars, min = 1, max = MAX_ID_LENGTH))]
    pub score_id: String,
    #[serde(deserialize_with = "deserialize_object")]
    #[garde(dive)]
    pub chart: TracedChart,
    #[garde(length(chars, max = MAX_MODE_LENGTH))]
    pub mode: String,
    #[serde(deserialize_with = "deserialize_integer")]
    pub lntype: i32,
    pub random: Arrangement,
    /// The lanes that the game played.
    #[serde(deserialize_with = "deserialize_list::<_, bool, MAX_LANES>")]
    pub auto_lanes: Vec<bool>,
    #[serde(deserialize_with = "deserialize_object")]
    #[garde(dive)]
    pub notes: Notes,
    #[serde(deserialize_with = "deserialize_object")]
    #[garde(dive)]
    pub empty_poors: EmptyPoors,
    #[serde(deserialize_with = "deserialize_object")]
    gauge: Gauge,
    #[serde(deserialize_with = "deserialize_list::<_, Object<GaugeBounds>, MAX_GAUGES>")]
    gauge_bounds: Vec<GaugeBounds>,
    /// When an empty gauge ended the run.
    #[serde(deserialize_with = "deserialize_optional_integer")]
    pub failed_at_ms: Option<i64>,
    #[serde(deserialize_with = "deserialize_within::<_, _, 0, { i64::MAX }>")]
    play_time_ms: i64,
    #[serde(deserialize_with = "deserialize_object")]
    speed: Speeds,
    #[serde(deserialize_with = "deserialize_list::<_, Object<TempoChange>, MAX_CHANGES>")]
    tempo: Vec<TempoChange>,
}

#[derive(Debug, Deserialize, Serialize, Validate)]
pub struct TracedChart {
    /// Empty when the game does not know it.
    #[garde(custom(check_md5))]
    pub md5: String,
    #[garde(custom(check_sha256))]
    pub sha256: String,
}

/// The notes in columns.
#[derive(Debug, Deserialize, Serialize)]
pub struct Notes {
    #[serde(deserialize_with = "deserialize_list::<_, Time, MAX_NOTES>")]
    pub time_us: Vec<i64>,
    #[serde(deserialize_with = "deserialize_list::<_, Lane, MAX_NOTES>")]
    lane: Vec<u8>,
    /// A normal note, the start of a long one, or its end without and with a judgement of its own.
    #[serde(deserialize_with = "deserialize_list::<_, Within<u8, 0, 3>, MAX_NOTES>")]
    pub kind: Vec<u8>,
    /// Nothing, or the judgement from the best to the worst.
    #[serde(deserialize_with = "deserialize_list::<_, Within<u8, 0, 5>, MAX_NOTES>")]
    pub state: Vec<u8>,
    /// Below zero for a late press.
    #[serde(deserialize_with = "deserialize_list::<_, Whole<i64>, MAX_NOTES>")]
    pub err_us: Vec<i64>,
}

/// The presses that no note was there for.
#[derive(Debug, Deserialize, Serialize)]
pub struct EmptyPoors {
    #[serde(deserialize_with = "deserialize_list::<_, Whole<i64>, MAX_NOTES>")]
    time_us: Vec<i64>,
    #[serde(deserialize_with = "deserialize_list::<_, Lane, MAX_NOTES>")]
    pub lane: Vec<u8>,
}

/// The game counts in single precision, but its numbers have to be read in double precision to stay the same.
#[derive(Debug, Deserialize, Serialize)]
struct Gauge {
    #[serde(deserialize_with = "deserialize_within::<_, _, 1, { i64::MAX }>")]
    interval_ms: i64,
    #[serde(deserialize_with = "deserialize_within::<_, _, 0, 15>")]
    selected: usize,
    #[serde(deserialize_with = "deserialize_list::<_, Samples, MAX_GAUGES>")]
    series: Vec<Vec<f64>>,
}

struct Samples(Vec<f64>);

#[derive(Debug, Deserialize, Serialize)]
struct GaugeBounds {
    min: f64,
    max: f64,
    border: f64,
}

#[derive(Debug, Deserialize, Serialize)]
struct Speeds {
    #[serde(deserialize_with = "deserialize_object")]
    start: Speed,
    #[serde(deserialize_with = "deserialize_object")]
    end: Speed,
    #[serde(deserialize_with = "deserialize_list::<_, Object<SpeedChange>, MAX_CHANGES>")]
    changes: Vec<SpeedChange>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Speed {
    hispeed: f64,
    constant: bool,
    lane_cover: f64,
    lift: f64,
    hidden: f64,
    #[serde(deserialize_with = "deserialize_integer")]
    offset_ms: i32,
    auto_offset: bool,
    #[serde(deserialize_with = "deserialize_integer")]
    green_ms: i32,
    #[serde(deserialize_with = "deserialize_integer")]
    green: i32,
}

#[derive(Debug, Deserialize, Serialize)]
struct SpeedChange {
    #[serde(deserialize_with = "deserialize_integer")]
    t_ms: i64,
    #[serde(deserialize_with = "deserialize_name")]
    field: SpeedField,
    value: f64,
}

#[derive(Clone, Copy, Debug, EnumString, IntoStaticStr, Serialize)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
enum SpeedField {
    Hispeed,
    Constant,
    LaneCover,
    Lift,
    Hidden,
    OffsetMs,
    AutoOffset,
    GreenMs,
    Green,
}

impl Item for Samples {
    type Value = Vec<f64>;

    fn into_value(self) -> Vec<f64> {
        self.0
    }
}

impl<'de> Deserialize<'de> for Samples {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_list::<_, f64, MAX_SAMPLES>(deserializer).map(Self)
    }
}

impl Validate for Notes {
    type Context = ();

    fn validate_into(&self, (): &(), parent: &mut dyn FnMut() -> Path, report: &mut Report) {
        let Self {
            time_us,
            lane,
            kind,
            state,
            err_us,
        } = self;
        let others = [
            ("lane", lane.len()),
            ("kind", kind.len()),
            ("state", state.len()),
            ("err_us", err_us.len()),
        ];
        check_lengths(time_us.len(), &others, parent, report);
    }
}

impl Validate for EmptyPoors {
    type Context = ();

    fn validate_into(&self, (): &(), parent: &mut dyn FnMut() -> Path, report: &mut Report) {
        check_lengths(self.time_us.len(), &[("lane", self.lane.len())], parent, report);
    }
}

/// Finds the first column that is not as long as the one with the times.
pub fn check_lengths(length: usize, others: &[(&'static str, usize)], parent: &mut dyn FnMut() -> Path, report: &mut Report) {
    if let Some((name, _)) = others.iter().find(|(_, other)| *other != length) {
        report.append(parent().join(*name), Reason::InvalidValue.into());
    }
}

pub fn require(is_valid: bool) -> garde::Result {
    if is_valid { Ok(()) } else { Err(Reason::InvalidFormat.into()) }
}

fn check_format(format: &str, (): &()) -> garde::Result {
    require(format == FORMAT)
}

fn check_md5(md5: &str, (): &()) -> garde::Result {
    require(md5.is_empty() || ChartHashes::of(md5).md5.is_some())
}

pub fn check_sha256(sha256: &str, (): &()) -> garde::Result {
    require(ChartHashes::of(sha256).sha256.is_some())
}

/// Which analyses to repeat.
#[derive(Debug, Deserialize, Validate)]
pub struct TraceBatch {
    #[serde(default = "default_batch", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1, max = 200))]
    pub limit: u32,
    /// The last trace of the batch before.
    #[serde(default)]
    #[garde(inner(length(chars, min = 1, max = MAX_ID_LENGTH)))]
    pub after: Option<String>,
}

/// What a player lets their rivals see.
#[derive(Debug, Deserialize, Validate)]
pub struct NewSharing {
    #[garde(skip)]
    pub rival_segments: bool,
}

pub const fn default_batch() -> u32 {
    50
}

impl TraceUpload {
    pub fn hashes(&self) -> ChartHashes<'_> {
        ChartHashes {
            md5: Some(&self.chart.md5),
            sha256: Some(&self.chart.sha256),
        }
    }

    /// Keeps what the analysis looks at.
    pub fn into_trace(self) -> Trace {
        let speed = |speed: &Speed| TraceSpeed {
            green_ms: speed.green_ms.into(),
            green: speed.green.into(),
        };
        let bounds = self.gauge_bounds.iter().map(|bounds| TraceGaugeBounds {
            min: bounds.min,
            max: bounds.max,
            border: bounds.border,
        });
        let changes = self.speed.changes.iter().map(|change| TraceSpeedChange {
            t_ms: change.t_ms,
            field: <&str>::from(change.field).to_owned(),
        });
        Trace {
            version: self.version.into(),
            lntype: self.lntype.into(),
            random: <&str>::from(self.random).to_owned(),
            gauge_bounds: bounds.collect(),
            speed: TraceSpeeds {
                start: speed(&self.speed.start),
                end: speed(&self.speed.end),
                changes: changes.collect(),
            },
            tempo: self.tempo.into_iter().map(Into::into).collect(),
            mode: self.mode,
            auto_lanes: self.auto_lanes,
            notes: TraceNotes {
                time_us: self.notes.time_us,
                lane: self.notes.lane,
                kind: self.notes.kind,
                state: self.notes.state,
                err_us: self.notes.err_us,
            },
            empty_poors: TraceEmptyPoors {
                time_us: self.empty_poors.time_us,
            },
            gauge: TraceGauge {
                interval_ms: self.gauge.interval_ms,
                selected: self.gauge.selected,
                series: self.gauge.series,
            },
            failed_at_ms: self.failed_at_ms,
            play_time_ms: self.play_time_ms,
        }
    }
}
