//! Which runs are believed, and which of them count for the rankings.

use serde::{Deserialize, Serialize};

use super::{
    input::{PlayOptions, ScoreSubmission},
    play::{Judgements, Lamp, does_bad_take_note},
};
use crate::rbms::error::RbmsError;

const EX_PER_NOTE: i64 = 2;
const NEUTRAL_JUDGE_RATE: i32 = 100;
/// The rule that the rankings compare scores of. Runs that name none are of it.
const RANKED_RULE: &str = "BEATORAJA";
const SCRATCH_AUTO_TAG: &str = "AUTO_SCRATCH";
const BATTLE_TAG: &str = "BATTLE";

/// Why a run differs from others. The game does not send the replay of one with a flag that it does not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, strum::IntoStaticStr)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "snake_case")]
pub enum Flag {
    Autoplay,
    ScratchAuto,
    Assist,
    JudgeWidth,
    TotalOverride,
    JudgeRule,
    UnknownBuild,
    /// Nobody was signed in. The server no longer takes such runs, but older ones are stored.
    Guest,
}

/// What an administrator thinks of the build that a run was played with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildTrust {
    Trusted,
    Unknown,
    Untrusted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub is_ranked: bool,
    pub flags: Vec<Flag>,
}

impl Flag {
    pub const fn blocks_rank(self) -> bool {
        !matches!(self, Self::ScratchAuto | Self::UnknownBuild)
    }
}

/// Whether the turntable was played by the game. Such runs have rankings of their own.
pub fn is_scratch_auto(is_option_on: bool, assist: &[String]) -> bool {
    is_option_on || assist.iter().any(|tag| tag == SCRATCH_AUTO_TAG)
}

pub fn assist_flags(is_scratch_auto: bool, assist: &[String]) -> impl Iterator<Item = Flag> {
    let has_other = assist.iter().any(|tag| tag != SCRATCH_AUTO_TAG);
    [is_scratch_auto.then_some(Flag::ScratchAuto), has_other.then_some(Flag::Assist)]
        .into_iter()
        .flatten()
}

pub fn judge_rule_flag(rule: &str) -> Option<Flag> {
    (!rule.is_empty() && !rule.eq_ignore_ascii_case(RANKED_RULE)).then_some(Flag::JudgeRule)
}

pub fn build_flag(trust: BuildTrust) -> Option<Flag> {
    (trust != BuildTrust::Trusted).then_some(Flag::UnknownBuild)
}

impl Verdict {
    /// Decides about a run with these flags.
    pub fn of(flags: Vec<Flag>, trust: BuildTrust, is_build_required: bool) -> Self {
        let is_build_fine = match trust {
            BuildTrust::Trusted => true,
            BuildTrust::Unknown => !is_build_required,
            BuildTrust::Untrusted => false,
        };
        Self {
            is_ranked: is_build_fine && !flags.iter().any(|flag| flag.blocks_rank()),
            flags,
        }
    }

    /// Decides about a course, which has fewer flags than a chart. How a chart was judged is not told about one.
    pub fn of_course(scratch_auto: bool, assist: &[String], rule: &str, trust: BuildTrust, is_build_required: bool) -> Self {
        let flags = assist_flags(is_scratch_auto(scratch_auto, assist), assist)
            .chain(judge_rule_flag(rule))
            .chain(build_flag(trust));
        Self::of(flags.collect(), trust, is_build_required)
    }

    pub fn of_score(options: &PlayOptions, rule: &str, trust: BuildTrust, is_build_required: bool) -> Self {
        let mut flags = Vec::new();
        flags.extend(options.autoplay.then_some(Flag::Autoplay));
        flags.extend(assist_flags(
            is_scratch_auto(options.scratch_auto, &options.assist),
            &options.assist,
        ));
        flags.extend((options.judge_rate > NEUTRAL_JUDGE_RATE).then_some(Flag::JudgeWidth));
        flags.extend((options.total_override > 0.0).then_some(Flag::TotalOverride));
        flags.extend(judge_rule_flag(rule));
        flags.extend(build_flag(trust));
        Self::of(flags, trust, is_build_required)
    }

    /// What the game shows about a run that was stored.
    pub fn message(&self) -> String {
        if self.is_ranked {
            let is_scratch_auto = self.flags.contains(&Flag::ScratchAuto);
            return if is_scratch_auto { "saved (scratch auto)" } else { "saved" }.to_owned();
        }
        let reasons = self.flags.iter().filter(|flag| **flag != Flag::ScratchAuto);
        let reasons: Vec<&str> = reasons.map(|&flag| flag.into()).collect();
        format!("recorded (unranked: {})", reasons.join(","))
    }
}

/// Finds the first reason why a body cannot be what a run sends. Only the body counts: whoever sent a chart first decided what the
/// server knows about it, so that proves nothing about the runs of others.
pub fn find_contradiction(input: &ScoreSubmission) -> Option<RbmsError> {
    let judgements = input.judge.judgements();
    let [ex_score, max_ex_score, minbp, total_notes] = [input.ex_score, input.max_ex_score, input.minbp, input.total_notes].map(i64::from);
    let does_bad_take_note = does_bad_take_note(input.mode.as_str());
    let failure = if ex_score != 0 && ex_score != judgements.ex_score() {
        ("ex_score", "ex_score does not match the judge counts")
    } else if judgements.notes_taken(does_bad_take_note) > total_notes {
        ("judge", "judge count exceeds total_notes")
    } else if max_ex_score > total_notes * EX_PER_NOTE {
        ("max_ex_score", "max_ex_score exceeds two per note")
    } else if minbp != 0 && minbp < judgements.minbp() {
        ("minbp", "minbp is below the BAD, POOR and empty POOR count")
    } else if !is_reachable(input.clear, &judgements, does_bad_take_note) {
        ("clear", "clear lamp is not reachable with these judge counts")
    } else {
        return find_overflow(&judgements);
    };
    Some(RbmsError::invalid(failure.0, failure.1))
}

/// Every number fits into its column, but what is worked out from them may not.
pub fn find_overflow(judgements: &Judgements) -> Option<RbmsError> {
    let is_storable = [judgements.ex_score(), judgements.minbp()]
        .iter()
        .all(|&sum| i32::try_from(sum).is_ok());
    (!is_storable).then(|| RbmsError::invalid("judge", "judge counts add up past what a score can hold"))
}

/// Whether a run can end with a lamp. Those below a full combo depend on the gauge, which is not checked. A press without a note
/// breaks no combo that has not begun, so it rules nothing out.
fn is_reachable(lamp: Lamp, judgements: &Judgements, does_bad_take_note: bool) -> bool {
    lamp < Lamp::FullCombo
        || judgements.poor == 0
            && (!does_bad_take_note || judgements.bad == 0)
            && (lamp < Lamp::Perfect || judgements.good == 0)
            && (lamp < Lamp::Max || judgements.great == 0)
}

/// The mode and the notes of a chart that nobody has played before. In a battle, a chart for one side is played on both, with every
/// note twice.
pub fn chart_shape<'a>(mode: &'a str, total_notes: i32, assist: &[String]) -> (&'a str, i32) {
    let single = match mode {
        "BEAT_10K" => "BEAT_5K",
        "BEAT_14K" => "BEAT_7K",
        _ => return (mode, total_notes),
    };
    if assist.iter().any(|tag| tag == BATTLE_TAG) {
        // The database rounded half a note up.
        (single, total_notes / 2 + total_notes % 2)
    } else {
        (mode, total_notes)
    }
}
