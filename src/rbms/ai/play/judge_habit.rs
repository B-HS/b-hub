//! How early and late the player hits, and whether another offset would help.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    INSIGHT, Insight, LANE_BIAS_TOP, MAX_SUMMARY_LENGTH, MILLIS_DECIMALS, Notice, RECENT_PLAYS, Shown, from_plays, is_blank, keep_insights,
    micros_to_millis, with_key,
};
use crate::{
    javascript::number::round,
    rbms::{
        Rbms,
        ai::{
            DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, Output, Shape, Subject, cut_text, digest_keys,
            not_enough_data,
        },
        analysis::{
            constants::{GREEN_DISPLAY_FACTOR, MIN_TIMING_PLAYS, WILSON_Z_95},
            gauge::GreenNumber,
            number::{ascending, count, float, round_ratio, round_to_decimals, sum, whole},
            pattern_tags::PatternTag,
            record::Record,
            sample::{Evidence, timing_evidence, wilson_interval},
            weakness_key::{WeaknessKey, WeaknessKind},
            weakness_profile::{ProfileCell, WeaknessProfile},
        },
        error::Result,
        trace::AnalyzedPlay,
    },
};

/// This feature mostly reads scores, so its numbers have a version of their own.
const ANALYSIS_VERSION: i32 = 1;
const SUBJECT: &str = "recent";
const MAX_NOTES: usize = 5;
/// How many tags with a timing of their own are told.
const MAX_TIMED_TAGS: usize = 5;
/// The early and late notes that the share of the early ones has to rest on.
const MIN_FAST_SLOW: i64 = 500;
/// The plays in each half before a change of the distance counts.
const MIN_HALF_PLAYS: usize = 5;
/// The game means by its distances and offsets what they mean now since this version of its rules.
const MIN_RULE_VERSION: f64 = 4.0;
const MIN_OFFSET_MS: f64 = 1.0;
const GREEN_BUCKET_WIDTH: i64 = 50;
const PERCENT: f64 = 100.0;
const PERCENT_DECIMALS: i32 = 2;
const EVEN_SHARE: f64 = 0.5;
const NOT_ENOUGH_PLAYS: Notice = Notice { need: "recent_plays" };

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HabitReading {
    summary: String,
    offset_direction: String,
    offset_reasoning: String,
    green_direction: String,
    green_reasoning: String,
    notes: Vec<Insight>,
}

impl Output for HabitReading {
    const SHAPE: Shape = Shape::Object(&[
        ("summary", Shape::Text),
        ("offset_direction", Shape::Choice(&["earlier", "later", "keep"])),
        ("offset_reasoning", Shape::Text),
        ("green_direction", Shape::Choice(&["faster", "slower", "keep"])),
        ("green_reasoning", Shape::Text),
        ("notes", Shape::List(&INSIGHT)),
    ]);
}

#[derive(Debug, Serialize)]
pub struct HabitView {
    #[serde(flatten)]
    habit: Habit,
    #[serde(flatten)]
    profile: ProfileTiming,
    notice: Option<Notice>,
    ai: Option<Interpretation<HabitReading>>,
}

/// The timing of a play. The columns of its score come first.
#[derive(Clone, Debug, Default)]
#[cfg_attr(test, derive(Deserialize), serde(rename_all = "camelCase"))]
pub(super) struct TimedPlay {
    played_at: i64,
    pgreat: i32,
    great: i32,
    good: i32,
    bad: i32,
    fast: i32,
    slow: i32,
    egr: i32,
    lgr: i32,
    egd: i32,
    lgd: i32,
    ebd: i32,
    lbd: i32,
    /// The mean distance from the notes in microseconds.
    avgjudge: i64,
    auto_offset: bool,
    /// How long notes are on the lane, in milliseconds.
    green_number: Option<i32>,
    constant: bool,
    ex_score: i32,
    max_ex_score: i64,
    mean_offset_us: Option<f64>,
    rule_version: Option<f64>,
    /// What the skin showed, if there is a trace.
    #[cfg_attr(test, serde(default))]
    trace_green: Option<TraceGreen>,
    #[cfg_attr(test, serde(default))]
    trace_timing: Option<NoteTiming>,
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(test, derive(Deserialize), serde(rename_all = "camelCase"))]
struct TraceGreen {
    green: i64,
    green_ms: i64,
}

/// The timing of every note of a play that was hit well.
#[derive(Clone, Debug)]
#[cfg_attr(test, derive(Deserialize), serde(rename_all = "camelCase"))]
struct NoteTiming {
    notes: i64,
    mean_us: i64,
    stdev_us: i64,
    by_lane: Record<String, LaneNotes>,
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(test, derive(Deserialize))]
struct LaneNotes {
    notes: i64,
    mean_us: i64,
}

struct ScoreColumns {
    score_id: String,
    played_at: i64,
    pgreat: i32,
    great: i32,
    good: i32,
    bad: i32,
    fast: i32,
    slow: i32,
    egr: i32,
    lgr: i32,
    egd: i32,
    lgd: i32,
    ebd: i32,
    lbd: i32,
    avgjudge: i64,
    auto_offset: bool,
    green_number: Option<i32>,
    constant: bool,
    ex_score: i32,
    max_ex_score: i64,
    mean_offset_us: Option<Value>,
    rule_version: Option<Value>,
}

/// What a trace adds to a play.
type Traced = (TraceGreen, Option<NoteTiming>);

#[derive(Debug, Serialize)]
pub(super) struct Habit {
    plays: usize,
    from: Option<i64>,
    to: Option<i64>,
    fast_slow: FastSlow,
    offset: Offset,
    trace_timing: TraceTiming,
    avgjudge: Distance,
    green: Green,
}

#[derive(Debug, Serialize)]
struct FastSlow {
    fast: i64,
    slow: i64,
    fast_share: Option<f64>,
    grade: Evidence,
    leaning: Option<Leaning>,
    by_grade: [Sides; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Leaning {
    Fast,
    Slow,
}

#[derive(Debug, Serialize)]
struct Sides {
    grade: &'static str,
    early: i64,
    late: i64,
}

#[derive(Debug, Serialize)]
struct Offset {
    plays: usize,
    notes: i64,
    mean_offset_ms: Option<f64>,
    grade: Evidence,
    direction: Direction,
    suggested_shift_ms: Option<f64>,
    auto_adjust_plays: usize,
    source: Source,
}

/// Which way the notes should move on the screen.
#[derive(Clone, Copy, Debug, Serialize, strum::IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub(super) enum Direction {
    Earlier,
    Later,
    Keep,
}

/// What a suggestion rests on.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    Trace,
    Score,
}

#[derive(Debug, Serialize)]
struct TraceTiming {
    plays: usize,
    notes: i64,
    mean_ms: Option<f64>,
    ci_low_ms: Option<f64>,
    ci_high_ms: Option<f64>,
    grade: Evidence,
    lanes: Vec<LaneTiming>,
}

#[derive(Debug, Serialize)]
struct LaneTiming {
    key: String,
    lane: String,
    notes: i64,
    mean_ms: f64,
    deviation_ms: f64,
}

/// How far from the notes the player hits, in the older and the newer half of the plays.
#[derive(Debug, Serialize)]
struct Distance {
    plays: usize,
    older_ms: Option<f64>,
    newer_ms: Option<f64>,
    change_ms: Option<f64>,
    grade: Evidence,
}

#[derive(Debug, Serialize)]
struct Green {
    plays: usize,
    latest: Option<GreenNumber>,
    median: Option<GreenNumber>,
    constant_plays: usize,
    buckets: Vec<GreenBucket>,
}

#[derive(Debug, Serialize)]
struct GreenBucket {
    key: String,
    from: GreenEdge,
    to: GreenEdge,
    plays: usize,
    fast_share: Option<f64>,
    ex_rate: Option<f64>,
}

#[derive(Debug, Serialize)]
struct GreenEdge {
    green: i64,
    lane_ms: i64,
}

/// What the profile of the player tells about timing.
#[derive(Debug, Serialize)]
pub(super) struct ProfileTiming {
    tag_timing: Vec<TagTiming>,
    hand_timing: Vec<HandTiming>,
}

#[derive(Debug, Serialize)]
struct TagTiming {
    key: WeaknessKey,
    tag: PatternTag,
    notes: i64,
    deviation_ms: Option<f64>,
    mean_ms: f64,
    sd_ms: f64,
    fast_share: f64,
}

#[derive(Debug, Serialize)]
struct HandTiming {
    key: WeaknessKey,
    hand: &'static str,
    notes: i64,
    mean_ms: f64,
    sd_ms: f64,
    fast_share: f64,
}

struct Built {
    view: HabitView,
    digest: Value,
}

pub(super) fn feature(language: Language) -> Feature {
    Feature {
        name: "judge_habit",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 3,
        system: prompt(language),
        schema_name: "judge_habit",
        max_output_tokens: 8000,
        effort: Some(Effort::Low),
    }
}

/// How an answer has to say what the offset does.
const fn offset_effect(language: Language) -> &'static str {
    match language {
        Language::Ko => "노트가 보이는 위치를 옮긴다",
        Language::En => "it moves where the notes are seen",
        Language::Ja => "ノーツが見える位置を動かす",
    }
}

fn prompt(language: Language) -> String {
    let (effect, language) = (offset_effect(language), language.name());
    [
        "You explain the timing habits of a rhythm game (BMS) player from the totals of their recent plays.",
        DIGEST_IS_DATA_RULE,
        "`fast_slow` counts early (FAST) and late (SLOW) judgments, `offset` is the average signed timing error (positive means early) with the server suggestion (`source` says whether it rests on note-by-note traces or on score rows), `trace_timing` is the note-by-note timing of PGREAT and GREAT from traces with its 95% interval and the lanes (as played) that stray furthest from it, `avgjudge` the average distance from the note in the older and newer half of the plays, `green` the GREEN numbers the plays used.",
        &format!(r#"JUDGE OFFSET moves only where notes are drawn, never the judgment: say "{effect}", never that it moves the judgment. Raising it makes notes arrive earlier on screen, lowering it later."#),
        r#"Set `offset_direction` to the `offset.direction` given; explain it in `offset_reasoning`. When `offset.grade` is not "strong", say the evidence is not enough."#,
        "`tag_timing` (from the player's weakness profile over the last 90 days) lists pattern tags whose PGREAT to BAD timing differs from the player's own mean beyond chance: `deviation_ms` is the tag's mean error less the player's (positive means hit earlier than usual), with its mean, spread and FAST share. `hand_timing` describes each hand (keys 1-3 left, 4 shared, 5-7 right, the scratch its own). These are habits of particular patterns or hands; JUDGE OFFSET moves every note alike and cannot fix them.",
        r#"Write GREEN numbers as the GREEN value first with the lane time in milliseconds after it, for example "GREEN 300 (500 ms)". A green number with `is_estimated` true is worked out from the score row, not read from the skin: call it an estimate."#,
        &format!("Write at most {MAX_NOTES} `notes`, each with the `key` of the digest item it rests on."),
        DIGEST_KEY_RULE,
        &format!("All text is {language}; `summary` is two sentences at most."),
    ]
    .join("\n")
}

fn total<'a>(plays: impl IntoIterator<Item = &'a TimedPlay>, value: impl Fn(&TimedPlay) -> i32) -> i64 {
    plays.into_iter().map(|play| i64::from(value(play))).sum()
}

fn count_sides(plays: &[&TimedPlay]) -> (i64, i64) {
    (
        total(plays.iter().copied(), |play| play.fast),
        total(plays.iter().copied(), |play| play.slow),
    )
}

fn fast_share(fast: i64, slow: i64) -> Option<f64> {
    (fast + slow > 0).then(|| float(fast) / float(fast + slow))
}

/// The value in the middle, or the mean of the two that are there.
fn median(values: impl Iterator<Item = i64>) -> Option<f64> {
    let mut sorted: Vec<f64> = values.map(float).collect();
    sorted.sort_by(ascending);
    let middle = sorted.len() / 2;
    let upper = *sorted.get(middle)?;
    Some(if sorted.len() % 2 == 1 {
        upper
    } else {
        f64::midpoint(sorted[middle - 1], upper)
    })
}

impl TimedPlay {
    fn is_reference(&self) -> bool {
        self.rule_version.is_some_and(|version| version >= MIN_RULE_VERSION)
    }

    fn green(&self) -> Option<GreenNumber> {
        if let Some(TraceGreen { green, green_ms }) = self.trace_green {
            return Some(GreenNumber {
                green,
                lane_ms: green_ms,
                is_estimated: false,
            });
        }
        let lane_ms = self.green_number.filter(|lane_ms| *lane_ms > 0)?;
        Some(GreenNumber::estimate(lane_ms.into()))
    }
}

impl FastSlow {
    fn of(plays: &[&TimedPlay]) -> Self {
        let (fast, slow) = count_sides(plays);
        let share = fast_share(fast, slow);
        let interval = wilson_interval(float(fast), float(fast + slow));
        let grade = if count(plays.len()) < MIN_TIMING_PLAYS || fast + slow < MIN_FAST_SLOW {
            Evidence::Insufficient
        } else if interval.low > EVEN_SHARE || interval.high < EVEN_SHARE {
            Evidence::Strong
        } else {
            Evidence::Uncertain
        };
        let leaning = share.filter(|_| grade == Evidence::Strong);
        let sides = |grade, early: fn(&TimedPlay) -> i32, late: fn(&TimedPlay) -> i32| Sides {
            grade,
            early: total(plays.iter().copied(), early),
            late: total(plays.iter().copied(), late),
        };
        Self {
            fast,
            slow,
            fast_share: share.map(round_ratio),
            grade,
            leaning: leaning.map(|share| if share > EVEN_SHARE { Leaning::Fast } else { Leaning::Slow }),
            by_grade: [
                sides("great", |play| play.egr, |play| play.lgr),
                sides("good", |play| play.egd, |play| play.lgd),
                sides("bad", |play| play.ebd, |play| play.lbd),
            ],
        }
    }
}

impl TraceTiming {
    /// Plays in which the game moved the offset itself say nothing about the player.
    fn of(plays: &[TimedPlay]) -> Self {
        let timed: Vec<&NoteTiming> = plays
            .iter()
            .filter(|play| !play.auto_offset)
            .filter_map(|play| play.trace_timing.as_ref())
            .filter(|timing| timing.notes > 0)
            .collect();
        let notes: i64 = timed.iter().map(|timing| timing.notes).sum();
        let mean = (notes > 0).then(|| {
            let weighted = timed.iter().map(|timing| float(timing.mean_us) * float(timing.notes));
            sum(weighted) / float(notes)
        });
        let interval = mean.map(|mean| {
            let square = |value: f64| value * value;
            let spread = timed
                .iter()
                .map(|timing| float(timing.notes) * (square(float(timing.stdev_us)) + square(float(timing.mean_us) - mean)));
            let variance = sum(spread) / float(notes);
            let margin = WILSON_Z_95 * (variance / float(notes)).sqrt();
            (mean - margin, mean + margin)
        });
        let grade = match interval {
            _ if timing_evidence(count(timed.len()), notes) != Evidence::Strong => Evidence::Insufficient,
            Some((low, high)) if low > 0.0 || high < 0.0 => Evidence::Strong,
            _ => Evidence::Uncertain,
        };
        Self {
            plays: timed.len(),
            notes,
            mean_ms: mean.map(micros_to_millis),
            ci_low_ms: interval.map(|(low, _)| micros_to_millis(low)),
            ci_high_ms: interval.map(|(_, high)| micros_to_millis(high)),
            grade,
            lanes: biased_lanes(&timed, mean.unwrap_or_default()),
        }
    }
}

/// The lanes whose timing differs most from that of all.
fn biased_lanes(timed: &[&NoteTiming], overall_us: f64) -> Vec<LaneTiming> {
    let mut pools: Record<&str, (i64, f64)> = Record::default();
    for (lane, timing) in timed.iter().flat_map(|timing| timing.by_lane.iter()) {
        let (notes, total) = pools.get_or_insert_with(lane.as_str(), Default::default);
        *notes += timing.notes;
        *total += float(timing.mean_us) * float(timing.notes);
    }
    let lanes = pools.into_entries().into_iter().map(|(lane, (notes, total))| {
        let mean = total / float(notes);
        LaneTiming {
            key: format!("timing.lane.{lane}"),
            lane: lane.to_owned(),
            notes,
            mean_ms: micros_to_millis(mean),
            deviation_ms: micros_to_millis(mean - overall_us),
        }
    });
    let mut lanes: Vec<_> = lanes.collect();
    lanes.sort_by(|left, right| right.deviation_ms.abs().total_cmp(&left.deviation_ms.abs()));
    lanes.truncate(LANE_BIAS_TOP);
    lanes
}

impl Offset {
    /// Suggests to move the notes against the bias. The traces decide if they are clear, and otherwise the scores have to agree with each
    /// other.
    fn of(plays: &[TimedPlay], fast_slow: &FastSlow, trace: &TraceTiming) -> Self {
        let timed: Vec<(&TimedPlay, f64)> = plays
            .iter()
            .filter(|play| play.is_reference() && !play.auto_offset)
            .filter_map(|play| Some((play, play.mean_offset_us?)))
            .collect();
        let judged = |play: &TimedPlay| total([play], |play| play.pgreat + play.great + play.good + play.bad);
        let weight: i64 = timed.iter().map(|(play, _)| judged(play)).sum();
        let mean_offset_ms = (weight > 0).then(|| {
            let weighted = timed.iter().map(|(play, offset)| offset * float(judged(play)));
            micros_to_millis(sum(weighted) / float(weight))
        });
        let notes = total(timed.iter().map(|(play, _)| *play), |play| play.pgreat + play.great);
        let grade = timing_evidence(count(timed.len()), notes);

        let of_trace = trace.mean_ms.filter(|_| trace.grade == Evidence::Strong);
        let shift = -round(of_trace.or(mean_offset_ms).unwrap_or_default());
        let is_same_side = mean_offset_ms
            .zip(fast_slow.leaning)
            .is_some_and(|(offset, leaning)| (offset > 0.0) == (leaning == Leaning::Fast));
        let do_scores_agree = grade == Evidence::Strong && fast_slow.grade == Evidence::Strong && is_same_side;
        let suggested = Some(shift).filter(|shift| shift.abs() >= MIN_OFFSET_MS && (of_trace.is_some() || do_scores_agree));
        Self {
            plays: timed.len(),
            notes,
            mean_offset_ms,
            grade,
            direction: match suggested {
                Some(shift) if shift > 0.0 => Direction::Earlier,
                Some(_) => Direction::Later,
                None => Direction::Keep,
            },
            suggested_shift_ms: suggested,
            auto_adjust_plays: plays.iter().filter(|play| play.auto_offset).count(),
            source: if of_trace.is_some() { Source::Trace } else { Source::Score },
        }
    }
}

impl Distance {
    fn of(plays: &[TimedPlay]) -> Self {
        let mut judged: Vec<_> = plays.iter().filter(|play| play.is_reference() && play.avgjudge > 0).collect();
        judged.sort_by_key(|play| play.played_at);
        let half = judged.len() / 2;
        let mean = |plays: &[&TimedPlay]| {
            let total = sum(plays.iter().map(|play| float(play.avgjudge)));
            (!plays.is_empty()).then(|| micros_to_millis(total / float(count(plays.len()))))
        };
        let (older_ms, newer_ms) = (mean(&judged[..half]), mean(&judged[judged.len() - half..]));
        Self {
            plays: judged.len(),
            older_ms,
            newer_ms,
            change_ms: older_ms
                .zip(newer_ms)
                .map(|(older, newer)| round_to_decimals(newer - older, MILLIS_DECIMALS)),
            grade: if half >= MIN_HALF_PLAYS {
                Evidence::Strong
            } else {
                Evidence::Insufficient
            },
        }
    }
}

impl Green {
    fn of(plays: &[TimedPlay]) -> Self {
        let greens: Vec<_> = plays.iter().filter_map(|play| Some((play, play.green()?))).collect();
        let mut buckets: Record<i64, Vec<&TimedPlay>> = Record::default();
        for (play, green) in &greens {
            let from = green.green.div_euclid(GREEN_BUCKET_WIDTH) * GREEN_BUCKET_WIDTH;
            buckets.get_or_insert_with(from, Vec::new).push(play);
        }
        let mut buckets = buckets.into_entries();
        buckets.sort_by_key(|(from, _)| *from);
        let edge = |green: i64| GreenEdge {
            green,
            lane_ms: whole(round(float(green) / GREEN_DISPLAY_FACTOR)),
        };
        let buckets = buckets.into_iter().map(|(from, plays)| {
            let (fast, slow) = count_sides(&plays);
            GreenBucket {
                key: format!("green.{from}"),
                from: edge(from),
                to: edge(from + GREEN_BUCKET_WIDTH),
                plays: plays.len(),
                fast_share: fast_share(fast, slow).map(round_ratio),
                ex_rate: ex_rate(&plays),
            }
        });
        let medians = median(greens.iter().map(|(_, green)| green.green)).zip(median(greens.iter().map(|(_, green)| green.lane_ms)));
        Self {
            plays: greens.len(),
            latest: greens.first().map(|(_, green)| *green),
            median: medians.map(|(green, lane_ms)| GreenNumber {
                green: whole(round(green)),
                lane_ms: whole(round(lane_ms)),
                is_estimated: greens.iter().any(|(_, green)| green.is_estimated),
            }),
            constant_plays: greens.iter().filter(|(play, _)| play.constant).count(),
            buckets: buckets.collect(),
        }
    }
}

/// The score of some plays together, in percent of the highest one.
fn ex_rate(plays: &[&TimedPlay]) -> Option<f64> {
    let max: i64 = plays.iter().map(|play| play.max_ex_score).sum();
    let ex_score = total(plays.iter().copied(), |play| play.ex_score);
    (max > 0).then(|| round_to_decimals(float(ex_score) / float(max) * PERCENT, PERCENT_DECIMALS))
}

impl Habit {
    /// The latest play comes first.
    pub(super) fn of(plays: &[TimedPlay]) -> Self {
        let fast_slow = FastSlow::of(&plays.iter().collect::<Vec<_>>());
        let trace_timing = TraceTiming::of(plays);
        Self {
            plays: plays.len(),
            from: plays.last().map(|play| play.played_at),
            to: plays.first().map(|play| play.played_at),
            offset: Offset::of(plays, &fast_slow, &trace_timing),
            fast_slow,
            trace_timing,
            avgjudge: Distance::of(plays),
            green: Green::of(plays),
        }
    }

    pub(super) fn direction(&self) -> Direction {
        self.offset.direction
    }

    /// What the AI is told.
    pub(super) fn digest(&self, profile: &ProfileTiming) -> Result<Value> {
        let mut fast_slow = with_key("timing.fast_slow", &self.fast_slow)?;
        let by_grade = self.fast_slow.by_grade.iter();
        let by_grade = by_grade.map(|sides| with_key(&format!("timing.{}", sides.grade), sides));
        fast_slow["by_grade"] = by_grade.collect::<Result<Vec<_>>>()?.into();
        Ok(json!({
            "plays": { "key": "plays", "count": self.plays },
            "fast_slow": fast_slow,
            "offset": with_key("timing.offset", &self.offset)?,
            "trace_timing": with_key("timing.trace", &self.trace_timing)?,
            "avgjudge": with_key("timing.avgjudge", &self.avgjudge)?,
            "green": with_key("green", &self.green)?,
            "tag_timing": profile.tag_timing,
            "hand_timing": profile.hand_timing,
        }))
    }

    fn notice(&self) -> Option<Notice> {
        (count(self.plays) < MIN_TIMING_PLAYS).then_some(NOT_ENOUGH_PLAYS)
    }
}

impl From<&WeaknessProfile> for ProfileTiming {
    fn from(profile: &WeaknessProfile) -> Self {
        let size = |cell: &ProfileCell| cell.value.unwrap_or_default().abs();
        let cells_of = |kind: WeaknessKind| profile.cells.iter().filter(move |cell| cell.kind == kind && cell.timing.is_some());
        let mut tags: Vec<_> = cells_of(WeaknessKind::Timing)
            .filter(|cell| cell.evidence == Evidence::Strong)
            .collect();
        tags.sort_by(|left, right| size(right).total_cmp(&size(left)));
        let tags = tags.into_iter().take(MAX_TIMED_TAGS).filter_map(|cell| {
            let timing = cell.timing?;
            Some(TagTiming {
                key: cell.key,
                tag: *cell.key.tags().first()?,
                notes: cell.notes,
                deviation_ms: cell.value,
                mean_ms: timing.mean_ms,
                sd_ms: timing.sd_ms,
                fast_share: timing.fast_share,
            })
        });
        let hands = cells_of(WeaknessKind::Hand).filter_map(|cell| {
            let timing = cell.timing?;
            Some(HandTiming {
                key: cell.key,
                hand: cell.key.argument()?,
                notes: cell.notes,
                mean_ms: timing.mean_ms,
                sd_ms: timing.sd_ms,
                fast_share: timing.fast_share,
            })
        });
        Self {
            tag_timing: tags.collect(),
            hand_timing: hands.collect(),
        }
    }
}

/// Keeps the notes that the digest backs. The server decides about the direction, and the AI only explains it.
pub(super) fn refine(reading: HabitReading, keys: &BTreeSet<String>, direction: Direction) -> Option<HabitReading> {
    if is_blank(&reading.offset_reasoning) || is_blank(&reading.summary) {
        return None;
    }
    let direction: &str = direction.into();
    Some(HabitReading {
        summary: cut_text(&reading.summary, MAX_SUMMARY_LENGTH),
        offset_direction: direction.to_owned(),
        offset_reasoning: cut_text(&reading.offset_reasoning, MAX_SUMMARY_LENGTH),
        green_direction: reading.green_direction,
        green_reasoning: cut_text(&reading.green_reasoning, MAX_SUMMARY_LENGTH),
        notes: keep_insights(reading.notes, keys, MAX_NOTES),
    })
}

/// What the game writes about the offset into a score. If one of the two is something else than a number, neither counts.
pub(super) fn read_offset(mean_offset_us: Option<&Value>, rule_version: Option<&Value>) -> (Option<f64>, Option<f64>) {
    let is_wrong = |value: Option<&Value>| value.is_some_and(|value| !value.is_number());
    if is_wrong(mean_offset_us) || is_wrong(rule_version) {
        return (None, None);
    }
    (mean_offset_us.and_then(Value::as_f64), rule_version.and_then(Value::as_f64))
}

/// Keeps what this feature needs of a play, so that the rest can go.
fn timing_of(play: &AnalyzedPlay) -> Traced {
    let end = play.summary.speed.end;
    let green = TraceGreen {
        green: end.green,
        green_ms: end.lane_ms,
    };
    let timing = play.summary.metrics.as_ref().map(|metrics| {
        let lanes = metrics.timing_by_lane.iter().map(|(lane, timing)| {
            let notes = LaneNotes {
                notes: timing.notes,
                mean_us: timing.mean_us,
            };
            (lane.clone(), notes)
        });
        NoteTiming {
            notes: metrics.timing.notes,
            mean_us: metrics.timing.mean_us,
            stdev_us: metrics.timing.stdev_us,
            by_lane: lanes.collect(),
        }
    });
    (green, timing)
}

impl ScoreColumns {
    fn with_trace(self, traced: Option<Traced>) -> TimedPlay {
        let (mean_offset_us, rule_version) = read_offset(self.mean_offset_us.as_ref(), self.rule_version.as_ref());
        let (trace_green, trace_timing) = traced.map_or((None, None), |(green, timing)| (Some(green), timing));
        TimedPlay {
            played_at: self.played_at,
            pgreat: self.pgreat,
            great: self.great,
            good: self.good,
            bad: self.bad,
            fast: self.fast,
            slow: self.slow,
            egr: self.egr,
            lgr: self.lgr,
            egd: self.egd,
            lgd: self.lgd,
            ebd: self.ebd,
            lbd: self.lbd,
            avgjudge: self.avgjudge,
            auto_offset: self.auto_offset,
            green_number: self.green_number,
            constant: self.constant,
            ex_score: self.ex_score,
            max_ex_score: self.max_ex_score,
            mean_offset_us,
            rule_version,
            trace_green,
            trace_timing,
        }
    }
}

impl Rbms {
    async fn timed_plays(&self, account_id: &str) -> Result<Vec<TimedPlay>> {
        let scores = sqlx::query_as!(
            ScoreColumns,
            r#"SELECT id AS score_id, played_at, pgreat, great, good, bad, fast, slow, egr, lgr, egd, lgd, ebd, lbd, avgjudge,
                      auto_offset AS "auto_offset: bool", green_number, constant AS "constant: bool", ex_score,
                      CAST(CASE WHEN max_ex_score > 0 THEN max_ex_score ELSE notes * 2 END AS SIGNED) AS "max_ex_score!: i64",
                      JSON_EXTRACT(extra, '$.mean_offset_us') AS "mean_offset_us: Value",
                      JSON_EXTRACT(extra, '$.rule_version') AS "rule_version: Value"
               FROM rbms_score WHERE account_id = ? AND autoplay = FALSE ORDER BY played_at DESC, id DESC LIMIT ?"#,
            account_id,
            RECENT_PLAYS
        );
        let scores = scores.fetch_all(&self.services.database).await?;
        let ids: Vec<&str> = scores.iter().map(|score| score.score_id.as_str()).collect();
        let found = self.plays_of_scores(account_id, &ids).await?;
        let keep = |plays: &[AnalyzedPlay]| -> HashMap<String, Traced> {
            let timed = plays.iter().map(|play| (play.play.score_id.clone(), timing_of(play)));
            timed.collect()
        };
        let mut traced = from_plays(found, keep).await?;
        let plays = scores.into_iter().map(|score| {
            let trace = traced.remove(&score.score_id);
            score.with_trace(trace)
        });
        Ok(plays.collect())
    }

    async fn build_habit(&self, account_id: &str) -> Result<Built> {
        let habit = Habit::of(&self.timed_plays(account_id).await?);
        let profile = ProfileTiming::from(&self.weakness_profile(account_id).await?.profile);
        Ok(Built {
            digest: habit.digest(&profile)?,
            view: HabitView {
                notice: habit.notice(),
                habit,
                profile,
                ai: None,
            },
        })
    }

    /// How early and late the player hits, and what an AI has said about it before.
    pub async fn judge_habit(&self, account_id: &str, language: Language) -> Result<Shown<HabitView>> {
        let Built { view, digest } = self.build_habit(account_id).await?;
        let subject = Subject { account_id, key: SUBJECT };
        let ai = self.ai.last_interpretation(&feature(language), subject, &digest).await?;
        Ok(Shown(HabitView { ai, ..view }))
    }

    /// Lets the AI of the player explain the habits.
    pub async fn interpret_judge_habit(&self, account_id: &str, language: Language) -> Result<Shown<Interpretation<HabitReading>>> {
        let Built { view, digest } = self.build_habit(account_id).await?;
        if let Some(Notice { need }) = view.notice {
            return Err(not_enough_data(need));
        }
        let subject = Subject { account_id, key: SUBJECT };
        let (keys, direction) = (digest_keys(&digest), view.habit.direction());
        let refine = move |reading| refine(reading, &keys, direction);
        Ok(Shown(self.ai.interpret(&feature(language), subject, &digest, refine).await?))
    }
}
