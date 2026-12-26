//! A report about the latest plays: what the player does well and badly, and how they usually play.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use strum::VariantArray;

use super::{
    ANALYSIS_VERSION, INSIGHT, Insight, LANE_BIAS_TOP, MAX_REASON_LENGTH, MAX_SUMMARY_LENGTH, MIN_ANALYZED_PLAYS, Notice, Pool,
    RECENT_PLAYS, Shown, from_plays, is_blank, is_shown, keep_insights, keep_sentence, measured, micros_to_millis, pool_groups, tag_play,
};
use crate::rbms::{
    Rbms,
    ai::{
        ChartTags, DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, LevelProgress, LevelSummary, Output,
        Shape, Subject, cut_text, digest_keys, not_enough_data, weakness_profile::profile_digest,
    },
    analysis::{
        constants::LANE_NAMES,
        number::{count, float, round_ratio, sum},
        pattern_tags::PatternTag,
        record::Record,
        sample::{TagEvidence, aggregate_tag_evidence},
        weakness_key::WeaknessKey,
    },
    error::Result,
    trace::AnalyzedPlay,
};

const SUBJECT: &str = "recent";
/// The report has at most this many of each kind.
const MAX_ITEMS: usize = 5;
/// A chart that was played so often is one that the player likes.
const MIN_REPEATED: usize = 2;
/// How much more of a tag the charts that the player likes need to have.
const MIN_PREFERENCE: f64 = 0.01;
/// How many levels to either side of the next one the AI is told of.
const LEVELS_AROUND: usize = 2;
const TAG_PREFIX: &str = "tag.";
const NOT_ENOUGH_PLAYS: Notice = Notice { need: "traced_plays" };

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Reading {
    headline: String,
    strengths: Vec<Insight>,
    weaknesses: Vec<Insight>,
    habits: Vec<Insight>,
    practice_focus: Vec<Practice>,
    caveats: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Practice {
    key: String,
    action: String,
}

impl Output for Reading {
    const SHAPE: Shape = Shape::Object(&[
        ("headline", Shape::Text),
        ("strengths", Shape::List(&INSIGHT)),
        ("weaknesses", Shape::List(&INSIGHT)),
        ("habits", Shape::List(&INSIGHT)),
        (
            "practice_focus",
            Shape::List(&Shape::Object(&[("key", Shape::Text), ("action", Shape::Text)])),
        ),
        ("caveats", Shape::List(&Shape::Text)),
    ]);
}

#[derive(Debug, Serialize)]
pub struct ReportView {
    #[serde(flatten)]
    report: Report,
    lamps: Lamps,
    score_rows: ScoreRows,
    profile_keys: Vec<WeaknessKey>,
    notice: Option<Notice>,
    ai: Option<Interpretation<Reading>>,
}

#[derive(Debug, Serialize)]
pub(super) struct Report {
    plays: Plays,
    tags: Vec<TagRow>,
    lanes: Vec<LaneRow>,
    density: Vec<DensityRow>,
    fatigue: Fatigue,
    timing: Timing,
    options: Vec<OptionRow>,
    pub(super) preferred: Vec<Preference>,
}

#[derive(Debug, Serialize)]
struct Plays {
    analyzed: usize,
    /// Those with figures for every note.
    measured: usize,
    from: Option<i64>,
    to: Option<i64>,
    stale: usize,
    failed: usize,
}

#[derive(Debug, Serialize)]
struct TagRow {
    key: String,
    tag: PatternTag,
    #[serde(flatten)]
    evidence: TagEvidence,
}

#[derive(Clone, Debug, Serialize)]
struct LaneRow {
    key: String,
    name: &'static str,
    notes: i64,
    ex_ratio: Option<f64>,
    fast_share: Option<f64>,
}

#[derive(Debug, Serialize)]
struct DensityRow {
    key: String,
    /// The range of notes in a second, such as `5-9`.
    name: String,
    notes: i64,
    ex_ratio: Option<f64>,
}

#[derive(Debug, Serialize)]
struct Fatigue {
    key: &'static str,
    plays: usize,
    mean_delta: Option<f64>,
}

#[derive(Debug, Serialize)]
struct Timing {
    key: &'static str,
    notes: i64,
    mean_ms: Option<f64>,
}

#[derive(Debug, Serialize)]
struct OptionRow {
    key: String,
    option: String,
    plays: usize,
    share: f64,
}

/// A tag that the charts which the player likes have more of than all that they played.
#[derive(Debug, Serialize)]
pub(super) struct Preference {
    key: String,
    tag: PatternTag,
    repeat_share: f64,
    all_share: f64,
    diff: f64,
}

#[derive(Debug, Serialize)]
struct Lamps {
    table: TableName,
    levels: Vec<LevelProgress>,
}

#[derive(Debug, Serialize)]
struct TableName {
    id: String,
    name: String,
    symbol: String,
}

/// The early and late notes of the latest plays, which everybody has.
#[derive(Debug, Serialize)]
struct ScoreRows {
    plays: i64,
    fast: i64,
    slow: i64,
}

/// What an answer may refer to.
pub(super) struct Known {
    keys: BTreeSet<String>,
    strengths: BTreeSet<String>,
    weaknesses: BTreeSet<String>,
    /// Whether there are tags of which too little is known, so that the answer has to name its limits.
    is_doubtful: bool,
}

struct Built {
    view: ReportView,
    digest: Value,
}

pub(super) fn feature(language: Language) -> Feature {
    Feature {
        name: "play_report",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 3,
        system: prompt(language.name()),
        schema_name: "player_report",
        max_output_tokens: 12_000,
        effort: Some(Effort::Low),
    }
}

fn prompt(language: &str) -> String {
    [
        "You write a rhythm game (BMS, 7 keys and a scratch) player's report from the server's analysis of their recent plays.",
        DIGEST_IS_DATA_RULE,
        r#"The input `strengths` and `weaknesses` come from the player's weakness profile over the last 90 days: each is a cell (a pattern tag, a tag alone, a pair of tags shared by one note, a lane, a hand, the timing of a tag, a BPM band, a soflan phase, fatigue, sustained density, the density limit, or a tag that comes right before failures or gauge drops) whose difference survived a chart-clustered t test with a false discovery rate correction (grade "strong"). An `ex_residual` value is the cell's EX ratio less that of the same plays, so negative means the player loses EX there whatever the chart; an `ms` value is a tag's mean timing error less the player's own; a `ratio` value is an EX ratio difference (a soflan phase against the phase before it, fatigue, sustained against burst density); an `nps` value is a density limit. `sample_level` says how much data stands behind it and `trend_delta` how the last 30 days differ from the 60 before (null when unknown)."#,
        &format!("Write at most {MAX_ITEMS} `strengths` and {MAX_ITEMS} `weaknesses`, each pointing at an item of the input list of the same name by its `key`; never call a tag that is only in `uncertain_tags` or `insufficient_tags` a strength or a weakness."),
        "`density` gives the notes per second the player stays comfortable up to (`comfort_nps`), where their EX ratio falls clearly (`limit_nps_ex`) and where BAD and POOR pile up (`limit_nps_bp`), with the densest they met; `sustained_minus_burst` is their EX ratio in sustained density less in short bursts of the same density. `context` lists tags that come before failures (`bp_context`) or gauge drops (`gauge_context`) more often than usual by `lift`; `hands` and `timing` describe the hands and the tags whose timing strays.",
        &format!("Write at most {MAX_ITEMS} `habits` from `habits`, `lanes`, `hands`, `timing` and `context`, and practice steps in `practice_focus`: each step's `key` must be the `key` of an item of `weaknesses`, with one {language} sentence `action`."),
        "Every `ex_ratio` is (2 PGREAT + GREAT) / (2 notes) over the notes that took a judgement; `notes` and `plays` say how much data stands behind a figure.",
        "The habit and lane figures are signed. `mean_ms` (timing bias) is the mean timing error of PGREAT and GREAT notes in milliseconds: positive means the notes were hit early (FAST), negative means late (SLOW). `mean_delta` (fatigue) is the EX ratio of the last third of a play less that of its first third, averaged over plays: negative means the player loses accuracy late in a play. A lane `deviation` is that lane's `ex_ratio` less the player's overall EX ratio: negative means the lane is worse than the player's average. `fast_share` is the share of the lane's GREAT to BAD judgements that were early (FAST): above 0.5 mostly early, below 0.5 mostly late. A `share` is the share of the analysed plays.",
        "Lane figures use the lanes as played after lane options, and the hands are the default assignment (keys 1-3 left, 4 shared, 5-7 right, the scratch its own hand); say so when you talk about hands.",
        &format!("In `caveats` write in {language} what the data cannot tell, always naming the tags in `uncertain_tags` and `insufficient_tags` when there are any."),
        DIGEST_KEY_RULE,
        &format!("All text is {language}; `headline` is one sentence."),
    ]
    .join("\n")
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| sum(values.iter().copied()) / float(count(values.len())))
}

impl Report {
    /// Works out everything that the plays alone tell. What the player prefers also needs the tags of the charts.
    pub(super) fn of(plays: &[AnalyzedPlay], stale: usize, failed: usize) -> Self {
        let measured = measured(plays);
        let evidence = aggregate_tag_evidence(&measured.iter().map(tag_play).collect::<Vec<_>>());
        let tags = evidence.into_entries().into_iter().filter(|(_, evidence)| evidence.notes > 0);
        let tags = tags.map(|(tag, evidence)| {
            let name: &str = tag.into();
            TagRow {
                key: format!("{TAG_PREFIX}{name}"),
                tag,
                evidence,
            }
        });

        let lanes = pool_groups(measured.iter().map(|(_, metrics)| &metrics.by_lane));
        let lanes = LANE_NAMES.into_iter().filter_map(|name| {
            let pool = lanes.get(name)?;
            Some(LaneRow {
                key: format!("lane.{name}"),
                name,
                notes: pool.notes,
                ex_ratio: pool.ex_ratio(),
                fast_share: pool.fast_share(),
            })
        });

        let density = pool_groups(measured.iter().map(|(_, metrics)| &metrics.by_density));
        let mut density: Vec<(&str, Pool)> = density.into_entries();
        density.sort_by_key(|(name, _)| lowest_of(name));
        let density = density.into_iter().map(|(name, pool)| DensityRow {
            key: format!("density.{name}"),
            name: name.to_owned(),
            notes: pool.notes,
            ex_ratio: pool.ex_ratio(),
        });

        let tired: Vec<f64> = measured.iter().filter_map(|(_, metrics)| metrics.fatigue.delta).collect();
        let timed_notes: i64 = measured.iter().map(|(_, metrics)| metrics.timing.notes).sum();
        let timed = measured
            .iter()
            .map(|(_, metrics)| float(metrics.timing.mean_us) * float(metrics.timing.notes));

        Self {
            plays: Plays {
                analyzed: plays.len(),
                measured: measured.len(),
                from: plays.last().map(|play| play.play.played_at),
                to: plays.first().map(|play| play.play.played_at),
                stale,
                failed,
            },
            tags: tags.collect(),
            lanes: lanes.collect(),
            density: density.collect(),
            fatigue: Fatigue {
                key: "fatigue",
                plays: tired.len(),
                mean_delta: mean(&tired).map(round_ratio),
            },
            timing: Timing {
                key: "timing.bias",
                notes: timed_notes,
                mean_ms: (timed_notes > 0).then(|| micros_to_millis(sum(timed) / float(timed_notes))),
            },
            options: used_options(plays),
            preferred: Vec::new(),
        }
    }

    fn overall_ex_ratio(&self) -> Option<f64> {
        let notes: i64 = self.lanes.iter().map(|lane| lane.notes).sum();
        let weighted = self.lanes.iter().map(|lane| lane.ex_ratio.unwrap_or_default() * float(lane.notes));
        (notes > 0).then(|| sum(weighted) / float(notes))
    }

    /// The lanes that differ most from the player as a whole.
    fn biased_lanes(&self) -> Vec<Value> {
        let overall = self.overall_ex_ratio();
        let deviation = |lane: &LaneRow| {
            lane.ex_ratio
                .zip(overall)
                .map_or(0.0, |(lane, overall)| round_ratio(lane - overall))
        };
        let mut lanes: Vec<_> = self.lanes.iter().map(|lane| (lane, deviation(lane))).collect();
        lanes.sort_by(|(_, left), (_, right)| right.abs().total_cmp(&left.abs()));
        let lanes = lanes.into_iter().take(LANE_BIAS_TOP).map(|(lane, deviation)| {
            json!({
                "key": lane.key,
                "lane": lane.name,
                "ex_ratio": lane.ex_ratio,
                "deviation": deviation,
                "fast_share": lane.fast_share,
            })
        });
        lanes.collect()
    }

    /// What the AI is told. Tags of which too little is known only come by their names, so that nothing can point at them.
    pub(super) fn digest(&self, levels: &LevelSummary, profile: &Value) -> Value {
        let first = |name: &str| {
            profile[name]
                .as_array()
                .into_iter()
                .flatten()
                .take(MAX_ITEMS)
                .cloned()
                .collect::<Value>()
        };
        let mut density = profile["density"].clone();
        density["sustained_minus_burst"] = profile["sustained_minus_burst"].clone();
        let mut habits = vec![json!(self.timing), json!(self.fatigue)];
        habits.extend(self.options.first().map(|option| json!(option)));
        habits.extend(self.density.last().map(|density| json!(density)));
        let next = levels.frontier.unwrap_or_default();
        let around = levels.levels.iter().skip(next.saturating_sub(LEVELS_AROUND));
        let around = around.take(next + LEVELS_AROUND + 1 - next.saturating_sub(LEVELS_AROUND));
        json!({
            "plays": { "key": "plays", "count": self.plays.measured },
            "profile_window": profile["window"],
            "strengths": first("strengths"),
            "weaknesses": first("weaknesses"),
            "uncertain_tags": profile["uncertain_tags"],
            "insufficient_tags": profile["insufficient_tags"],
            "density": density,
            "context": profile["context"],
            "hands": profile["hands"],
            "timing": profile["timing"],
            "habits": habits,
            "lanes": self.biased_lanes(),
            "preferred": self.preferred,
            "lamps": around.collect::<Vec<_>>(),
        })
    }

    fn notice(&self) -> Option<Notice> {
        (self.plays.measured < MIN_ANALYZED_PLAYS).then_some(NOT_ENOUGH_PLAYS)
    }
}

/// The number that a range such as `10-14` or `25+` begins with.
fn lowest_of(range: &str) -> i64 {
    let digits = range.split(|char: char| !char.is_ascii_digit()).next();
    digits.and_then(|digits| digits.parse().ok()).unwrap_or_default()
}

fn used_options(plays: &[AnalyzedPlay]) -> Vec<OptionRow> {
    let mut used: Record<&str, usize> = Record::default();
    for play in plays {
        *used.get_or_insert_with(play.play.random.as_str(), usize::default) += 1;
    }
    let mut used = used.into_entries();
    used.sort_by_key(|(_, times)| std::cmp::Reverse(*times));
    used.into_iter()
        .map(|(option, times)| OptionRow {
            key: format!("option.{option}"),
            option: option.to_owned(),
            plays: times,
            share: round_ratio(float(count(times)) / float(count(plays.len()))),
        })
        .collect()
}

/// The charts of the plays whose layout is known, once for each play.
pub(super) fn known_charts(plays: &[AnalyzedPlay]) -> Vec<String> {
    plays.iter().filter_map(|play| play.summary.pattern.md5.clone()).collect()
}

/// Compares the charts that the player comes back to with all of theirs.
pub(super) fn preferences(played: &[String], tags: &HashMap<String, ChartTags>) -> Vec<Preference> {
    let mut charts: Record<&str, usize> = Record::default();
    for md5 in played {
        *charts.get_or_insert_with(md5.as_str(), usize::default) += 1;
    }
    let repeated: Vec<&str> = charts
        .iter()
        .filter(|(_, times)| **times >= MIN_REPEATED)
        .map(|(md5, _)| *md5)
        .collect();
    if repeated.is_empty() {
        return Vec::new();
    }
    let all: Vec<&str> = charts.iter().map(|(md5, _)| *md5).collect();
    let share = |charts: &[&str], tag: PatternTag| {
        let name: &str = tag.into();
        let known = charts.iter().filter_map(|md5| tags.get(*md5));
        let shares: Vec<f64> = known.map(|chart| chart.shares.get(name).copied().unwrap_or_default()).collect();
        mean(&shares).unwrap_or_default()
    };
    let compared = PatternTag::VARIANTS.iter().copied().filter(|tag| is_shown(*tag)).map(|tag| {
        let (repeat, all) = (share(&repeated, tag), share(&all, tag));
        let name: &str = tag.into();
        Preference {
            key: format!("pref.{name}"),
            tag,
            repeat_share: round_ratio(repeat),
            all_share: round_ratio(all),
            diff: round_ratio(repeat - all),
        }
    });
    let mut preferred: Vec<_> = compared.filter(|preference| preference.diff >= MIN_PREFERENCE).collect();
    preferred.sort_by(|left, right| right.diff.total_cmp(&left.diff));
    preferred.truncate(MAX_ITEMS);
    preferred
}

impl Known {
    pub(super) fn of(digest: &Value) -> Self {
        let has_some = |name: &str| digest[name].as_array().is_some_and(|tags| !tags.is_empty());
        let keys_of = |name: &str| {
            let items = digest[name].as_array().into_iter().flatten();
            items.filter_map(|item| item["key"].as_str().map(str::to_owned)).collect()
        };
        Self {
            keys: digest_keys(digest),
            strengths: keys_of("strengths"),
            weaknesses: keys_of("weaknesses"),
            is_doubtful: has_some("uncertain_tags") || has_some("insufficient_tags"),
        }
    }

    /// Whether something is called a strength or a weakness that is not among them. Then nothing of the answer can be trusted.
    fn is_wrong(&self, reading: &Reading) -> bool {
        let is_claim = |key: &str| key.starts_with(TAG_PREFIX) || key.parse::<WeaknessKey>().is_ok();
        let has_other = |insights: &[Insight], known: &BTreeSet<String>| {
            insights
                .iter()
                .any(|insight| is_claim(&insight.key) && !known.contains(&insight.key))
        };
        has_other(&reading.strengths, &self.strengths) || has_other(&reading.weaknesses, &self.weaknesses)
    }
}

/// Keeps what the digest backs. An answer that hides its limits, or of which nothing is left, is refused.
pub(super) fn refine(reading: Reading, known: &Known) -> Option<Reading> {
    if known.is_wrong(&reading) {
        return None;
    }
    let caveats = reading.caveats.iter().map(|caveat| cut_text(caveat, MAX_REASON_LENGTH));
    let caveats: Vec<_> = caveats.filter(|caveat| !caveat.is_empty()).collect();
    if known.is_doubtful && caveats.is_empty() {
        return None;
    }
    let strengths = keep_insights(reading.strengths, &known.strengths, MAX_ITEMS);
    let weaknesses = keep_insights(reading.weaknesses, &known.weaknesses, MAX_ITEMS);
    let habits = keep_insights(reading.habits, &known.keys, MAX_ITEMS);
    let steps = reading
        .practice_focus
        .into_iter()
        .filter(|step| known.weaknesses.contains(&step.key));
    let steps = steps.filter_map(|Practice { key, action }| {
        let action = keep_sentence(&action)?;
        Some(Practice { key, action })
    });
    let practice_focus = steps.take(MAX_ITEMS).collect();
    let has_insights = !(strengths.is_empty() && weaknesses.is_empty() && habits.is_empty());
    (has_insights && !is_blank(&reading.headline)).then(|| Reading {
        headline: cut_text(&reading.headline, MAX_SUMMARY_LENGTH),
        strengths,
        weaknesses,
        habits,
        practice_focus,
        caveats,
    })
}

impl Rbms {
    async fn recent_sides(&self, account_id: &str) -> Result<ScoreRows> {
        let rows = sqlx::query_as!(
            ScoreRows,
            r#"SELECT COUNT(*) AS plays, CAST(COALESCE(SUM(fast), 0) AS SIGNED) AS "fast!: i64",
                      CAST(COALESCE(SUM(slow), 0) AS SIGNED) AS "slow!: i64"
               FROM (SELECT fast, slow FROM rbms_score WHERE account_id = ? AND autoplay = FALSE
                     ORDER BY played_at DESC, id DESC LIMIT ?) recent"#,
            account_id,
            RECENT_PLAYS
        );
        Ok(rows.fetch_one(&self.services.database).await?)
    }

    async fn build_report(&self, account_id: &str) -> Result<Built> {
        let found = self.recent_plays(account_id, RECENT_PLAYS).await?;
        let (stale, failed) = (found.stale + found.oversized, found.failed);
        let summarize = move |plays: &[AnalyzedPlay]| (Report::of(plays, stale, failed), known_charts(plays));
        let (mut report, charts) = from_plays(found, summarize).await?;
        let distinct: BTreeSet<&str> = charts.iter().map(String::as_str).collect();
        let tags = self.chart_tags(&Vec::from_iter(distinct)).await?;
        report.preferred = preferences(&charts, &tags);
        let score_rows = self.recent_sides(account_id).await?;
        let profile = self.weakness_profile(account_id).await?.profile;
        let table = self.bundled_table()?;
        let levels = self.level_summary(account_id).await?;
        let digest = report.digest(&levels, &profile_digest(&profile)?);
        let view = ReportView {
            notice: report.notice(),
            report,
            lamps: Lamps {
                table: TableName {
                    id: table.id.clone(),
                    name: table.name.clone(),
                    symbol: table.symbol.clone(),
                },
                levels: levels.levels,
            },
            score_rows,
            profile_keys: profile.weaknesses.iter().map(|item| item.key).collect(),
            ai: None,
        };
        Ok(Built { view, digest })
    }

    /// The report and what an AI has made of it before.
    pub async fn play_report(&self, account_id: &str, language: Language) -> Result<Shown<ReportView>> {
        let Built { view, digest } = self.build_report(account_id).await?;
        let subject = Subject { account_id, key: SUBJECT };
        let ai = self.ai.last_interpretation(&feature(language), subject, &digest).await?;
        Ok(Shown(ReportView { ai, ..view }))
    }

    /// Lets the AI of the player write the report.
    pub async fn interpret_play_report(&self, account_id: &str, language: Language) -> Result<Shown<Interpretation<Reading>>> {
        let Built { view, digest } = self.build_report(account_id).await?;
        if let Some(Notice { need }) = view.notice {
            return Err(not_enough_data(need));
        }
        let subject = Subject { account_id, key: SUBJECT };
        let known = Known::of(&digest);
        let refine = move |reading| refine(reading, &known);
        Ok(Shown(self.ai.interpret(&feature(language), subject, &digest, refine).await?))
    }
}
