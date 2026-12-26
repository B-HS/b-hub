//! Goes through one play and explains where it went wrong.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    ANALYSIS_VERSION, MAX_REASON_LENGTH, MAX_SUMMARY_LENGTH, Notice, Shown, ex_ratio, gauge_name, is_blank, is_shown, keep_sentence,
    score::PlayScore, segment_key,
};
use crate::rbms::{
    Rbms,
    ai::{
        DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, Output, Shape, Subject, cut_text, not_enough_data,
    },
    analysis::{
        bp_runs::BpRun,
        gauge::{GaugeOutcome, RunEnd},
        pattern_tags::PatternTag,
        play_cells::TagNotes,
        play_metrics::GaugeDropContext,
        trace_analysis::PatternJoin,
        weakness_key::WeaknessKey,
    },
    error::Result,
    score::play::{Gauge, Lamp, assist_grade},
    trace::AnalyzedPlay,
};

/// The AI is told of so many parts of a play at most.
const MAX_PROBLEMS: usize = 5;
/// How much of each kind it is told about such a part.
const MAX_RUNS: usize = 2;
const MAX_DROPS: usize = 2;
const MAX_PROFILE_KEYS: usize = 3;
const NO_TRACE: Notice = Notice { need: "play_trace" };
/// The play is not one with seven keys.
const NO_METRICS: Notice = Notice { need: "play_metrics" };

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Coaching {
    summary: String,
    segments: Vec<SegmentAdvice>,
    next_try: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct SegmentAdvice {
    segment_id: String,
    diagnosis: String,
    advice: String,
}

impl Output for Coaching {
    const SHAPE: Shape = Shape::Object(&[
        ("summary", Shape::Text),
        (
            "segments",
            Shape::List(&Shape::Object(&[
                ("segment_id", Shape::Text),
                ("diagnosis", Shape::Text),
                ("advice", Shape::Text),
            ])),
        ),
        ("next_try", Shape::Text),
    ]);
}

#[derive(Debug, Serialize)]
pub struct CoachView {
    play: PlayView,
    analysis: Option<Analysis>,
    notice: Option<Notice>,
    ai: Option<Interpretation<Coaching>>,
}

#[derive(Debug, Serialize)]
pub(super) struct PlayView {
    score_id: String,
    played_at: i64,
    chart: ChartView,
    lamp: Lamp,
    assist_grade: i8,
    ex_score: i32,
    max_ex_score: i64,
    minbp: i32,
    random: String,
    gauge: Gauge,
    scratch_auto: bool,
}

#[derive(Debug, Serialize)]
struct ChartView {
    sha256: String,
    md5: Option<String>,
    title: String,
    artist: String,
}

/// What the server found out about a play.
#[derive(Debug, Serialize)]
pub(super) struct Analysis {
    run_end: RunEnd,
    overall: Overall,
    segments: Vec<SegmentView>,
    /// The ids of the parts that went worst.
    problem_segments: Vec<String>,
    drops: Vec<DropView>,
    gauge: GaugeView,
    pattern_join: PatternJoin,
    bp_runs: Vec<BpRun>,
    /// The weaknesses of the player that have to do with the worst parts.
    profile_keys: Vec<WeaknessKey>,
    drop_contexts: Vec<GaugeDropContext>,
}

#[derive(Debug, Serialize)]
struct Overall {
    notes: i64,
    ex_ratio: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
struct SegmentView {
    key: String,
    id: String,
    from_ms: i64,
    to_ms: i64,
    chart_notes: i64,
    notes: i64,
    ex_ratio: Option<f64>,
    bp: i64,
    combo_breaks: i64,
    fast: i64,
    slow: i64,
    top_tags: Vec<TagNotes>,
    /// The played gauge at the end.
    gauge: Option<f64>,
    peak_nps: f64,
}

#[derive(Debug, Serialize)]
struct DropView {
    key: String,
    from_ms: i64,
    to_ms: i64,
    drop: Option<f64>,
}

#[derive(Debug, Serialize)]
struct GaugeView {
    selected: Option<&'static str>,
    interval_ms: i64,
    curves: Vec<CurveView>,
}

#[derive(Debug, Serialize)]
struct CurveView {
    gauge: &'static str,
    end: Option<f64>,
    cleared: Option<bool>,
    outcome: GaugeOutcome,
}

struct Built {
    view: CoachView,
    digest: Option<Value>,
}

pub(super) fn feature(language: Language) -> Feature {
    Feature {
        name: "replay_coach",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 2,
        system: prompt(language.name()),
        schema_name: "replay_coach",
        max_output_tokens: 8000,
        effort: Some(Effort::Low),
    }
}

fn prompt(language: &str) -> String {
    [
        "You coach a rhythm game (BMS, 7 keys and a scratch) player through one play, segment by segment, from the server's analysis of it.",
        DIGEST_IS_DATA_RULE,
        "The play is cut into equal time segments. `problems` are the segments where the player lost the most (BP is BAD plus POOR plus empty POOR), each with its main pattern tags, FAST/SLOW of GREAT to BAD, the gauge at the end of the segment before it and any gauge drop inside it.",
        "A problem also gives `peak_nps`, the highest local density there in notes per second (a centred 2 second window); `runs`, the longest runs of consecutive BAD and POOR that start there with their length, the density at their first note, how many notes it took to get 10 PGREAT or GREAT in a row again (`recovery_notes`, null if never) and the tags of the 8 notes before them (`preceding_tags`); `drops`, what the chart held from 1 second before each gauge drop ending there (mean density, BP, main tags); and `profile_keys`, the player's long-term weaknesses (from their weakness profile) that share a main tag of the segment. Name a profile weakness only when it is in `profile_keys`.",
        &format!("For each problem segment you talk about write `segment_id` exactly as given, one {language} sentence `diagnosis` and one {language} sentence `advice`; at most {MAX_PROBLEMS}."),
        &format!("Pattern tags describe the notes as the player saw them after lane options. `next_try` is one {language} sentence for the next attempt of this chart."),
        DIGEST_KEY_RULE,
        &format!("All text is {language}; `summary` is two sentences at most."),
    ]
    .join("\n")
}

impl From<&PlayScore> for PlayView {
    fn from(score: &PlayScore) -> Self {
        Self {
            score_id: score.score_id.clone(),
            played_at: score.played_at,
            chart: ChartView {
                sha256: score.chart_sha256.clone(),
                md5: score.chart_md5.clone(),
                title: score.title.clone(),
                artist: score.artist.clone(),
            },
            lamp: Lamp::from_id(score.clear),
            assist_grade: assist_grade(score.clear, score.gauge),
            ex_score: score.ex_score,
            max_ex_score: score.max_ex_score,
            minbp: score.minbp,
            random: score.random.clone(),
            gauge: Gauge::from_id(score.gauge),
            scratch_auto: score.scratch_auto,
        }
    }
}

impl SegmentView {
    fn contains(&self, time_ms: i64) -> bool {
        (self.from_ms..self.to_ms).contains(&time_ms)
    }

    fn tags(&self) -> impl Iterator<Item = PatternTag> {
        self.top_tags.iter().map(|tag| tag.tag)
    }
}

/// The weaknesses that name one of these tags.
fn weaknesses_with(weaknesses: &[WeaknessKey], tags: &[PatternTag]) -> Vec<WeaknessKey> {
    let names_one = |key: &&WeaknessKey| key.tags().iter().any(|tag| tags.contains(tag));
    weaknesses.iter().filter(names_one).copied().collect()
}

/// The parts with the most mistakes, and then those without any in which the gauge fell.
fn worst<'a>(segments: &'a [SegmentView], drops: &[DropView]) -> Vec<&'a SegmentView> {
    let mut missed: Vec<_> = segments.iter().filter(|segment| segment.bp > 0).collect();
    missed.sort_by_key(|segment| std::cmp::Reverse(segment.bp));
    let has_drop = |segment: &&SegmentView| segment.bp == 0 && drops.iter().any(|drop| segment.contains(drop.to_ms));
    missed.extend(segments.iter().filter(has_drop));
    missed.truncate(MAX_PROBLEMS);
    missed
}

impl Analysis {
    /// Nothing for a play that was not taken apart note by note.
    pub(super) fn of(play: AnalyzedPlay, weaknesses: &[WeaknessKey]) -> Option<Self> {
        let summary = play.summary;
        let (metrics, gauge) = (summary.metrics?, summary.gauge);
        let mut gauge_values = gauge.segment_values.into_iter();
        let segments: Vec<_> = metrics
            .segments
            .into_iter()
            .map(|segment| SegmentView {
                key: segment_key(&segment.id),
                id: segment.id,
                from_ms: segment.from_ms,
                to_ms: segment.to_ms,
                chart_notes: segment.chart_notes,
                notes: segment.notes,
                ex_ratio: ex_ratio(segment.ex_score, segment.notes),
                bp: segment.bp,
                combo_breaks: segment.combo_breaks,
                fast: segment.fast,
                slow: segment.slow,
                top_tags: segment.top_tags.into_iter().filter(|tag| is_shown(tag.tag)).collect(),
                gauge: gauge_values.next().flatten(),
                peak_nps: segment.peak_nps,
            })
            .collect();
        let drops: Vec<_> = gauge
            .drops
            .into_iter()
            .enumerate()
            .map(|(index, drop)| DropView {
                key: format!("drop.{index}"),
                from_ms: drop.from_ms,
                to_ms: drop.to_ms,
                drop: drop.drop,
            })
            .collect();
        let problems = worst(&segments, &drops);
        let tags: Vec<PatternTag> = problems.iter().flat_map(|segment| segment.tags()).collect();
        let curves = gauge.curves.into_iter().enumerate().filter_map(|(id, curve)| {
            Some(CurveView {
                gauge: gauge_name(id)?,
                end: curve.end,
                cleared: curve.cleared,
                outcome: curve.outcome,
            })
        });
        Some(Self {
            run_end: summary.run_end,
            overall: Overall {
                notes: metrics.overall.notes,
                ex_ratio: metrics.overall.ex_ratio,
            },
            problem_segments: problems.iter().map(|segment| segment.id.clone()).collect(),
            segments,
            drops,
            gauge: GaugeView {
                selected: gauge_name(gauge.selected),
                interval_ms: gauge.interval_ms,
                curves: curves.collect(),
            },
            pattern_join: summary.pattern.join,
            bp_runs: metrics.bp_runs.runs,
            profile_keys: weaknesses_with(weaknesses, &tags),
            drop_contexts: metrics.gauge_drop_contexts,
        })
    }

    fn describe_problem(&self, index: usize) -> Value {
        let segment = &self.segments[index];
        let before = index.checked_sub(1).and_then(|before| self.segments[before].gauge);
        let drop = self.drops.iter().find(|drop| segment.contains(drop.to_ms));
        let runs = self.bp_runs.iter().filter(|run| segment.contains(run.from_ms)).take(MAX_RUNS);
        let runs = runs.map(|run| {
            json!({
                "length": run.length,
                "start_nps": run.start_nps,
                "recovery_notes": run.recovery_notes,
                "preceding_tags": run.preceding_tags,
            })
        });
        let contexts = self.drop_contexts.iter().filter(|context| segment.contains(context.to_ms));
        let contexts = contexts.take(MAX_DROPS).map(|context| {
            json!({
                "mean_nps": context.mean_nps,
                "bp": context.bp,
                "chart_notes": context.chart_notes,
                "top_tags": context.top_tags,
            })
        });
        let mut profile_keys = weaknesses_with(&self.profile_keys, &segment.tags().collect::<Vec<_>>());
        profile_keys.truncate(MAX_PROFILE_KEYS);
        json!({
            "key": segment.key,
            "segment_id": segment.id,
            "from_ms": segment.from_ms,
            "to_ms": segment.to_ms,
            "bp": segment.bp,
            "combo_breaks": segment.combo_breaks,
            "fast": segment.fast,
            "slow": segment.slow,
            "ex_ratio": segment.ex_ratio,
            "top_tags": segment.top_tags,
            "gauge_before": before,
            "gauge_drop": drop.and_then(|drop| drop.drop),
            "peak_nps": segment.peak_nps,
            "runs": runs.collect::<Value>(),
            "drops": contexts.collect::<Value>(),
            "profile_keys": profile_keys,
        })
    }

    /// What the AI is told.
    pub(super) fn digest(&self, score: &PlayScore) -> Value {
        let problems = self.problem_segments.iter().filter_map(|id| {
            let index = self.segments.iter().position(|segment| segment.id == *id)?;
            Some(self.describe_problem(index))
        });
        let others = self.gauge.curves.iter().filter(|curve| Some(curve.gauge) != self.gauge.selected);
        json!({
            "chart": { "title": score.title, "artist": score.artist },
            "play": {
                "key": "play",
                "lamp": Lamp::from_id(score.clear),
                "ex_ratio": self.overall.ex_ratio,
                "minbp": score.minbp,
                "random": score.random,
                "gauge": Gauge::from_id(score.gauge),
                "scratch_auto": score.scratch_auto,
                "run_end": self.run_end,
            },
            "problems": problems.collect::<Value>(),
            "other_gauges": others.map(|curve| json!({ "gauge": curve.gauge, "outcome": curve.outcome })).collect::<Value>(),
        })
    }
}

/// The parts of a play that an answer may be about.
pub(super) fn problems_of(digest: &Value) -> BTreeSet<String> {
    let problems = digest["problems"].as_array().into_iter().flatten();
    problems
        .filter_map(|problem| problem["segment_id"].as_str().map(str::to_owned))
        .collect()
}

/// Keeps the advice about the parts that went wrong. If there were such parts, an answer about none of them is refused.
pub(super) fn refine(coaching: Coaching, problems: &BTreeSet<String>) -> Option<Coaching> {
    let segments = coaching.segments.into_iter().filter(|advice| problems.contains(&advice.segment_id));
    let segments = segments.filter_map(|advice| {
        Some(SegmentAdvice {
            diagnosis: keep_sentence(&advice.diagnosis)?,
            advice: keep_sentence(&advice.advice)?,
            segment_id: advice.segment_id,
        })
    });
    let segments: Vec<_> = segments.take(MAX_PROBLEMS).collect();
    if is_blank(&coaching.summary) || (!problems.is_empty() && segments.is_empty()) {
        return None;
    }
    Some(Coaching {
        summary: cut_text(&coaching.summary, MAX_SUMMARY_LENGTH),
        segments,
        next_try: cut_text(&coaching.next_try, MAX_REASON_LENGTH),
    })
}

fn subject_key(score_id: &str) -> String {
    format!("score:{score_id}")
}

impl Rbms {
    async fn build_coaching(&self, account_id: &str, score_id: &str) -> Result<Built> {
        let score = self.play_score(account_id, score_id).await?;
        // The profile may need the room of many plays, so it is made before the one is read.
        let profile = self.weakness_profile(account_id).await?.profile;
        let weaknesses: Vec<_> = profile.weaknesses.iter().map(|item| item.key).collect();
        let play = self.play_of_score(account_id, score_id).await?;
        let missing = if play.is_some() { NO_METRICS } else { NO_TRACE };
        let analysis = play.and_then(|play| Analysis::of(play, &weaknesses));
        let digest = analysis.as_ref().map(|analysis| analysis.digest(&score));
        let view = CoachView {
            play: PlayView::from(&score),
            notice: analysis.is_none().then_some(missing),
            analysis,
            ai: None,
        };
        Ok(Built { view, digest })
    }

    /// A play of the player and what an AI has said about it before.
    pub async fn replay_coach(&self, account_id: &str, score_id: &str, language: Language) -> Result<Shown<CoachView>> {
        let Built { view, digest } = self.build_coaching(account_id, score_id).await?;
        let Some(digest) = digest else {
            return Ok(Shown(view));
        };
        let subject = Subject {
            account_id,
            key: &subject_key(score_id),
        };
        let ai = self.ai.last_interpretation(&feature(language), subject, &digest).await?;
        Ok(Shown(CoachView { ai, ..view }))
    }

    /// Lets the AI of the player go through a play.
    pub async fn interpret_replay_coach(
        &self,
        account_id: &str,
        score_id: &str,
        language: Language,
    ) -> Result<Shown<Interpretation<Coaching>>> {
        let Built { view, digest } = self.build_coaching(account_id, score_id).await?;
        let Some(digest) = digest else {
            return Err(not_enough_data(view.notice.unwrap_or(NO_TRACE).need));
        };
        let subject = Subject {
            account_id,
            key: &subject_key(score_id),
        };
        let problems = problems_of(&digest);
        let refine = move |coaching| refine(coaching, &problems);
        Ok(Shown(self.ai.interpret(&feature(language), subject, &digest, refine).await?))
    }
}
