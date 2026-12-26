//! Compares a trace with the run that it names. The server judges nothing again, but both have to come from the same run.

use sqlx::FromRow;

use super::input::TraceUpload;
use crate::rbms::{
    error::{Code, RbmsError},
    score::play::does_bad_take_note,
};

const LONG_END: u8 = 2;
const POOR: u8 = 5;
/// These differ where a BAD leaves its note to be judged again.
const COUNTED_WITH_KEPT_NOTES: [&str; 4] = ["judge.bad", "judge.poor", "judge.ebd", "judge.lbd"];

/// How often each judgement was given, once more on their own for those that were early and late.
#[derive(Clone, Copy, Debug, Default, FromRow)]
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct Counts {
    pgreat: i32,
    great: i32,
    good: i32,
    bad: i32,
    poor: i32,
    epg: i32,
    lpg: i32,
    egr: i32,
    lgr: i32,
    egd: i32,
    lgd: i32,
    ebd: i32,
    lbd: i32,
    empty_poor: i32,
}

/// The run as it is stored.
#[derive(Debug, FromRow)]
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct TracedScore {
    pub id: String,
    pub chart_sha256: String,
    pub chart_md5: Option<String>,
    mode: String,
    lntype: i32,
    random: String,
    scratch_auto: bool,
    pub played_at: i64,
    #[sqlx(flatten)]
    #[cfg_attr(test, serde(flatten))]
    counts: Counts,
}

/// The first thing that a trace and its run do not agree about.
#[derive(Debug, PartialEq, Eq)]
pub struct Mismatch {
    pub field: &'static str,
    pub reason: String,
}

impl From<Mismatch> for RbmsError {
    fn from(mismatch: Mismatch) -> Self {
        Self::from(Code::IrTraceMismatch)
            .with_field(mismatch.field)
            .with_reason(mismatch.reason)
    }
}

impl Counts {
    /// Adds up the notes of a trace. The run counts a note that it never came to as a late POOR if the player left, but not if an empty
    /// gauge ended it.
    pub fn of(trace: &TraceUpload) -> Self {
        let mut counts = Self {
            empty_poor: i32::try_from(trace.empty_poors.lane.len()).unwrap_or(i32::MAX),
            ..Self::default()
        };
        let has_left = trace.failed_at_ms.is_none();
        let notes = &trace.notes;
        for ((state, kind), error) in notes.state.iter().zip(&notes.kind).zip(&notes.err_us) {
            let (all, early, late) = match state {
                1 => (&mut counts.pgreat, &mut counts.epg, &mut counts.lpg),
                2 => (&mut counts.great, &mut counts.egr, &mut counts.lgr),
                3 => (&mut counts.good, &mut counts.egd, &mut counts.lgd),
                4 => (&mut counts.bad, &mut counts.ebd, &mut counts.lbd),
                _ => {
                    counts.poor += i32::from(*state == POOR || has_left && *kind != LONG_END);
                    continue;
                }
            };
            *all += 1;
            *if *error >= 0 { early } else { late } += 1;
        }
        counts
    }

    /// In the order in which they are compared, with their names in the body of a run.
    fn named(&self) -> [(&'static str, i32); 14] {
        [
            ("judge.pgreat", self.pgreat),
            ("judge.great", self.great),
            ("judge.good", self.good),
            ("judge.bad", self.bad),
            ("judge.poor", self.poor),
            ("judge.epg", self.epg),
            ("judge.lpg", self.lpg),
            ("judge.egr", self.egr),
            ("judge.lgr", self.lgr),
            ("judge.egd", self.egd),
            ("judge.lgd", self.lgd),
            ("judge.ebd", self.ebd),
            ("judge.lbd", self.lbd),
            ("judge.empty_poor", self.empty_poor),
        ]
    }
}

/// Finds out whether a trace is of another chart, was played in another way, or was judged differently than the run.
pub fn find_mismatch(trace: &TraceUpload, path_hash: &str, score: &TracedScore) -> Option<Mismatch> {
    let differ = |field, reason: &str| {
        Some(Mismatch {
            field,
            reason: reason.to_owned(),
        })
    };
    if trace.chart.sha256 != score.chart_sha256 {
        return differ("chart.sha256", "the trace names another chart than its score");
    }
    let md5 = score.chart_md5.as_deref().unwrap_or(&trace.chart.md5);
    if path_hash != score.chart_sha256 && path_hash != md5 {
        return differ("hash", "the path names another chart than the score");
    }
    let is_scratch_auto = trace.auto_lanes.contains(&true);
    let conditions = [
        ("mode", score.mode.clone(), trace.mode.clone()),
        ("lntype", score.lntype.to_string(), trace.lntype.to_string()),
        ("random", score.random.clone(), <&str>::from(trace.random).to_owned()),
        ("auto_lanes", score.scratch_auto.to_string(), is_scratch_auto.to_string()),
    ];
    if let Some((field, of_score, of_trace)) = conditions.into_iter().find(|(_, of_score, of_trace)| of_score != of_trace) {
        return differ(field, &format!("score {of_score}, trace {of_trace}"));
    }
    let does_bad_take_note = does_bad_take_note(&score.mode);
    let counted = Counts::of(trace).named();
    let mut compared = score.counts.named().into_iter().zip(counted);
    let ((field, of_score), (_, of_trace)) = compared.find(|((field, of_score), (_, of_trace))| {
        of_score != of_trace && (does_bad_take_note || !COUNTED_WITH_KEPT_NOTES.contains(field))
    })?;
    differ(field, &format!("score {of_score}, trace {of_trace}"))
}
