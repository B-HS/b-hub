use serde::{Deserialize, Serialize};

use super::{
    constants::{
        BURST_RATIO, BURST_WINDOW_US, LOCAL_NPS_WINDOW_US, MICROS_PER_MILLI, MICROS_PER_SECOND, NPS_BIN_TOP, PEAK_NPS_DECIMALS,
        PEAK_RPS_WINDOW_MS, SUSTAIN_MIN_NPS, SUSTAIN_RATIO, SUSTAIN_WINDOW_US,
    },
    number::{count, float, round_to_decimals, whole},
    pattern_tags::Note,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DensityContext {
    /// Far denser than what is around it.
    Burst,
    /// Dense for long.
    Sustained,
    Mixed,
}

/// Judged notes per second around a note.
#[derive(Clone, Copy, Debug)]
pub struct LocalDensity {
    /// Over two seconds.
    pub nps2: f64,
    /// Over eight seconds.
    pub nps8: f64,
    pub context: DensityContext,
}

fn context_of(nps1: f64, nps2: f64, nps8: f64) -> DensityContext {
    if nps1 >= BURST_RATIO * nps8 {
        DensityContext::Burst
    } else if nps2 >= SUSTAIN_MIN_NPS && nps8 >= SUSTAIN_RATIO * nps2 {
        DensityContext::Sustained
    } else {
        DensityContext::Mixed
    }
}

fn judged_times(notes: &[Note]) -> Vec<i64> {
    let mut times: Vec<_> = notes.iter().filter(|note| note.kind.is_judged()).map(|note| note.time_us).collect();
    times.sort_unstable();
    times
}

/// The density around a time, in a window that is cut where the notes of the chart begin and end.
fn density_at(judged: &[i64], time_us: i64, window_us: i64) -> f64 {
    let half = window_us / 2;
    let end_us = judged.last().copied().unwrap_or_default() + 1;
    let from = judged.partition_point(|other| *other < time_us - half);
    let to = judged.partition_point(|other| *other < time_us + half);
    let length_us = (time_us + half).min(end_us).max(time_us + 1) - (time_us - half).max(0);
    float(count(to - from)) * MICROS_PER_SECOND / float(length_us)
}

/// The density around each note. The notes alone decide it, so that a chart and a play of it have the same.
pub fn local_densities(notes: &[Note]) -> Vec<LocalDensity> {
    let judged = judged_times(notes);
    notes
        .iter()
        .map(|note| {
            let [nps1, nps2, nps8] =
                [BURST_WINDOW_US, LOCAL_NPS_WINDOW_US, SUSTAIN_WINDOW_US].map(|window_us| density_at(&judged, note.time_us, window_us));
            LocalDensity {
                nps2,
                nps8,
                context: context_of(nps1, nps2, nps8),
            }
        })
        .collect()
}

/// The lower edge of the bin of a density.
pub fn nps_bin(nps: f64) -> i64 {
    whole(nps.floor()).min(NPS_BIN_TOP)
}

pub fn nps_bin_key(bin: i64) -> String {
    if bin >= NPS_BIN_TOP {
        format!("{NPS_BIN_TOP}+")
    } else {
        bin.to_string()
    }
}

/// The most notes per second that a window has which starts at one of the ascending times.
fn peak_rate(times: &[i64], window_ms: i64) -> f64 {
    let window_us = window_ms * MICROS_PER_MILLI;
    let peak = times
        .iter()
        .enumerate()
        .map(|(low, time_us)| times.partition_point(|other| *other < time_us + window_us) - low)
        .max()
        .unwrap_or_default();
    round_to_decimals(float(count(peak)) * MICROS_PER_SECOND / float(window_us), PEAK_NPS_DECIMALS)
}

/// The highest density of a chart over windows of so many milliseconds.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct PeakNps {
    #[serde(rename = "500")]
    pub over_500: f64,
    #[serde(rename = "1000")]
    pub over_1000: f64,
    #[serde(rename = "2000")]
    pub over_2000: f64,
    #[serde(rename = "4000")]
    pub over_4000: f64,
    #[serde(rename = "8000")]
    pub over_8000: f64,
}

pub fn peak_nps(notes: &[Note]) -> PeakNps {
    let times = judged_times(notes);
    PeakNps {
        over_500: peak_rate(&times, 500),
        over_1000: peak_rate(&times, 1000),
        over_2000: peak_rate(&times, 2000),
        over_4000: peak_rate(&times, 4000),
        over_8000: peak_rate(&times, 8000),
    }
}

/// The most rows per second, a row being the judged notes of one time.
pub fn peak_rows_per_second(notes: &[Note]) -> f64 {
    let mut times = judged_times(notes);
    times.dedup();
    peak_rate(&times, PEAK_RPS_WINDOW_MS)
}
