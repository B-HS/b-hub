//! Compares a play with the best other one of the player, or with that of a rival, part by part.

use std::{cmp::Reverse, collections::BTreeSet};

use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::{Value, json};

use super::{
    ANALYSIS_VERSION, MAX_REASON_LENGTH, MAX_SUMMARY_LENGTH, Notice, Shown, is_blank, is_shown, keep_sentence, micros_to_millis,
    score::PlayScore, segment_key,
};
use crate::{
    extract::Reason,
    rbms::{
        Account, Rbms,
        ai::{
            DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, Output, Shape, Subject, cut_text,
            not_enough_data,
        },
        analysis::{
            number::float,
            play_cells::TagNotes,
            play_metrics::{PlayMetrics, Segment},
        },
        error::Result,
        score::play::{Lamp, assist_grade},
        trace::{AnalyzedPlay, RivalSegment, RivalSegments, TracedPlay},
    },
};

/// The AI is told of so many parts at most.
const MAX_GAPS: usize = 5;
const MAX_LOGIN_ID_LENGTH: usize = 64;
const NO_TRACE: Notice = Notice { need: "play_trace" };
/// There is no play whose parts could be compared.
const NOTHING_TO_COMPARE: &str = "comparable_play";

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Explanation {
    summary: String,
    gaps: Vec<GapNote>,
    takeaway: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct GapNote {
    segment_id: String,
    explanation: String,
}

impl Output for Explanation {
    const SHAPE: Shape = Shape::Object(&[
        ("summary", Shape::Text),
        (
            "gaps",
            Shape::List(&Shape::Object(&[("segment_id", Shape::Text), ("explanation", Shape::Text)])),
        ),
        ("takeaway", Shape::Text),
    ]);
}

/// With whom a play is compared. Without a query that is the player.
#[derive(Clone, Debug, Default, Deserialize, Validate)]
pub struct CompareQuery {
    #[serde(default, deserialize_with = "deserialize_opponent")]
    #[garde(skip)]
    pub(super) against: Opponent,
    /// The id with which the rival signs in.
    #[serde(default, deserialize_with = "deserialize_present")]
    #[garde(inner(custom(check_login_id)))]
    pub(super) rival: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, strum::EnumString, strum::IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Opponent {
    /// The best other play of the player.
    #[default]
    Best,
    Rival,
}

#[derive(Debug, Serialize)]
pub struct CompareView {
    against: Opponent,
    base: Side,
    target: Option<Side>,
    mode: Mode,
    reason: Option<Obstacle>,
    segments: Vec<ComparedSegment>,
    gap_segments: Vec<String>,
    totals: Option<BothTotals>,
    rivals: Vec<RivalView>,
    notice: Option<Notice>,
    ai: Option<Interpretation<Explanation>>,
}

/// How much could be compared.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Segments,
    Totals,
    None,
}

/// Why the parts of the plays could not be compared.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Obstacle {
    NoOtherPlay,
    NoteLayoutDiffers,
    RivalNotSharing,
    RivalNoTrace,
    RivalNoRecord,
    NotARival,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Who {
    Me,
    Rival,
}

/// One of the two plays.
#[derive(Clone, Debug, Serialize)]
struct Side {
    who: Who,
    login_id: String,
    /// Nothing for a rival.
    score_id: Option<String>,
    played_at: i64,
    lamp: Lamp,
    ex_score: i32,
    random: String,
    scratch_auto: bool,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct Totals {
    lamp: Lamp,
    assist_grade: i8,
    ex_score: i32,
    minbp: i32,
    pgreat: i64,
    great: i64,
    good: i64,
    bad: i64,
    poor: i64,
}

#[derive(Debug, Serialize)]
struct BothTotals {
    base: Totals,
    target: Totals,
}

#[derive(Debug, Serialize)]
struct RivalView {
    login_id: String,
    name: String,
    allows_segments: bool,
}

/// A part of the play next to the same part of the other one.
#[derive(Clone, Debug, Serialize)]
struct ComparedSegment {
    key: String,
    id: String,
    from_ms: i64,
    to_ms: i64,
    chart_notes: i64,
    peak_nps: f64,
    /// How early the player hit here on average.
    mean_err_ms: Option<f64>,
    /// How much better this play was. Nothing where one of the two never came.
    ex_diff: Option<i64>,
    bp_diff: Option<i64>,
    cumulative_ex_diff: Option<i64>,
    top_tags: Vec<TagNotes>,
}

/// What a part of the other play counts, which is all that a rival shows.
#[derive(Clone, Copy, Debug)]
struct SegmentCounts {
    chart_notes: i64,
    notes: i64,
    ex_score: i64,
    bp: i64,
}

/// The best result of somebody on a chart, which everybody may see.
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub(super) struct PublicBest {
    score_id: String,
    played_at: i64,
    clear: i8,
    gauge: i8,
    ex_score: i32,
    minbp: i32,
    random: String,
    scratch_auto: bool,
    pgreat: i32,
    great: i32,
    good: i32,
    bad: i32,
    poor: i32,
}

#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub(super) struct Rival {
    #[cfg_attr(test, serde(rename = "userId"))]
    id: String,
    pub(super) login_id: String,
    name: String,
    /// Whether the two are rivals of each other and this one agreed to it.
    allows_segments: bool,
}

/// Something that a play offers for the comparison.
struct Offer<T> {
    side: Side,
    score_id: String,
    content: T,
}

/// The other play. What is known of its parts and its totals may come from two different ones, of which only one is shown.
#[derive(Default)]
pub(super) struct Target {
    segments: Option<Offer<Vec<SegmentCounts>>>,
    totals: Option<Offer<Totals>>,
    obstacle: Option<Obstacle>,
}

pub(super) struct Comparison {
    pub(super) view: CompareView,
    /// What the AI is told and what its answer is stored under, if there are differences to explain.
    pub(super) question: Option<Question>,
}

pub(super) struct Question {
    pub(super) digest: Value,
    pub(super) subject_key: String,
}

pub(super) fn feature(language: Language) -> Feature {
    Feature {
        name: "play_compare",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 3,
        system: prompt(language.name()),
        schema_name: "play_compare",
        max_output_tokens: 6000,
        effort: Some(Effort::Low),
    }
}

fn prompt(language: &str) -> String {
    [
        "You explain where one play of a rhythm game (BMS) chart gained or lost against another play of the same chart.",
        DIGEST_IS_DATA_RULE,
        "`gaps` are the time segments with the largest differences: `ex_diff` and `bp_diff` are this play minus the other (a positive `ex_diff` means this play scored more EX there), `cumulative_ex_diff` is the difference summed up to the end of the segment, and `top_tags` are the main pattern tags of this play there.",
        "Each gap also gives `peak_nps`, the highest local density of the segment in notes per second (a centred 2 second window, the same in both plays since the chart is the same), and `mean_err_ms`, the mean timing error of this play's PGREAT to BAD notes there in milliseconds (positive is early, null with none).",
        "`overall.ex_diff` is the sum of `ex_diff` over the `overall.compared_segments` segments both plays reached. A segment one of the plays never reached (it left or its gauge ran out first) is left out of that sum and of `gaps`; do not say anything about such segments.",
        "The other play is the player's own best or a rival who chose to share segment totals; nothing else of the rival is known. Lane options of the two plays may differ.",
        &format!("For each gap you talk about write `segment_id` exactly as given and one {language} sentence `explanation`; at most {MAX_GAPS}. `takeaway` is one {language} sentence on what to practise."),
        DIGEST_KEY_RULE,
        &format!("All text is {language}; `summary` is two sentences at most."),
    ]
    .join("\n")
}

/// Reads the name as a text first, so that a mistake is found at the right place.
fn deserialize_opponent<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Opponent, D::Error> {
    String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
}

/// Reads a text that may be missing, but is not `null`.
fn deserialize_present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

fn check_login_id(id: &str, (): &()) -> garde::Result {
    let is_known = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
    if (1..=MAX_LOGIN_ID_LENGTH).contains(&id.len()) && id.bytes().all(is_known) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

impl From<&Segment> for SegmentCounts {
    fn from(segment: &Segment) -> Self {
        Self {
            chart_notes: segment.chart_notes,
            notes: segment.notes,
            ex_score: segment.ex_score,
            bp: segment.bp,
        }
    }
}

impl From<&RivalSegment> for SegmentCounts {
    fn from(segment: &RivalSegment) -> Self {
        Self {
            chart_notes: segment.chart_notes,
            notes: segment.notes,
            ex_score: segment.ex_score,
            bp: segment.bp,
        }
    }
}

impl From<&PlayScore> for Totals {
    fn from(score: &PlayScore) -> Self {
        Self {
            lamp: Lamp::from_id(score.clear),
            assist_grade: assist_grade(score.clear, score.gauge),
            ex_score: score.ex_score,
            minbp: score.minbp,
            pgreat: score.pgreat.into(),
            great: score.great.into(),
            good: score.good.into(),
            bad: score.bad.into(),
            poor: score.poor.into(),
        }
    }
}

impl From<&PublicBest> for Totals {
    fn from(best: &PublicBest) -> Self {
        Self {
            lamp: Lamp::from_id(best.clear),
            assist_grade: assist_grade(best.clear, best.gauge),
            ex_score: best.ex_score,
            minbp: best.minbp,
            pgreat: best.pgreat.into(),
            great: best.great.into(),
            good: best.good.into(),
            bad: best.bad.into(),
            poor: best.poor.into(),
        }
    }
}

impl From<(&TracedPlay, &PlayMetrics)> for Totals {
    fn from((play, PlayMetrics { overall, .. }): (&TracedPlay, &PlayMetrics)) -> Self {
        Self {
            lamp: Lamp::from_id(play.clear),
            assist_grade: assist_grade(play.clear, play.gauge),
            ex_score: play.ex_score,
            minbp: play.minbp,
            pgreat: overall.pgreat,
            great: overall.great,
            good: overall.good,
            bad: overall.bad,
            poor: overall.poor,
        }
    }
}

impl PublicBest {
    fn offer(self, who: Who, login_id: &str) -> Offer<Totals> {
        Offer {
            content: Totals::from(&self),
            side: Side {
                who,
                login_id: login_id.to_owned(),
                score_id: matches!(who, Who::Me).then(|| self.score_id.clone()),
                played_at: self.played_at,
                lamp: Lamp::from_id(self.clear),
                ex_score: self.ex_score,
                random: self.random,
                scratch_auto: self.scratch_auto,
            },
            score_id: self.score_id,
        }
    }
}

impl Target {
    pub(super) fn missing(obstacle: Obstacle) -> Self {
        Self {
            obstacle: Some(obstacle),
            ..Self::default()
        }
    }

    /// The other play of the player with figures for every note. Nothing if there are none.
    pub(super) fn of_play(login_id: &str, best: &AnalyzedPlay) -> Option<Self> {
        let AnalyzedPlay { play, summary } = best;
        let metrics = summary.metrics.as_ref()?;
        let side = Side {
            who: Who::Me,
            login_id: login_id.to_owned(),
            score_id: Some(play.score_id.clone()),
            played_at: play.played_at,
            lamp: Lamp::from_id(play.clear),
            ex_score: play.ex_score,
            random: play.random.clone(),
            scratch_auto: play.scratch_auto,
        };
        Some(Self {
            segments: Some(Offer {
                side: side.clone(),
                score_id: play.score_id.clone(),
                content: metrics.segments.iter().map(Into::into).collect(),
            }),
            totals: Some(Offer {
                side,
                score_id: play.score_id.clone(),
                content: Totals::from((play, metrics)),
            }),
            obstacle: None,
        })
    }

    /// The best result of the player, unless that is the play itself.
    pub(super) fn of_own_best(login_id: &str, base: &PlayScore, best: Option<PublicBest>) -> Self {
        let Some(best) = best.filter(|best| best.score_id != base.score_id) else {
            return Self::missing(Obstacle::NoOtherPlay);
        };
        Self {
            totals: Some(best.offer(Who::Me, login_id)),
            ..Self::default()
        }
    }

    pub(super) fn of_rival(rival: &Rival, shared: RivalSegments, best: Option<PublicBest>) -> Self {
        let totals = best.map(|best| best.offer(Who::Rival, &rival.login_id));
        let obstacle = match (&shared, &totals) {
            (RivalSegments::Shown(_), _) => None,
            (_, None) => Some(Obstacle::RivalNoRecord),
            (RivalSegments::Missing, _) => Some(Obstacle::RivalNoTrace),
            (RivalSegments::Hidden, _) => Some(Obstacle::RivalNotSharing),
        };
        let segments = match shared {
            RivalSegments::Shown(play) => Some(Offer {
                side: Side {
                    who: Who::Rival,
                    login_id: rival.login_id.clone(),
                    score_id: None,
                    played_at: play.played_at,
                    lamp: Lamp::from_id(play.clear),
                    ex_score: play.ex_score,
                    random: play.random,
                    scratch_auto: play.scratch_auto,
                },
                content: play.segments.iter().map(Into::into).collect(),
                score_id: play.score_id,
            }),
            _ => None,
        };
        Self {
            segments,
            totals,
            obstacle,
        }
    }
}

/// How many parts a play got through. One that ended early says nothing about the notes that never came.
fn count_reached(segments: impl IntoIterator<Item = SegmentCounts>) -> usize {
    segments
        .into_iter()
        .take_while(|segment| segment.notes >= segment.chart_notes)
        .count()
}

/// Puts the parts of two plays side by side. Lane options never move a note in time, so the parts of the same chart have the same notes.
/// If they do not, for example because the game played the scratch in one of them, there is nothing to compare.
fn compare_segments(base: &[Segment], other: &[SegmentCounts]) -> Option<Vec<ComparedSegment>> {
    let has_same_notes = base.iter().zip(other).all(|(base, other)| base.chart_notes == other.chart_notes);
    if base.len() != other.len() || !has_same_notes {
        return None;
    }
    let reached = count_reached(base.iter().map(Into::into)).min(count_reached(other.iter().copied()));
    let mut cumulative = 0;
    let compared = base.iter().zip(other).enumerate().map(|(index, (base, other))| {
        let is_reached = index < reached;
        let ex_diff = is_reached.then(|| base.ex_score - other.ex_score);
        cumulative += ex_diff.unwrap_or_default();
        ComparedSegment {
            key: segment_key(&base.id),
            id: base.id.clone(),
            from_ms: base.from_ms,
            to_ms: base.to_ms,
            chart_notes: base.chart_notes,
            peak_nps: base.peak_nps,
            mean_err_ms: base.mean_err_us.map(|micros| micros_to_millis(float(micros))),
            ex_diff,
            bp_diff: is_reached.then(|| base.bp - other.bp),
            cumulative_ex_diff: is_reached.then_some(cumulative),
            top_tags: base.top_tags.iter().copied().filter(|tag| is_shown(tag.tag)).collect(),
        }
    });
    Some(compared.collect())
}

/// The parts that differ most, by the score and then by the mistakes.
fn largest_gaps(segments: &[ComparedSegment]) -> Vec<String> {
    let size = |segment: &ComparedSegment| Some((segment.ex_diff?.abs(), segment.bp_diff?.abs()));
    let mut gaps: Vec<_> = segments.iter().filter_map(|segment| Some((size(segment)?, segment))).collect();
    gaps.retain(|(size, _)| *size != (0, 0));
    gaps.sort_by_key(|(size, _)| Reverse(*size));
    gaps.into_iter().take(MAX_GAPS).map(|(_, segment)| segment.id.clone()).collect()
}

fn describe_gap(segment: &ComparedSegment) -> Value {
    json!({
        "key": segment.key,
        "segment_id": segment.id,
        "from_ms": segment.from_ms,
        "to_ms": segment.to_ms,
        "ex_diff": segment.ex_diff,
        "bp_diff": segment.bp_diff,
        "cumulative_ex_diff": segment.cumulative_ex_diff,
        "top_tags": segment.top_tags,
        "peak_nps": segment.peak_nps,
        "mean_err_ms": segment.mean_err_ms,
    })
}

/// What the AI is told. It hears nothing of a rival but that it is one.
fn digest_of(base: &Side, target: &Side, segments: &[ComparedSegment], gaps: &[String]) -> Value {
    let target = match target.who {
        Who::Me => json!({
            "key": "target",
            "who": target.who,
            "ex_score": target.ex_score,
            "lamp": target.lamp,
            "random": target.random,
        }),
        Who::Rival => json!({ "key": "target", "who": target.who }),
    };
    let differences: Vec<i64> = segments.iter().filter_map(|segment| segment.ex_diff).collect();
    let gaps = segments.iter().filter(|segment| gaps.contains(&segment.id)).map(describe_gap);
    json!({
        "base": {
            "key": "base",
            "ex_score": base.ex_score,
            "lamp": base.lamp,
            "random": base.random,
            "scratch_auto": base.scratch_auto,
        },
        "target": target,
        "overall": { "key": "overall", "ex_diff": differences.iter().sum::<i64>(), "compared_segments": differences.len() },
        "gaps": gaps.collect::<Value>(),
    })
}

impl Comparison {
    /// Compares the parts of the plays if both have some, and otherwise what is known of them as a whole.
    pub(super) fn of(
        score: &PlayScore,
        login_id: &str,
        play: Option<&AnalyzedPlay>,
        against: Opponent,
        target: Target,
        rivals: Vec<Rival>,
    ) -> Self {
        let base = Side {
            who: Who::Me,
            login_id: login_id.to_owned(),
            score_id: Some(score.score_id.clone()),
            played_at: score.played_at,
            lamp: Lamp::from_id(score.clear),
            ex_score: score.ex_score,
            random: score.random.clone(),
            scratch_auto: score.scratch_auto,
        };
        let segments = play.and_then(|play| play.summary.metrics.as_ref()).map(|metrics| &metrics.segments);
        let both = segments.zip(target.segments);
        let is_comparable = both.is_some();
        let compared = both.and_then(|(segments, offer)| Some((compare_segments(segments, &offer.content)?, offer.side, offer.score_id)));

        let has_segments = compared.is_some();
        let reason = if is_comparable && !has_segments {
            Some(Obstacle::NoteLayoutDiffers)
        } else {
            target.obstacle.filter(|_| !has_segments)
        };
        let (segments, shown, totals) = match (compared, target.totals) {
            (Some((segments, side, score_id)), _) => (segments, Some((side, score_id)), None),
            (None, Some(offer)) => {
                let totals = BothTotals {
                    base: Totals::from(score),
                    target: offer.content,
                };
                (Vec::new(), Some((offer.side, offer.score_id)), Some(totals))
            }
            (None, None) => (Vec::new(), None, None),
        };
        let gap_segments = largest_gaps(&segments);
        let question = shown
            .as_ref()
            .filter(|_| !gap_segments.is_empty())
            .map(|(side, target_id)| Question {
                digest: digest_of(&base, side, &segments, &gap_segments),
                subject_key: format!("cmp:{}:{}:{target_id}", score.score_id, <&str>::from(against)),
            });
        let mode = match (has_segments, &totals) {
            (true, _) => Mode::Segments,
            (false, Some(_)) => Mode::Totals,
            (false, None) => Mode::None,
        };
        let rivals = rivals.into_iter().map(|rival| RivalView {
            login_id: rival.login_id,
            name: rival.name,
            allows_segments: rival.allows_segments,
        });
        let view = CompareView {
            against,
            base,
            target: shown.map(|(side, _)| side),
            mode,
            reason,
            segments,
            gap_segments,
            totals,
            rivals: rivals.collect(),
            notice: play.is_none().then_some(NO_TRACE),
            ai: None,
        };
        Self { view, question }
    }
}

/// Keeps what is said about the largest differences. An answer about none of them is refused.
pub(super) fn refine(explanation: Explanation, gaps: &BTreeSet<String>) -> Option<Explanation> {
    let notes = explanation.gaps.into_iter().filter(|gap| gaps.contains(&gap.segment_id));
    let notes = notes.filter_map(|GapNote { segment_id, explanation }| {
        Some(GapNote {
            explanation: keep_sentence(&explanation)?,
            segment_id,
        })
    });
    let notes: Vec<_> = notes.take(MAX_GAPS).collect();
    (!is_blank(&explanation.summary) && !notes.is_empty()).then(|| Explanation {
        summary: cut_text(&explanation.summary, MAX_SUMMARY_LENGTH),
        gaps: notes,
        takeaway: cut_text(&explanation.takeaway, MAX_REASON_LENGTH),
    })
}

impl Rbms {
    async fn public_best(&self, account_id: &str, base: &PlayScore) -> Result<Option<PublicBest>> {
        let best = sqlx::query_as!(
            PublicBest,
            r#"SELECT best.score_id, score.played_at, best.clear, score.gauge, best.ex_score, best.minbp, score.random,
                      best.scratch_auto AS "scratch_auto: bool", score.pgreat, score.great, score.good, score.bad, score.poor
               FROM rbms_chart_best best JOIN rbms_score score ON score.id = best.score_id
               WHERE best.chart_sha256 = ? AND best.account_id = ? AND best.scratch_auto = ?"#,
            base.chart_sha256,
            account_id,
            base.scratch_auto
        );
        Ok(best.fetch_optional(&self.services.database).await?)
    }

    async fn rivals_to_compare(&self, account_id: &str) -> Result<Vec<Rival>> {
        let rivals = sqlx::query_as!(
            Rival,
            r#"SELECT account.id, account.login_id, account.name,
                      COALESCE(setting.rival_segments, FALSE) AND other.account_id IS NOT NULL AS "allows_segments!: bool"
               FROM rbms_rival rival
               JOIN rbms_account account ON account.id = rival.rival_account_id
               LEFT JOIN rbms_play_share_setting setting ON setting.account_id = rival.rival_account_id
               LEFT JOIN rbms_rival other ON other.account_id = rival.rival_account_id AND other.rival_account_id = rival.account_id
               WHERE rival.account_id = ? ORDER BY account.login_id"#,
            account_id
        );
        Ok(rivals.fetch_all(&self.services.database).await?)
    }

    async fn find_target(&self, account: &Account, query: &CompareQuery, base: &PlayScore, rivals: &[Rival]) -> Result<Target> {
        let (chart, is_scratch_auto) = (base.chart_sha256.as_str(), base.scratch_auto);
        if query.against == Opponent::Best {
            let best = self.best_play(&account.id, chart, is_scratch_auto, Some(&base.score_id)).await?;
            if let Some(target) = best.and_then(|best| Target::of_play(&account.login_id, &best)) {
                return Ok(target);
            }
            let best = self.public_best(&account.id, base).await?;
            return Ok(Target::of_own_best(&account.login_id, base, best));
        }
        let Some(rival) = rivals.iter().find(|rival| Some(&rival.login_id) == query.rival.as_ref()) else {
            return Ok(Target::missing(Obstacle::NotARival));
        };
        let shared = self.rival_segments(&account.id, &rival.id, chart, is_scratch_auto).await?;
        Ok(Target::of_rival(rival, shared, self.public_best(&rival.id, base).await?))
    }

    async fn build_comparison(&self, account: &Account, score_id: &str, query: &CompareQuery) -> Result<Comparison> {
        let score = self.play_score(&account.id, score_id).await?;
        let play = self.play_of_score(&account.id, score_id).await?;
        let rivals = self.rivals_to_compare(&account.id).await?;
        let target = self.find_target(account, query, &score, &rivals).await?;
        Ok(Comparison::of(
            &score,
            &account.login_id,
            play.as_ref(),
            query.against,
            target,
            rivals,
        ))
    }

    /// A play next to another one, and what an AI has said about the differences before.
    pub async fn play_comparison(
        &self,
        account: &Account,
        score_id: &str,
        query: &CompareQuery,
        language: Language,
    ) -> Result<Shown<CompareView>> {
        let Comparison { view, question } = self.build_comparison(account, score_id, query).await?;
        let Some(Question { digest, subject_key }) = question else {
            return Ok(Shown(view));
        };
        let subject = Subject {
            account_id: &account.id,
            key: &subject_key,
        };
        let ai = self.ai.last_interpretation(&feature(language), subject, &digest).await?;
        Ok(Shown(CompareView { ai, ..view }))
    }

    /// Lets the AI of the player explain the differences.
    pub async fn interpret_play_comparison(
        &self,
        account: &Account,
        score_id: &str,
        query: &CompareQuery,
        language: Language,
    ) -> Result<Shown<Interpretation<Explanation>>> {
        let Comparison { view, question } = self.build_comparison(account, score_id, query).await?;
        let Some(Question { digest, subject_key }) = question else {
            return Err(not_enough_data(NOTHING_TO_COMPARE));
        };
        let subject = Subject {
            account_id: &account.id,
            key: &subject_key,
        };
        let gaps = view.gap_segments.into_iter().collect();
        let refine = move |explanation| refine(explanation, &gaps);
        Ok(Shown(self.ai.interpret(&feature(language), subject, &digest, refine).await?))
    }
}
