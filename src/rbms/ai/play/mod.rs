//! Features that read how single plays went: the report, the coach, the comparison of two plays, the habits of judgements, and advice
//! about gauges. Everything but the sentences is worked out here, and the AI only gets the numbers that its answer may repeat.

mod coach;
mod compare;
mod gauge_advice;
mod judge_habit;
mod report;
mod score;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use axum::{
    http::header::CONTENT_TYPE,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Shape, fits_line};
use crate::{
    domain::Domain,
    heavy::{self, Lane},
    javascript::text::trim,
    rbms::{
        analysis::{
            constants::MICROS_PER_MILLI,
            number::{float, round_ratio, round_to_decimals},
            pattern_tags::PatternTag,
            play_cells::EX_PER_PGREAT,
            play_metrics::{PlayMetrics, SideCounts, Tally},
            record::Record,
            sample::TagPlay,
            to_json,
        },
        error::{RbmsError, Result},
        score::play::Arrangement,
        trace::{AnalyzedPlay, AnalyzedPlays},
    },
};

pub use compare::CompareQuery;

/// Goes up when the numbers that come from analyzed plays mean something else.
const ANALYSIS_VERSION: i32 = 2;
/// How many of the latest plays the features look at.
const RECENT_PLAYS: u32 = 100;
/// The fewest analyzed plays that say something about a player.
const MIN_ANALYZED_PLAYS: usize = 5;
/// How many lanes with the largest differences are told.
const LANE_BIAS_TOP: usize = 3;
const MILLIS_DECIMALS: i32 = 1;

/// The longest texts of an answer. A longer summary is cut, and any other text that is longer is left out.
const MAX_SUMMARY_LENGTH: usize = 500;
const MAX_REASON_LENGTH: usize = 300;
const MAX_TITLE_LENGTH: usize = 80;
const MAX_BODY_LENGTH: usize = 400;

/// The gauges as the AI names them, in the order of their ids.
const GAUGES: [&str; 9] = [
    "assist_easy",
    "easy",
    "normal",
    "hard",
    "ex_hard",
    "hazard",
    "class",
    "ex_class",
    "ex_hard_class",
];
/// The lane options as the AI names them, in the order of [`Arrangement`].
const OPTIONS: [&str; 9] = [
    "off",
    "mirror",
    "random",
    "r_random",
    "s_random",
    "spiral",
    "h_random",
    "all_scratch",
    "converge",
];
/// These say little about a chart on their own.
const HIDDEN_TAGS: [PatternTag; 2] = [PatternTag::LnEnd, PatternTag::WithScratch];

const INSIGHT: Shape = Shape::Object(&[
    ("key", Shape::Text),
    ("title", Shape::Text),
    ("body", Shape::Text),
    ("tone", Shape::Choice(&["strength", "weakness", "neutral"])),
]);

/// Something that an answer says about the item of the digest with this key.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Insight {
    key: String,
    title: String,
    body: String,
    tone: String,
}

/// What is missing before an AI is asked.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Notice {
    need: &'static str,
}

/// An answer in the usual envelope, with numbers as JavaScript writes them.
pub struct Shown<T>(pub T);

#[derive(Serialize)]
struct Envelope<T> {
    success: bool,
    data: T,
}

impl<T: Serialize> IntoResponse for Shown<T> {
    fn into_response(self) -> Response {
        let envelope = Envelope {
            success: true,
            data: self.0,
        };
        match to_json(&envelope) {
            Ok(text) => ([(CONTENT_TYPE, "application/json")], text).into_response(),
            Err(error) => RbmsError::internal(error.to_string()).into_response(),
        }
    }
}

/// The judgements of some notes in several plays.
#[derive(Clone, Copy, Debug, Default)]
struct Pool {
    notes: i64,
    ex_score: i64,
    /// Early and late notes but for the best judgement, whose side says nothing.
    fast: i64,
    slow: i64,
}

impl Pool {
    fn add(&mut self, tally: &Tally) {
        let side = |side: &SideCounts| side.great + side.good + side.bad;
        self.notes += tally.notes;
        self.ex_score += tally.ex_score;
        self.fast += side(&tally.fast);
        self.slow += side(&tally.slow);
    }

    fn ex_ratio(&self) -> Option<f64> {
        ex_ratio(self.ex_score, self.notes)
    }

    fn fast_share(&self) -> Option<f64> {
        let all = self.fast + self.slow;
        (all > 0).then(|| round_ratio(float(self.fast) / float(all)))
    }
}

/// Adds up what the plays have under the same name.
fn pool_groups<'a>(groups: impl IntoIterator<Item = &'a Record<String, Tally>>) -> Record<&'a str, Pool> {
    let mut pools = Record::default();
    for (name, tally) in groups.into_iter().flat_map(Record::iter) {
        pools.get_or_insert_with(name.as_str(), Pool::default).add(tally);
    }
    pools
}

fn ex_ratio(ex_score: i64, notes: i64) -> Option<f64> {
    (notes > 0).then(|| round_ratio(float(ex_score) / float(EX_PER_PGREAT * notes)))
}

fn micros_to_millis(micros: f64) -> f64 {
    round_to_decimals(micros / float(MICROS_PER_MILLI), MILLIS_DECIMALS)
}

fn is_shown(tag: PatternTag) -> bool {
    !HIDDEN_TAGS.contains(&tag)
}

fn segment_key(id: &str) -> String {
    format!("seg.{id}")
}

/// The name of a gauge for the AI, by its id.
fn gauge_name(id: usize) -> Option<&'static str> {
    GAUGES.get(id).copied()
}

/// The name of a lane option for the AI, by the name that a play is stored with.
fn option_name(random: &str) -> Option<&'static str> {
    let option: Arrangement = random.parse().ok()?;
    OPTIONS.get(option as usize).copied()
}

/// The plays that were taken apart note by note, which are those with seven keys.
fn measured(plays: &[AnalyzedPlay]) -> Vec<(&AnalyzedPlay, &PlayMetrics)> {
    plays
        .iter()
        .filter_map(|play| Some((play, play.summary.metrics.as_ref()?)))
        .collect()
}

fn tag_play<'a>((play, metrics): &(&'a AnalyzedPlay, &'a PlayMetrics)) -> TagPlay<'a> {
    TagPlay {
        is_scratch_auto: play.summary.scratch_auto,
        overall: &metrics.overall,
        by_tag: &metrics.by_tag,
    }
}

/// Works something out from plays, and lets go of them and of their place before anything else is read.
async fn from_plays<T: Send + 'static>(found: AnalyzedPlays, work: impl FnOnce(&[AnalyzedPlay]) -> T + Send + 'static) -> Result<T> {
    let work = move || {
        let result = work(&found.plays);
        drop(found);
        result
    };
    Ok(heavy::run(Domain::Rbms, Lane::Shared, work).await?)
}

/// Puts the key that an answer may point at before the figures.
fn with_key(key: &str, figures: &impl Serialize) -> Result<Value> {
    let figures = serde_json::to_value(figures).map_err(|error| RbmsError::internal(error.to_string()))?;
    let mut keyed = Map::from_iter([("key".to_owned(), key.into())]);
    if let Value::Object(figures) = figures {
        keyed.extend(figures);
    }
    Ok(Value::Object(keyed))
}

/// Keeps what points at one of these keys and fits.
fn keep_insights(insights: Vec<Insight>, keys: &BTreeSet<String>, max: usize) -> Vec<Insight> {
    let fits = |insight: &Insight| {
        keys.contains(&insight.key) && fits_line(&insight.title, MAX_TITLE_LENGTH) && fits_line(&insight.body, MAX_BODY_LENGTH)
    };
    insights
        .into_iter()
        .filter(fits)
        .take(max)
        .map(|insight| Insight {
            title: trim(&insight.title).to_owned(),
            body: trim(&insight.body).to_owned(),
            ..insight
        })
        .collect()
}

/// Keeps a sentence if it is one line that is not too long.
fn keep_sentence(sentence: &str) -> Option<String> {
    fits_line(sentence, MAX_REASON_LENGTH).then(|| trim(sentence).to_owned())
}

fn is_blank(text: &str) -> bool {
    trim(text).is_empty()
}
