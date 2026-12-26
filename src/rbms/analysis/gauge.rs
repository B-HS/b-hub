use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::{
    constants::{GAUGE_DROP_MIN_RATIO, GAUGE_DROP_WINDOW_MS, GREEN_DISPLAY_FACTOR},
    number::{count, float, index, is_same, round_ratio, whole},
};
use crate::javascript::number::round;

/// How a run ended.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunEnd {
    Finished,
    GaugeEmpty,
    /// The player left before the end.
    Left,
}

/// What a gauge says about a run.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GaugeOutcome {
    Cleared,
    Failed,
    Unknown,
}

/// The history of a gauge, which clears at the border or above.
#[derive(Clone, Copy, Debug)]
pub struct GaugeCurve<'a> {
    pub interval_ms: i64,
    pub values: &'a [f64],
    pub min: f64,
    pub max: f64,
    pub border: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct GaugeRun {
    pub end: RunEnd,
    pub failed_at_ms: Option<i64>,
    pub selected: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct GaugeDrop {
    pub from_ms: i64,
    pub to_ms: i64,
    /// Nothing for a number that is too large to be rounded, which the original writes as `null`.
    pub drop: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct GaugeSummary {
    /// Nothing for a number that is too large to be rounded, like a drop.
    pub end: Option<f64>,
    /// Nothing when the log cannot tell.
    pub cleared: Option<bool>,
    pub reached_min: bool,
    pub outcome: GaugeOutcome,
}

/// The number that a skin shows for how long notes are on the lane.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct GreenNumber {
    pub green: i64,
    pub lane_ms: i64,
    pub is_estimated: bool,
}

impl GreenNumber {
    /// Works the number out from the time alone, which may be off by one.
    pub fn estimate(lane_ms: f64) -> Self {
        Self {
            green: whole(round(lane_ms * GREEN_DISPLAY_FACTOR)),
            lane_ms: whole(round(lane_ms)),
            is_estimated: true,
        }
    }
}

impl GaugeCurve<'_> {
    /// Leaves out the zeros that the client writes after an empty gauge ended the run.
    pub fn live(self, run: &GaugeRun) -> Self {
        let (RunEnd::GaugeEmpty, Some(failed_at_ms)) = (run.end, run.failed_at_ms) else {
            return self;
        };
        let end = failed_at_ms.div_euclid(self.interval_ms) + 1;
        // A place before the start counts from the end, as in the original.
        let end = if end < 0 { count(self.values.len()) + end } else { end };
        Self {
            values: &self.values[..index(end).min(self.values.len())],
            ..self
        }
    }

    fn time_at(&self, sample: usize) -> i64 {
        count(sample).saturating_mul(self.interval_ms)
    }

    /// The last time that the history says something about.
    fn last_known_ms(&self, run: &GaugeRun) -> Option<i64> {
        match run.end {
            RunEnd::GaugeEmpty => run.failed_at_ms,
            RunEnd::Left => Some((count(self.values.len()) - 1).saturating_mul(self.interval_ms)),
            RunEnd::Finished => None,
        }
    }

    /// The value at a time of the run, if it is known.
    pub fn value_at(&self, time_ms: i64, run: &GaugeRun) -> Option<f64> {
        if self.last_known_ms(run).is_some_and(|last_ms| time_ms > last_ms) {
            return None;
        }
        let at = index(time_ms.div_euclid(self.interval_ms)).min(self.values.len().saturating_sub(1));
        self.values.get(at).copied()
    }

    fn is_survival(&self) -> bool {
        is_same(self.min, 0.0) && is_same(self.border, 0.0)
    }

    /// Finds where the gauge fell much within a short time. Falls that follow each other are one, from the last highest value before it
    /// to the lowest.
    pub fn drops(&self) -> Vec<GaugeDrop> {
        let span = index(whole(round(GAUGE_DROP_WINDOW_MS / float(self.interval_ms))).max(1));
        let threshold = GAUGE_DROP_MIN_RATIO * (self.max - self.min);
        // The places of the values of the window that no later one reaches, the highest first.
        let mut peaks: VecDeque<usize> = VecDeque::new();
        let mut drops = Vec::new();
        let mut open: Option<(f64, usize, usize)> = None;
        for (at, value) in self.values.iter().enumerate() {
            while peaks.pop_back_if(|peak| self.values[*peak] <= *value).is_some() {}
            peaks.push_back(at);
            while peaks.pop_front_if(|peak| *peak + span < at).is_some() {}
            let drop = self.values[peaks[0]] - value;
            if threshold > 0.0 && drop >= threshold {
                if open.is_none_or(|(deepest, ..)| drop > deepest) {
                    open = Some((drop, peaks[0], at));
                }
            } else {
                drops.extend(open.take());
            }
        }
        drops.extend(open);
        drops
            .into_iter()
            .map(|(drop, from, to)| GaugeDrop {
                from_ms: self.time_at(from),
                to_ms: self.time_at(to),
                drop: round_finite(drop),
            })
            .collect()
    }

    fn outcome(&self, run: &GaugeRun, is_played: bool, has_reached_min: bool) -> GaugeOutcome {
        match run.end {
            RunEnd::Left => GaugeOutcome::Failed,
            RunEnd::GaugeEmpty if is_played || (self.is_survival() && has_reached_min) => GaugeOutcome::Failed,
            RunEnd::GaugeEmpty => GaugeOutcome::Unknown,
            RunEnd::Finished => {
                let end = self.values.last().copied().unwrap_or(self.min);
                let is_alive = if self.is_survival() { end > 0.0 } else { end >= self.border };
                if is_alive { GaugeOutcome::Cleared } else { GaugeOutcome::Failed }
            }
        }
    }
}

fn round_finite(value: f64) -> Option<f64> {
    Some(round_ratio(value)).filter(|rounded| rounded.is_finite())
}

/// How each gauge ended. The histories are only read, no gauge is worked out.
pub fn summarize_gauges(curves: &[GaugeCurve<'_>], run: &GaugeRun) -> Vec<GaugeSummary> {
    curves
        .iter()
        .enumerate()
        .map(|(index, curve)| {
            let live = curve.live(run);
            let reached_min = live.values.iter().any(|value| *value <= live.min);
            let outcome = live.outcome(run, index == run.selected, reached_min);
            GaugeSummary {
                end: round_finite(live.values.last().copied().unwrap_or(live.min)),
                cleared: (outcome != GaugeOutcome::Unknown).then_some(outcome == GaugeOutcome::Cleared),
                reached_min,
                outcome,
            }
        })
        .collect()
}
