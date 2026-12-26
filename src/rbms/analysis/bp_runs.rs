use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{
    constants::{
        BP_RUN_BUCKET_KEYS, BP_RUN_BUCKETS, BP_RUN_CONTEXT_MIN, BP_RUN_MIN_REPORT, BP_RUN_TOP, CONTEXT_TOP_TAGS, MICROS_PER_MILLI,
        NPS_SUMMARY_DECIMALS, PRECEDING_NOTES, RECOVERY_STREAK,
    },
    number::{count, round_to_decimals},
    pattern_tags::{PatternTag, TagSet},
    play_cells::{Grade, TagCounts, TagNotes},
    record::Record,
};

/// A note that took a judgement.
#[derive(Clone, Copy, Debug)]
pub struct RunNote {
    pub time_us: i64,
    pub grade: Grade,
    pub tags: TagSet,
    pub nps2: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BpRun {
    pub from_ms: i64,
    pub to_ms: i64,
    pub length: i64,
    pub start_nps: f64,
    /// How many notes later the player had hit enough in a row again.
    pub recovery_notes: Option<i64>,
    pub preceding_tags: Vec<TagNotes>,
}

/// The runs of missed notes in a play.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BpRuns {
    pub histogram: Record<String, i64>,
    pub longest: i64,
    pub runs: Vec<BpRun>,
    /// The tags of the notes before the runs, each note counted once.
    pub context_tags: Record<PatternTag, i64>,
    pub context_notes: i64,
}

#[derive(Clone, Copy)]
struct Run {
    start: usize,
    length: usize,
}

fn runs_of(notes: &[RunNote]) -> Vec<Run> {
    let mut start = 0;
    let mut runs = Vec::new();
    for part in notes.chunk_by(|left, right| left.grade.is_break() == right.grade.is_break()) {
        if part[0].grade.is_break() {
            runs.push(Run { start, length: part.len() });
        }
        start += part.len();
    }
    runs
}

fn recovery_of(after: &[RunNote]) -> Option<i64> {
    let mut streak = 0;
    let at = after.iter().position(|note| {
        streak = if note.grade.is_clean() { streak + 1 } else { 0 };
        streak >= RECOVERY_STREAK
    })?;
    Some(count(at + 1))
}

/// Finds the runs of missed notes among the judged notes of a play, which are ordered by time and then lane.
pub fn compute_bp_runs(notes: &[RunNote]) -> BpRuns {
    let runs = runs_of(notes);
    let preceding = |run: &Run| run.start.saturating_sub(PRECEDING_NOTES)..run.start;

    let mut histogram = BP_RUN_BUCKET_KEYS.map(|key| (key.to_owned(), 0));
    for run in &runs {
        let bucket = BP_RUN_BUCKETS.iter().filter(|edge| count(run.length) >= **edge).count() - 1;
        histogram[bucket].1 += 1;
    }

    let context: HashSet<usize> = runs
        .iter()
        .filter(|run| run.length >= BP_RUN_CONTEXT_MIN)
        .flat_map(preceding)
        .collect();
    let mut listed: Vec<_> = runs.iter().filter(|run| run.length >= BP_RUN_MIN_REPORT).collect();
    listed.sort_by_key(|run| -count(run.length));
    listed.truncate(BP_RUN_TOP);

    BpRuns {
        histogram: histogram.into_iter().collect(),
        longest: runs.iter().map(|run| count(run.length)).max().unwrap_or_default(),
        runs: listed
            .into_iter()
            .map(|run| {
                let end = run.start + run.length;
                BpRun {
                    from_ms: notes[run.start].time_us.div_euclid(MICROS_PER_MILLI),
                    to_ms: notes[end - 1].time_us.div_euclid(MICROS_PER_MILLI),
                    length: count(run.length),
                    start_nps: round_to_decimals(notes[run.start].nps2, NPS_SUMMARY_DECIMALS),
                    recovery_notes: recovery_of(&notes[end..]),
                    preceding_tags: notes[preceding(run)]
                        .iter()
                        .map(|note| note.tags)
                        .collect::<TagCounts>()
                        .top(CONTEXT_TOP_TAGS),
                }
            })
            .collect(),
        context_tags: context.iter().map(|index| notes[*index].tags).collect::<TagCounts>().to_record(),
        context_notes: count(context.len()),
    }
}
