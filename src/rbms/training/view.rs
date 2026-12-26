//! How the pages see training charts.

use axum::{
    http::header::CONTENT_TYPE,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use super::store::{PlayStats, ScoreRow, StoredChart, Target, write};
use crate::rbms::{
    analysis::{
        constants::MICROS_PER_MILLI,
        number::{float, round_ratio, round_to_decimals},
        play_metrics::TrainingSection,
        weakness_profile::{Measurement, Unit},
    },
    folder::download_path,
    synthesis::{Correction, LaneHint, PatternKind, Spec, WARMUP_KEY},
};

const COOLDOWN: &str = "cooldown";
const EX_PER_NOTE: i64 = 2;
const TIMING_DECIMALS: i32 = 1;

/// An answer in the usual envelope, in which whole numbers have no point.
pub struct Shown<T>(pub T);

#[derive(Serialize)]
struct Envelope<T> {
    success: bool,
    data: T,
}

#[derive(Debug, Serialize)]
pub struct Chart {
    id: String,
    sha256: String,
    title: String,
    created_at: i64,
    focus_keys: Vec<String>,
    kinds: Vec<PatternKind>,
    note_count: i32,
    bpm: i32,
    play_level: i32,
    length_ms: i32,
    download_url: String,
}

#[derive(Debug, Serialize)]
pub struct ListedChart {
    #[serde(flatten)]
    chart: Chart,
    plays: i64,
    best_ex_ratio: Option<f64>,
    last_played_at: Option<i64>,
}

/// The charts of a player, the latest one first.
#[derive(Debug, Serialize)]
pub struct ChartList {
    pub charts: Vec<ListedChart>,
    pub used: usize,
    pub limit: usize,
    pub can_create: bool,
    /// Whether the player has to register a key for an AI service first.
    pub needs_key: bool,
}

#[derive(Debug, Serialize)]
struct ShownSection {
    index: u32,
    focus_key: String,
    kind: PatternKind,
    from_ms: i64,
    to_ms: i64,
    target_nps: f64,
    actual_nps: f64,
    actual_rps: Option<f64>,
    lane_hint: LaneHint,
    intent: String,
}

#[derive(Debug, Serialize)]
pub struct PlayedSection {
    index: i64,
    ex_ratio: Option<f64>,
    bp: i64,
    mean_err_ms: Option<f64>,
    fast: i64,
    slow: i64,
}

#[derive(Debug, Serialize)]
pub struct ShownPlay {
    pub score_id: String,
    pub played_at: i64,
    pub clear: i8,
    pub ex_score: i32,
    pub ex_ratio: Option<f64>,
    pub bp: i32,
    pub random: String,
    /// Nothing when the run has no trace that can be read.
    pub sections: Option<Vec<PlayedSection>>,
}

/// A weakness before the chart was made and in the runs since then.
#[derive(Debug, Serialize)]
pub struct Progress {
    focus_key: String,
    unit: Unit,
    before: Target,
    after: Option<Measurement>,
    delta: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct ChartDetail {
    #[serde(flatten)]
    chart: Chart,
    best_ex_ratio: Option<f64>,
    last_played_at: Option<i64>,
    play_count: i64,
    description: String,
    advice: String,
    sections: Vec<ShownSection>,
    corrections: Vec<Correction>,
    plays: Vec<ShownPlay>,
    before_after: Vec<Progress>,
}

/// What goes away with a chart, and what stays.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Removal {
    pub removes: Removed,
    pub keeps: Kept,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Removed {
    pub training_chart: usize,
    pub folder_items: usize,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Kept {
    pub chart_pattern: usize,
    pub scores: i64,
    pub traces: i64,
    pub replays: i64,
}

#[derive(Debug, Serialize)]
pub struct CompletedRemoval {
    #[serde(flatten)]
    pub removal: Removal,
    pub removed: bool,
}

impl<T: Serialize> IntoResponse for Shown<T> {
    fn into_response(self) -> Response {
        let body = write(&Envelope {
            success: true,
            data: self.0,
        });
        match body {
            Ok(body) => ([(CONTENT_TYPE, "application/json")], body).into_response(),
            Err(error) => error.into_response(),
        }
    }
}

/// The share of the highest possible score.
pub fn ratio(ex_score: i64, max_ex_score: i64) -> Option<f64> {
    (max_ex_score > 0).then(|| round_ratio(float(ex_score) / float(max_ex_score)))
}

fn distinct<T: PartialEq>(items: impl Iterator<Item = T>) -> Vec<T> {
    let mut distinct = Vec::new();
    for item in items {
        if !distinct.contains(&item) {
            distinct.push(item);
        }
    }
    distinct
}

/// Whether a section is about a weakness. The first generator also laid a slow end.
pub fn is_focus(key: &str) -> bool {
    key != WARMUP_KEY && key != COOLDOWN
}

/// The weaknesses that a chart trains, in the order of its sections.
pub fn focus_keys(spec: &Spec) -> Vec<String> {
    let keys = spec.sections.iter().map(|section| &section.plan.focus_key);
    distinct(keys.filter(|key| is_focus(key)).cloned())
}

pub fn kinds(spec: &Spec) -> Vec<PatternKind> {
    distinct(spec.sections.iter().map(|section| section.plan.kind))
}

impl Chart {
    fn new(chart: &StoredChart, origin: &str) -> Self {
        Self {
            id: chart.id.clone(),
            sha256: chart.sha256.clone(),
            title: chart.title.clone(),
            created_at: chart.created_at,
            focus_keys: focus_keys(&chart.spec),
            kinds: kinds(&chart.spec),
            note_count: chart.note_count,
            bpm: chart.bpm,
            play_level: chart.play_level,
            length_ms: chart.length_ms,
            download_url: format!("{origin}{}", download_path(&chart.id)),
        }
    }
}

impl ListedChart {
    pub fn new(chart: &StoredChart, stats: Option<&PlayStats>, origin: &str) -> Self {
        Self {
            chart: Chart::new(chart, origin),
            plays: stats.map_or(0, |stats| stats.plays),
            best_ex_ratio: stats.and_then(|stats| stats.best_ex_ratio),
            last_played_at: stats.and_then(|stats| stats.last_played_at),
        }
    }
}

impl From<TrainingSection> for PlayedSection {
    fn from(
        TrainingSection {
            index,
            chart_notes,
            cell,
            moments,
            ..
        }: TrainingSection,
    ) -> Self {
        let mean = || round_to_decimals(moments.sum_us / float(moments.n) / float(MICROS_PER_MILLI), TIMING_DECIMALS);
        Self {
            index,
            ex_ratio: ratio(cell.ex_score, chart_notes * EX_PER_NOTE),
            bp: cell.bp,
            mean_err_ms: (moments.n > 0).then(mean),
            fast: cell.fast,
            slow: cell.slow,
        }
    }
}

impl ShownPlay {
    pub fn new(play: ScoreRow, sections: Option<Vec<TrainingSection>>) -> Self {
        Self {
            ex_ratio: play.ex_ratio(),
            score_id: play.score_id,
            played_at: play.played_at,
            clear: play.clear,
            ex_score: play.ex_score,
            bp: play.bp,
            random: play.random,
            sections: sections.map(|sections| sections.into_iter().map(Into::into).collect()),
        }
    }
}

impl Progress {
    pub fn new(focus_key: &str, before: Target, after: Option<Measurement>) -> Self {
        Self {
            focus_key: focus_key.to_owned(),
            unit: before.unit,
            before,
            after,
            delta: after.map(|after| round_ratio(after.value - before.value)),
        }
    }
}

impl ChartDetail {
    pub fn new(chart: StoredChart, origin: &str, stats: Option<&PlayStats>, plays: Vec<ShownPlay>, before_after: Vec<Progress>) -> Self {
        let shown = Chart::new(&chart, origin);
        let sections = chart.spec.sections.into_iter().map(|section| ShownSection {
            index: section.plan.index,
            focus_key: section.plan.focus_key,
            kind: section.plan.kind,
            from_ms: section.from_us.div_euclid(MICROS_PER_MILLI),
            to_ms: section.to_us.div_euclid(MICROS_PER_MILLI),
            target_nps: section.target_nps,
            actual_nps: section.actual_nps,
            actual_rps: section.actual_rps,
            lane_hint: section.plan.lane_hint,
            intent: section.plan.intent,
        });
        Self {
            chart: shown,
            best_ex_ratio: stats.and_then(|stats| stats.best_ex_ratio),
            last_played_at: stats.and_then(|stats| stats.last_played_at),
            play_count: stats.map_or(0, |stats| stats.plays),
            description: chart.texts.description,
            advice: chart.texts.advice,
            sections: sections.collect(),
            corrections: chart.spec.corrections,
            plays,
            before_after,
        }
    }
}
