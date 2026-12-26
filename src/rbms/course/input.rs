//! What the game sends after a course. The original server decides what is accepted.

use garde::Validate;
use serde::{Deserialize, Serialize};
use strum::{EnumString, IntoStaticStr};

use crate::{
    extract::Reason,
    javascript::number::deserialize_integer,
    rbms::{
        Account, Rbms,
        error::{Code, RbmsError, Result},
        score::{
            check_time,
            play::{Arrangement, Gauge, Judge, Lamp},
            policy::find_overflow,
            value::{Count, Cut, Extra, Hex, deserialize_few, deserialize_few_objects, deserialize_object, deserialize_optional_name},
        },
    },
};

const API_VERSION: i64 = 1;
const MAX_COURSE_HASH_LENGTH: usize = 128;
const MAX_CHARTS: usize = 64;
const MD5_LENGTH: usize = 32;
const SHA256_LENGTH: usize = 64;
const MAX_TROPHY_LENGTH: usize = 32;
const MAX_ASSIST_TAGS: usize = 16;
const MAX_ASSIST_TAG_LENGTH: usize = 32;
/// The largest number that a column for short fractions holds.
const MAX_FLOAT: f64 = 3.402_823_466e38;
const EX_PER_NOTE: i64 = 2;

/// How the gauge of a course is worked out. Every one of them earns dans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString, IntoStaticStr)]
#[strum(serialize_all = "UPPERCASE")]
pub enum CourseGauge {
    Lr2,
    Beatoraja,
    Iidx,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, Validate)]
#[serde(default)]
pub struct ChartId {
    #[garde(custom(hexadecimal), length(max = MD5_LENGTH))]
    pub md5: String,
    #[garde(custom(hexadecimal), length(max = SHA256_LENGTH))]
    pub sha256: String,
}

/// How one chart of a course was played. The type of its long notes can be any number, so that no result is lost over it.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct StagePlay {
    pub gauge: Gauge,
    pub random: Arrangement,
    #[serde(deserialize_with = "deserialize_integer")]
    pub lntype: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlayerId {
    pub id: String,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct CourseSubmission {
    #[serde(default = "first_version", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1))]
    pub api_version: i64,
    #[garde(length(chars, min = 1, max = MAX_COURSE_HASH_LENGTH))]
    pub course_hash: String,
    #[serde(deserialize_with = "deserialize_object")]
    pub player: PlayerId,
    #[serde(default, deserialize_with = "deserialize_integer")]
    #[allow(dead_code, reason = "only its form is checked")]
    lntype: i64,
    pub clear: Lamp,
    pub ex_score: Count,
    #[serde(default)]
    pub max_ex_score: Count,
    #[serde(deserialize_with = "deserialize_object")]
    pub judge: Judge,
    #[serde(default)]
    pub max_combo: Count,
    #[serde(default)]
    #[garde(range(min = -MAX_FLOAT, max = MAX_FLOAT))]
    pub gauge_value: f64,
    #[serde(default)]
    pub minbp: Count,
    #[serde(default, deserialize_with = "deserialize_few_objects::<_, _, MAX_CHARTS>")]
    #[garde(length(max = MAX_CHARTS), dive)]
    pub charts: Vec<ChartId>,
    #[garde(inner(length(chars, max = MAX_TROPHY_LENGTH)))]
    pub trophy: Option<String>,
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 0))]
    pub played_at: i64,
    #[serde(default)]
    pub scratch_auto: bool,
    #[serde(default, deserialize_with = "deserialize_few::<_, _, MAX_ASSIST_TAGS>")]
    #[garde(length(max = MAX_ASSIST_TAGS), inner(length(chars, max = MAX_ASSIST_TAG_LENGTH)))]
    pub assist: Vec<String>,
    #[serde(default)]
    pub rule: Cut<16>,
    pub client_build_sha256: Option<Hex<64>>,
    pub client_platform: Option<Cut<32>>,
    pub gauge: Option<Gauge>,
    #[serde(default, deserialize_with = "deserialize_optional_name")]
    pub course_gauge: Option<CourseGauge>,
    #[serde(default, deserialize_with = "deserialize_few_objects::<_, _, MAX_CHARTS>")]
    #[garde(length(max = MAX_CHARTS))]
    pub stages: Vec<StagePlay>,
    #[serde(default)]
    pub extra: Extra,
}

const fn first_version() -> i64 {
    API_VERSION
}

fn hexadecimal(text: &str, (): &()) -> garde::Result {
    if text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

impl CourseSubmission {
    /// Refuses numbers that no run can lead to. The lamp is not compared with them, because the first version of the game sends that of
    /// the last chart. A BAD is left out of the notes, because in one of the modes its note stays, and a course does not tell its mode.
    pub fn check_counts(&self) -> Result<()> {
        let judgements = self.judge.judgements();
        let [ex_score, max_ex_score, minbp] = [self.ex_score, self.max_ex_score, self.minbp].map(i64::from);
        let failure = if ex_score != 0 && ex_score != judgements.ex_score() {
            RbmsError::invalid("ex_score", "ex_score does not match the judge counts")
        } else if judgements.notes_taken(false) * EX_PER_NOTE > max_ex_score {
            RbmsError::invalid("judge", "judge count exceeds the notes of the course")
        } else if minbp != 0 && minbp < judgements.minbp() {
            RbmsError::invalid("minbp", "minbp is below the BAD, POOR and empty POOR count")
        } else {
            return find_overflow(&judgements).map_or(Ok(()), Err);
        };
        Err(failure)
    }

    /// The build that the game says it is.
    pub fn build(&self) -> Option<&str> {
        self.client_build_sha256.as_ref().map(Hex::as_str)
    }
}

impl Rbms {
    /// Refuses a run that cannot be stored. The first reason in this order is told.
    pub fn check_course(&self, account: &Account, submission: &CourseSubmission) -> Result<()> {
        if submission.api_version != API_VERSION {
            return Err(Code::IrApiVersionUnsupported.into());
        }
        if submission.player.id != account.login_id {
            return Err(Code::Forbidden.into());
        }
        check_time(submission.played_at)?;
        self.check_build(submission.build())?;
        submission.check_counts()
    }
}
