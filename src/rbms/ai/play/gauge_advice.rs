//! Advice about which gauge and which lane option to play with.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    ANALYSIS_VERSION, GAUGES, MAX_SUMMARY_LENGTH, MIN_ANALYZED_PLAYS, Notice, OPTIONS, RECENT_PLAYS, Shown, from_plays, gauge_name,
    is_blank, is_shown, keep_sentence, measured, option_name, tag_play, with_key,
};
use crate::rbms::{
    Rbms,
    ai::{
        DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, Output, Shape, Subject, cut_text, not_enough_data,
    },
    analysis::{
        gauge::{GaugeOutcome, RunEnd},
        pattern_tags::{LAYOUT_DEPENDENT_TAGS, PatternTag},
        play_metrics::PlayMetrics,
        record::Record,
        sample::{Evidence, aggregate_tag_evidence},
        weakness_key::{WeaknessKey, WeaknessKind},
        weakness_profile::{ProfileCell, WeaknessProfile},
    },
    browse::FIRST_CLEAR,
    error::Result,
    trace::AnalyzedPlay,
};

const SUBJECT: &str = "recent";
/// An answer has at most this many of each kind.
const MAX_ITEMS: usize = 5;
/// The tags of a lane option are only told after so many plays with it.
const MIN_OPTION_PLAYS: usize = 3;
const MAX_OPTION_TAGS: usize = 3;
const MAX_DROP_TAGS: usize = 3;
/// The level of a chart that is not in the table.
const UNKNOWN_LEVEL: &str = "?";
const NOT_ENOUGH_PLAYS: Notice = Notice { need: "traced_plays" };

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Advice {
    summary: String,
    gauge_advice: Vec<GaugeChoice>,
    option_advice: Vec<OptionChoice>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct GaugeChoice {
    gauge: String,
    reasoning: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct OptionChoice {
    option: String,
    reasoning: String,
}

impl Output for Advice {
    const SHAPE: Shape = Shape::Object(&[
        ("summary", Shape::Text),
        (
            "gauge_advice",
            Shape::List(&Shape::Object(&[("gauge", Shape::Choice(&GAUGES)), ("reasoning", Shape::Text)])),
        ),
        (
            "option_advice",
            Shape::List(&Shape::Object(&[("option", Shape::Choice(&OPTIONS)), ("reasoning", Shape::Text)])),
        ),
    ]);
}

#[derive(Debug, Serialize)]
pub struct GaugeView {
    #[serde(flatten)]
    usage: GaugeUsage,
    score_rows: Vec<ScoreRow>,
    drop_contexts: DropContexts,
    notice: Option<Notice>,
    ai: Option<Interpretation<Advice>>,
}

/// What the plays tell about gauges and options.
#[derive(Debug, Serialize)]
pub(super) struct GaugeUsage {
    plays: Plays,
    gauges: Vec<GaugeRow>,
    rescues: Vec<Rescue>,
    options: Vec<OptionRow>,
}

#[derive(Debug, Serialize)]
struct Plays {
    analyzed: usize,
    /// Those that an empty gauge ended, so that nobody knows about the others.
    unknown_runs: usize,
    stale: usize,
    failed: usize,
}

#[derive(Debug, Serialize)]
struct GaugeRow {
    key: String,
    gauge: &'static str,
    plays: usize,
    cleared: usize,
}

/// The failed plays of a level with a gauge, and the gauges that would have cleared some of them.
#[derive(Debug, Serialize)]
struct Rescue {
    key: String,
    level: String,
    played: &'static str,
    failed: usize,
    rescued_by: Vec<Rescuer>,
}

#[derive(Debug, Serialize)]
struct Rescuer {
    gauge: &'static str,
    plays: usize,
}

#[derive(Debug, Serialize)]
struct OptionRow {
    key: String,
    option: &'static str,
    plays: usize,
    ex_ratio: Option<f64>,
    tags: Vec<OptionTag>,
}

#[derive(Debug, Serialize)]
struct OptionTag {
    tag: PatternTag,
    residual: f64,
    grade: Evidence,
    notes: i64,
}

/// The gauges of the latest plays by their scores, which everybody has.
#[derive(Debug, Serialize)]
pub(super) struct ScoreRow {
    gauge: &'static str,
    plays: usize,
    cleared: usize,
}

/// What the profile of the player tells about where the gauge fell.
#[derive(Debug, Serialize)]
pub(super) struct DropContexts {
    drop_mean_nps: Option<f64>,
    overall_mean_nps: Option<f64>,
    tags: Vec<DropTag>,
}

#[derive(Debug, Serialize)]
struct DropTag {
    key: WeaknessKey,
    lift: Option<f64>,
    notes: i64,
    evidence: Evidence,
}

/// The gauges and options that an answer may be about.
pub(super) struct Known {
    pub(super) gauges: Vec<&'static str>,
    pub(super) options: Vec<&'static str>,
}

struct Built {
    view: GaugeView,
    digest: Value,
}

pub(super) fn feature(language: Language) -> Feature {
    Feature {
        name: "gauge_advice",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 2,
        system: prompt(language.name()),
        schema_name: "gauge_option_advice",
        max_output_tokens: 6000,
        effort: Some(Effort::Low),
    }
}

fn prompt(language: &str) -> String {
    [
        "You advise a rhythm game (BMS) player which gauge and which lane option to choose, from how their recent plays ended.",
        DIGEST_IS_DATA_RULE,
        "The game logs all nine gauges during a play, so `rescues` counts plays that failed on the gauge played but that another gauge would have cleared (`rescued_by`). After an empty gauge ends a play the other gauges cannot be known; those plays are counted in `unknown_runs` and never as rescued.",
        r#"`options` lists each lane option with the EX ratio of its plays and the pattern tags whose residual (the tag notes' EX ratio less the whole play's) moves most under it; a tag with grade other than "strong" is only a hint."#,
        r#"`drop_contexts` (from the player's weakness profile over the last 90 days) tells what the chart held where their gauge fell: the mean density in notes per second there (`drop_mean_nps`) against their notes overall (`overall_mean_nps`), and the tags found in gauge drops `lift` times as often as among all their notes; a tag with evidence other than "strong" is only a hint."#,
        &format!("Write at most {MAX_ITEMS} `gauge_advice` items and {MAX_ITEMS} `option_advice` items, each naming a gauge or an option that appears in the input and one {language} sentence `reasoning`."),
        DIGEST_KEY_RULE,
        &format!("All text is {language}; `summary` is two sentences at most."),
    ]
    .join("\n")
}

fn outcome_of(play: &AnalyzedPlay, gauge: usize) -> Option<GaugeOutcome> {
    play.summary.gauge.curves.get(gauge).map(|curve| curve.outcome)
}

/// How the gauge ended that was played.
fn played_outcome(play: &AnalyzedPlay) -> Option<GaugeOutcome> {
    outcome_of(play, play.summary.gauge.selected)
}

fn is_cleared(outcome: Option<GaugeOutcome>) -> bool {
    outcome == Some(GaugeOutcome::Cleared)
}

impl GaugeUsage {
    /// The level of a chart is looked up by its MD5.
    pub(super) fn of(
        plays: &[AnalyzedPlay],
        stale: usize,
        failed: usize,
        level_of: impl Fn(&str) -> Result<Option<String>>,
    ) -> Result<Self> {
        let gauges = GAUGES.into_iter().enumerate().filter_map(|(id, gauge)| {
            let played: Vec<_> = plays.iter().filter(|play| play.summary.gauge.selected == id).collect();
            (!played.is_empty()).then(|| GaugeRow {
                key: format!("gauge.{gauge}"),
                gauge,
                plays: played.len(),
                cleared: played.iter().filter(|play| is_cleared(played_outcome(play))).count(),
            })
        });
        let mut lost: Record<(String, usize), Vec<&AnalyzedPlay>> = Record::default();
        for play in plays.iter().filter(|play| played_outcome(play) == Some(GaugeOutcome::Failed)) {
            let level = play.play.chart_md5.as_deref().map(&level_of).transpose()?.flatten();
            let level = level.unwrap_or_else(|| UNKNOWN_LEVEL.to_owned());
            lost.get_or_insert_with((level, play.summary.gauge.selected), Vec::new).push(play);
        }
        let rescues = lost.into_entries().into_iter().filter_map(|((level, selected), plays)| {
            let played = gauge_name(selected)?;
            let rescued_by = GAUGES.into_iter().enumerate().filter_map(|(id, gauge)| {
                let rescued = plays.iter().filter(|play| is_cleared(outcome_of(play, id))).count();
                (id != selected && rescued > 0).then_some(Rescuer { gauge, plays: rescued })
            });
            Some(Rescue {
                key: format!("rescue.{level}.{played}"),
                rescued_by: rescued_by.collect(),
                level,
                played,
                failed: plays.len(),
            })
        });
        let mut by_option: Record<&str, Vec<_>> = Record::default();
        for (play, metrics) in measured(plays) {
            by_option
                .get_or_insert_with(play.play.random.as_str(), Vec::new)
                .push((play, metrics));
        }
        let options = by_option
            .into_entries()
            .into_iter()
            .filter_map(|(random, plays)| Some(OptionRow::of(option_name(random)?, &plays)));
        Ok(Self {
            plays: Plays {
                analyzed: plays.len(),
                unknown_runs: plays.iter().filter(|play| play.summary.run_end == RunEnd::GaugeEmpty).count(),
                stale,
                failed,
            },
            gauges: gauges.collect(),
            rescues: rescues.collect(),
            options: options.collect(),
        })
    }

    /// What the AI is told.
    pub(super) fn digest(&self, drops: &DropContexts) -> Result<Value> {
        Ok(json!({
            "plays": { "key": "plays", "analyzed": self.plays.analyzed, "unknown_runs": self.plays.unknown_runs },
            "gauges": self.gauges,
            "rescues": self.rescues,
            "options": self.options,
            "drop_contexts": with_key("gauge.drops", drops)?,
        }))
    }

    fn notice(&self) -> Option<Notice> {
        (self.plays.analyzed < MIN_ANALYZED_PLAYS).then_some(NOT_ENOUGH_PLAYS)
    }
}

impl OptionRow {
    /// Only tags that depend on the lanes can have something to do with an option.
    fn of(option: &'static str, plays: &[(&AnalyzedPlay, &PlayMetrics)]) -> Self {
        let mut tags = Vec::new();
        if plays.len() >= MIN_OPTION_PLAYS {
            let evidence = aggregate_tag_evidence(&plays.iter().map(tag_play).collect::<Vec<_>>());
            let is_told = |tag: PatternTag| LAYOUT_DEPENDENT_TAGS.contains(&tag) && is_shown(tag);
            let told = evidence
                .into_entries()
                .into_iter()
                .filter(|(tag, row)| row.notes > 0 && is_told(*tag));
            tags.extend(told.map(|(tag, row)| OptionTag {
                tag,
                residual: row.residual,
                grade: row.grade,
                notes: row.notes,
            }));
            tags.sort_by(|left, right| right.residual.abs().total_cmp(&left.residual.abs()));
            tags.truncate(MAX_OPTION_TAGS);
        }
        let ex_score = plays.iter().map(|(_, metrics)| metrics.overall.ex_score).sum();
        let notes = plays.iter().map(|(_, metrics)| metrics.overall.notes).sum();
        Self {
            key: format!("option.{option}"),
            option,
            plays: plays.len(),
            ex_ratio: super::ex_ratio(ex_score, notes),
            tags,
        }
    }
}

impl From<&WeaknessProfile> for DropContexts {
    fn from(profile: &WeaknessProfile) -> Self {
        let is_told = |cell: &&ProfileCell| cell.kind == WeaknessKind::GaugeContext && cell.evidence != Evidence::Insufficient;
        let mut cells: Vec<_> = profile.cells.iter().filter(is_told).collect();
        cells.sort_by(|left, right| {
            let is_weak = |cell: &ProfileCell| cell.evidence != Evidence::Strong;
            let lift = |cell: &ProfileCell| cell.value.unwrap_or_default();
            let by_lift = lift(right).partial_cmp(&lift(left)).unwrap_or(Ordering::Equal);
            is_weak(left).cmp(&is_weak(right)).then(by_lift)
        });
        let tags = cells.into_iter().take(MAX_DROP_TAGS).map(|cell| DropTag {
            key: cell.key,
            lift: cell.value,
            notes: cell.notes,
            evidence: cell.evidence,
        });
        Self {
            drop_mean_nps: profile.gauge.drop_mean_nps,
            overall_mean_nps: profile.gauge.overall_mean_nps,
            tags: tags.collect(),
        }
    }
}

/// Counts the gauges of scores, given by their ids and those of the lamps.
pub(super) fn summarize_scores(scores: &[(i8, i8)]) -> Vec<ScoreRow> {
    let rows = (0..).zip(GAUGES).filter_map(|(id, gauge)| {
        let played: Vec<_> = scores.iter().filter(|(played, _)| *played == id).collect();
        (!played.is_empty()).then(|| ScoreRow {
            gauge,
            plays: played.len(),
            cleared: played.iter().filter(|(_, clear)| *clear >= FIRST_CLEAR.id()).count(),
        })
    });
    rows.collect()
}

impl From<&GaugeUsage> for Known {
    fn from(usage: &GaugeUsage) -> Self {
        let mut gauges: Vec<_> = usage.gauges.iter().map(|row| row.gauge).collect();
        for rescue in &usage.rescues {
            gauges.push(rescue.played);
            gauges.extend(rescue.rescued_by.iter().map(|rescuer| rescuer.gauge));
        }
        Self {
            gauges,
            options: usage.options.iter().map(|row| row.option).collect(),
        }
    }
}

/// Keeps the advice about gauges and options that came up. An answer without any is refused.
pub(super) fn refine(advice: Advice, known: &Known) -> Option<Advice> {
    let gauges = advice
        .gauge_advice
        .into_iter()
        .filter(|choice| known.gauges.contains(&choice.gauge.as_str()));
    let gauges = gauges.filter_map(|GaugeChoice { gauge, reasoning }| {
        Some(GaugeChoice {
            gauge,
            reasoning: keep_sentence(&reasoning)?,
        })
    });
    let options = advice
        .option_advice
        .into_iter()
        .filter(|choice| known.options.contains(&choice.option.as_str()));
    let options = options.filter_map(|OptionChoice { option, reasoning }| {
        Some(OptionChoice {
            option,
            reasoning: keep_sentence(&reasoning)?,
        })
    });
    let (gauge_advice, option_advice): (Vec<_>, Vec<_>) = (gauges.take(MAX_ITEMS).collect(), options.take(MAX_ITEMS).collect());
    let has_advice = !(gauge_advice.is_empty() && option_advice.is_empty());
    (has_advice && !is_blank(&advice.summary)).then(|| Advice {
        summary: cut_text(&advice.summary, MAX_SUMMARY_LENGTH),
        gauge_advice,
        option_advice,
    })
}

impl Rbms {
    async fn recent_gauges(&self, account_id: &str) -> Result<Vec<ScoreRow>> {
        let scores = sqlx::query!(
            "SELECT gauge, clear FROM rbms_score WHERE account_id = ? AND autoplay = FALSE ORDER BY played_at DESC, id DESC LIMIT ?",
            account_id,
            RECENT_PLAYS
        );
        let scores = scores.fetch_all(&self.services.database).await?;
        Ok(summarize_scores(
            &scores.iter().map(|score| (score.gauge, score.clear)).collect::<Vec<_>>(),
        ))
    }

    async fn build_gauge_advice(&self, account_id: &str) -> Result<Built> {
        let found = self.recent_plays(account_id, RECENT_PLAYS).await?;
        let (stale, failed) = (found.stale + found.oversized, found.failed);
        let rbms = self.clone();
        let summarize = move |plays: &[AnalyzedPlay]| GaugeUsage::of(plays, stale, failed, |md5| rbms.level_label(md5));
        let usage = from_plays(found, summarize).await??;
        let score_rows = self.recent_gauges(account_id).await?;
        let drop_contexts = DropContexts::from(&self.weakness_profile(account_id).await?.profile);
        Ok(Built {
            digest: usage.digest(&drop_contexts)?,
            view: GaugeView {
                notice: usage.notice(),
                usage,
                score_rows,
                drop_contexts,
                ai: None,
            },
        })
    }

    /// How the player did with gauges and options, and what an AI has advised before.
    pub async fn gauge_advice(&self, account_id: &str, language: Language) -> Result<Shown<GaugeView>> {
        let Built { view, digest } = self.build_gauge_advice(account_id).await?;
        let subject = Subject { account_id, key: SUBJECT };
        let ai = self.ai.last_interpretation(&feature(language), subject, &digest).await?;
        Ok(Shown(GaugeView { ai, ..view }))
    }

    /// Lets the AI of the player give advice.
    pub async fn interpret_gauge_advice(&self, account_id: &str, language: Language) -> Result<Shown<Interpretation<Advice>>> {
        let Built { view, digest } = self.build_gauge_advice(account_id).await?;
        if let Some(Notice { need }) = view.notice {
            return Err(not_enough_data(need));
        }
        let subject = Subject { account_id, key: SUBJECT };
        let known = Known::from(&view.usage);
        let refine = move |advice| refine(advice, &known);
        Ok(Shown(self.ai.interpret(&feature(language), subject, &digest, refine).await?))
    }
}
