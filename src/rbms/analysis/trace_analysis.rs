use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::{
    chart_features::ChartPattern,
    constants::{ANALYSIS_VERSION, MICROS_PER_MILLI, PLAY_ANALYSIS_VERSION, SOFLAN_ADJUST_WINDOW_MS},
    gauge::{GaugeCurve, GaugeDrop, GaugeRun, GaugeSummary, GreenNumber, RunEnd, summarize_gauges},
    number::{count, deserialize_integers, float},
    pattern_tags::{Note, NoteKind, Pattern, TempoPoint, soflan_events},
    play_cells::Grade,
    play_metrics::{Judgement, PlayMetrics, PlayMetricsInput, TrainingSpan, compute_play_metrics},
};
use crate::javascript::number::{deserialize_integer, deserialize_optional_integer};

/// Only charts of seven keys and a scratch are taken apart.
const ANALYZED_MODE: &str = "BEAT_7K";
/// The option that moves notes between the keys and the scratch.
const SCRATCH_MOVING_OPTION: &str = "AllScratch";
const SPEED_FIELDS: [&str; 9] = [
    "hispeed",
    "constant",
    "lane_cover",
    "lift",
    "hidden",
    "offset_ms",
    "auto_offset",
    "green_ms",
    "green",
];
const LONG_END: u8 = 2;
const MINE: u8 = 3;

/// The notes of a run in columns.
#[derive(Clone, Debug, Deserialize)]
pub struct TraceNotes {
    #[serde(deserialize_with = "deserialize_integers")]
    pub time_us: Vec<i64>,
    #[serde(deserialize_with = "deserialize_integers")]
    pub lane: Vec<u8>,
    #[serde(deserialize_with = "deserialize_integers")]
    pub kind: Vec<u8>,
    /// 0 for a note that nothing happened to, or the judgement.
    #[serde(deserialize_with = "deserialize_integers")]
    pub state: Vec<u8>,
    #[serde(deserialize_with = "deserialize_integers")]
    pub err_us: Vec<i64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TraceEmptyPoors {
    #[serde(deserialize_with = "deserialize_integers")]
    pub time_us: Vec<i64>,
}

/// The histories of all gauges. They have to be read as 64-bit numbers, since a shorter one has other digits.
#[derive(Clone, Debug, Deserialize)]
pub struct TraceGauge {
    /// Above zero.
    #[serde(deserialize_with = "deserialize_integer")]
    pub interval_ms: i64,
    #[serde(deserialize_with = "deserialize_integer")]
    pub selected: usize,
    pub series: Vec<Vec<f64>>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TraceGaugeBounds {
    pub min: f64,
    pub max: f64,
    pub border: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TraceSpeed {
    #[serde(deserialize_with = "deserialize_integer")]
    pub green_ms: i64,
    #[serde(deserialize_with = "deserialize_integer")]
    pub green: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TraceSpeedChange {
    #[serde(deserialize_with = "deserialize_integer")]
    pub t_ms: i64,
    pub field: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TraceSpeeds {
    pub start: TraceSpeed,
    pub end: TraceSpeed,
    pub changes: Vec<TraceSpeedChange>,
}

/// What the client uploads about a run, checked before it comes here.
#[derive(Clone, Debug, Deserialize)]
pub struct Trace {
    #[serde(deserialize_with = "deserialize_integer")]
    pub version: i64,
    pub mode: String,
    #[serde(deserialize_with = "deserialize_integer")]
    pub lntype: i64,
    pub random: String,
    pub auto_lanes: Vec<bool>,
    pub notes: TraceNotes,
    pub empty_poors: TraceEmptyPoors,
    pub gauge: TraceGauge,
    pub gauge_bounds: Vec<TraceGaugeBounds>,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    pub failed_at_ms: Option<i64>,
    #[serde(deserialize_with = "deserialize_integer")]
    pub play_time_ms: i64,
    pub speed: TraceSpeeds,
    pub tempo: Vec<TempoPoint>,
}

/// How a run lines up with the stored pattern of its chart.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternJoin {
    Matched,
    Mismatch,
    /// The notes of the run cannot be told from those that the game played.
    Unsupported,
    Absent,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct GaugeAnalysis {
    pub selected: usize,
    pub interval_ms: i64,
    pub failed_at_ms: Option<i64>,
    pub drops: Vec<GaugeDrop>,
    pub curves: Vec<GaugeSummary>,
    /// The played gauge at the end of each segment, as far as it is known.
    pub segment_values: Vec<Option<f64>>,
}

/// How often the player answered a tempo change with other settings.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct SoflanAdjust {
    pub events: i64,
    pub adjusted: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SpeedAnalysis {
    pub start: GreenNumber,
    pub end: GreenNumber,
    pub changes: i64,
    pub changed_fields: Vec<String>,
    pub soflan_adjust: SoflanAdjust,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PatternAnalysis {
    pub join: PatternJoin,
    pub md5: Option<String>,
}

/// The stored summary of a run.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TraceSummary {
    pub analysis_version: i64,
    pub pattern_analysis_version: i64,
    pub format_version: i64,
    pub mode: String,
    pub random: String,
    pub lntype: i64,
    pub scratch_auto: bool,
    pub run_end: RunEnd,
    /// Nothing for a chart with other keys.
    pub metrics: Option<PlayMetrics>,
    pub gauge: GaugeAnalysis,
    pub speed: SpeedAnalysis,
    pub pattern: PatternAnalysis,
}

/// What is stored in place of a summary when the analysis failed, so that it is not tried again until a version goes up.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct TraceFailure {
    pub analysis_version: i64,
    pub pattern_analysis_version: i64,
    pub failed: bool,
}

impl TraceFailure {
    pub const CURRENT: Self = Self {
        analysis_version: PLAY_ANALYSIS_VERSION,
        pattern_analysis_version: ANALYSIS_VERSION,
        failed: true,
    };
}

impl Trace {
    fn is_scratch_auto(&self) -> bool {
        self.auto_lanes.contains(&true)
    }

    /// The notes ordered by time and then lane, with what became of them.
    fn to_pattern(&self, tempo: Vec<TempoPoint>, init_bpm: f64) -> (Pattern, Vec<Judgement>) {
        let TraceNotes {
            time_us,
            lane,
            kind,
            state,
            err_us,
        } = &self.notes;
        let mut entries: Vec<_> = time_us
            .iter()
            .zip(lane)
            .zip(kind)
            .zip(state.iter().zip(err_us))
            .map(|(((time_us, lane), kind), (state, err_us))| {
                let note = Note {
                    time_us: *time_us,
                    lane: *lane,
                    kind: match kind {
                        0 => NoteKind::Normal,
                        1 => NoteKind::LongHead,
                        3 => NoteKind::ChargeEnd,
                        _ => NoteKind::LongEnd,
                    },
                };
                let judgement = Judgement {
                    grade: Grade::from_state(*state),
                    err_us: *err_us,
                };
                (note, judgement)
            })
            .collect();
        entries.sort_by_key(|(note, _)| (note.time_us, note.lane));
        let (notes, judgements) = entries.into_iter().unzip();
        (Pattern { notes, tempo, init_bpm }, judgements)
    }

    fn run_end(&self) -> RunEnd {
        let is_unreached = |(state, kind): (&u8, &u8)| *state == 0 && *kind != LONG_END;
        if self.failed_at_ms.is_some() {
            RunEnd::GaugeEmpty
        } else if self.notes.state.iter().zip(&self.notes.kind).any(is_unreached) {
            RunEnd::Left
        } else {
            RunEnd::Finished
        }
    }

    fn gauge_curves(&self) -> Vec<GaugeCurve<'_>> {
        let curves = self.gauge.series.iter().zip(&self.gauge_bounds);
        curves
            .map(|(values, bounds)| GaugeCurve {
                interval_ms: self.gauge.interval_ms,
                values,
                min: bounds.min,
                max: bounds.max,
                border: bounds.border,
            })
            .collect()
    }

    fn speed_analysis(&self, tempo: &[TempoPoint], init_bpm: f64) -> SpeedAnalysis {
        let green = |speed: &TraceSpeed| GreenNumber {
            green: speed.green,
            lane_ms: speed.green_ms,
            is_estimated: false,
        };
        let changes = &self.speed.changes;
        let events = soflan_events(tempo, init_bpm);
        let is_answered = |event_ms: f64| {
            changes
                .iter()
                .map(|change| float(change.t_ms))
                .any(|change_ms| change_ms >= event_ms && change_ms < event_ms + SOFLAN_ADJUST_WINDOW_MS)
        };
        let adjusted = events
            .iter()
            .filter(|event| is_answered(float(event.time_us) / float(MICROS_PER_MILLI)))
            .count();
        SpeedAnalysis {
            start: green(&self.speed.start),
            end: green(&self.speed.end),
            changes: count(changes.len()),
            changed_fields: SPEED_FIELDS
                .into_iter()
                .filter(|field| changes.iter().any(|change| change.field == *field))
                .map(str::to_owned)
                .collect(),
            soflan_adjust: SoflanAdjust {
                events: count(events.len()),
                adjusted: count(adjusted),
            },
        }
    }
}

fn count_times(times: impl IntoIterator<Item = i64>) -> HashMap<i64, i64> {
    times.into_iter().fold(HashMap::new(), |mut counts, time| {
        *counts.entry(time).or_default() += 1;
        counts
    })
}

/// Checks whether a run is of the chart that a pattern describes. Options never move a note in time, so the times have to be the same,
/// but for the lanes that the game played.
pub fn join_pattern(trace: &Trace, chart_sha256: &str, pattern: Option<&ChartPattern>) -> PatternJoin {
    let Some(pattern) = pattern else {
        return PatternJoin::Absent;
    };
    if pattern.sha256 != chart_sha256 {
        return PatternJoin::Mismatch;
    }
    let is_moving = trace.is_scratch_auto() && trace.random == SCRATCH_MOVING_OPTION;
    let is_auto = |lane: u8| trace.auto_lanes.get(usize::from(lane)).copied().unwrap_or_default();
    let notes = &pattern.notes;
    let expected = count_times(
        notes
            .time_us
            .iter()
            .zip(&notes.lane)
            .zip(&notes.kind)
            .filter(|((_, lane), kind)| **kind != MINE && (is_moving || !is_auto(**lane)))
            .map(|((time_us, _), _)| *time_us),
    );
    let played = count_times(trace.notes.time_us.iter().copied());
    if is_moving {
        let is_among = played
            .iter()
            .all(|(time, notes)| expected.get(time).is_some_and(|available| available >= notes));
        return if is_among {
            PatternJoin::Unsupported
        } else {
            PatternJoin::Mismatch
        };
    }
    if expected == played {
        PatternJoin::Matched
    } else {
        PatternJoin::Mismatch
    }
}

/// Summarizes a run from its trace, and from the pattern of its chart if there is one. The parts of a training chart are given with
/// `training`.
pub fn analyze_trace(trace: &Trace, chart_sha256: &str, pattern: Option<&ChartPattern>, training: Option<&[TrainingSpan]>) -> TraceSummary {
    let join = join_pattern(trace, chart_sha256, pattern);
    let run = GaugeRun {
        end: trace.run_end(),
        failed_at_ms: trace.failed_at_ms,
        selected: trace.gauge.selected,
    };
    let curves = trace.gauge_curves();
    let played = curves.get(run.selected).map(|curve| curve.live(&run));
    let drops = played.map_or_default(|curve| curve.drops());
    let mut tempo = trace.tempo.clone();
    tempo.sort_by_key(|point| point.time_us);
    let init_bpm = tempo.first().map_or(0.0, |point| point.bpm);
    let speed = trace.speed_analysis(&tempo, init_bpm);
    let metrics = (trace.mode == ANALYZED_MODE).then(|| {
        let (pattern, judgements) = trace.to_pattern(tempo, init_bpm);
        compute_play_metrics(&PlayMetricsInput {
            pattern: &pattern,
            judgements: &judgements,
            empty_poor_times_us: &trace.empty_poors.time_us,
            length_us: float(trace.play_time_ms) * float(MICROS_PER_MILLI),
            gauge_drops: &drops,
            training,
        })
    });
    let segment_values = metrics.iter().flat_map(|metrics| &metrics.segments);
    let segment_values = segment_values
        .map(|segment| played.and_then(|curve| curve.value_at(segment.to_ms, &run)))
        .collect();
    TraceSummary {
        analysis_version: PLAY_ANALYSIS_VERSION,
        pattern_analysis_version: ANALYSIS_VERSION,
        format_version: trace.version,
        mode: trace.mode.clone(),
        random: trace.random.clone(),
        lntype: trace.lntype,
        scratch_auto: trace.is_scratch_auto(),
        run_end: run.end,
        gauge: GaugeAnalysis {
            selected: trace.gauge.selected,
            interval_ms: trace.gauge.interval_ms,
            failed_at_ms: trace.failed_at_ms,
            drops,
            curves: summarize_gauges(&curves, &run),
            segment_values,
        },
        speed,
        pattern: PatternAnalysis {
            join,
            md5: pattern.filter(|_| join == PatternJoin::Matched).map(|pattern| pattern.md5.clone()),
        },
        metrics,
    }
}
