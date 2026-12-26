use serde::{Deserialize, Serialize};
use strum::VariantArray;

use super::{
    constants::{MIN_TAG_NOTES, MIN_TAG_PLAYS, MIN_TIMING_NOTES, MIN_TIMING_PLAYS, WILSON_Z_95},
    number::{count, float, round_ratio, sum},
    pattern_tags::PatternTag,
    play_cells::EX_PER_PGREAT,
    play_metrics::Tally,
    record::Record,
};

/// How far a claim may go.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    Strong,
    Uncertain,
    Insufficient,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Leaning {
    Weakness,
    Strength,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Interval {
    pub low: f64,
    pub high: f64,
}

/// The range that a share lies in, by the score interval of Wilson at 95%.
pub fn wilson_interval(successes: f64, trials: f64) -> Interval {
    if trials <= 0.0 {
        return Interval { low: 0.0, high: 1.0 };
    }
    let z = WILSON_Z_95;
    let share = successes / trials;
    let z_squared = z * z;
    let denominator = 1.0 + z_squared / trials;
    let center = (share + z_squared / (2.0 * trials)) / denominator;
    let margin = z * (share * (1.0 - share) / trials + z_squared / (4.0 * trials * trials)).sqrt() / denominator;
    Interval {
        low: (center - margin).max(0.0),
        high: (center + margin).min(1.0),
    }
}

/// The judgements of one play.
#[derive(Clone, Copy, Debug)]
pub struct TagPlay<'a> {
    pub is_scratch_auto: bool,
    pub overall: &'a Tally,
    pub by_tag: &'a Record<PatternTag, Tally>,
}

/// What the plays of a player say about a tag, compared with the same plays as a whole.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct TagEvidence {
    pub notes: i64,
    pub plays: i64,
    /// The plays that say nothing about the scratch, as the game played it.
    pub auto_plays: i64,
    pub ex_ratio: f64,
    pub baseline_ex_ratio: f64,
    pub residual: f64,
    pub grade: Evidence,
    pub leaning: Option<Leaning>,
}

fn evidence_of(plays: &[TagPlay<'_>], tag: PatternTag) -> TagEvidence {
    let counted: Vec<_> = plays.iter().filter(|play| !(play.is_scratch_auto && tag.is_scratch())).collect();
    let samples: Vec<_> = counted
        .iter()
        .filter_map(|play| {
            let tally = play.by_tag.get(&tag)?;
            (tally.notes > 0 && play.overall.notes > 0).then_some((tally, play.overall))
        })
        .collect();
    let notes: i64 = samples.iter().map(|(tally, _)| tally.notes).sum();
    let ex_score: i64 = samples.iter().map(|(tally, _)| tally.ex_score).sum();
    let ex_max = float(EX_PER_PGREAT * notes);
    let weighted = sum(samples
        .iter()
        .map(|(tally, overall)| float(tally.notes) * float(overall.ex_score) / float(EX_PER_PGREAT * overall.notes)));
    let (ex_ratio, baseline) = if notes > 0 {
        (float(ex_score) / ex_max, weighted / float(notes))
    } else {
        (0.0, 0.0)
    };
    let residual = ex_ratio - baseline;
    let interval = wilson_interval(float(ex_score), ex_max);
    let is_separated = baseline < interval.low || baseline > interval.high;
    let grade = if notes < MIN_TAG_NOTES || count(samples.len()) < MIN_TAG_PLAYS {
        Evidence::Insufficient
    } else if is_separated {
        Evidence::Strong
    } else {
        Evidence::Uncertain
    };
    let leaning = if residual < 0.0 { Leaning::Weakness } else { Leaning::Strength };
    TagEvidence {
        notes,
        plays: count(samples.len()),
        auto_plays: count(plays.len() - counted.len()),
        ex_ratio: round_ratio(ex_ratio),
        baseline_ex_ratio: round_ratio(baseline),
        residual: round_ratio(residual),
        grade,
        leaning: (grade == Evidence::Strong).then_some(leaning),
    }
}

/// How a player does at each tag. The plays are compared with themselves, so harder charts do not look like a weakness.
pub fn aggregate_tag_evidence(plays: &[TagPlay<'_>]) -> Record<PatternTag, TagEvidence> {
    PatternTag::VARIANTS.iter().map(|tag| (*tag, evidence_of(plays, *tag))).collect()
}

/// Whether there is enough timing to suggest an offset.
pub fn timing_evidence(plays: i64, notes: i64) -> Evidence {
    if plays >= MIN_TIMING_PLAYS && notes >= MIN_TIMING_NOTES {
        Evidence::Strong
    } else {
        Evidence::Insufficient
    }
}
