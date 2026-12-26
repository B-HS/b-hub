//! The words that the game uses for how something was played, and what follows from them. Results on single charts have the same rules.

use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Number;
use strum::{EnumString, FromRepr, IntoStaticStr};

use crate::javascript::number::integer;

/// Playing with this tag leaves the turntable to the game. Every other tag makes the play easier in another way.
const AUTO_SCRATCH: &str = "AUTO_SCRATCH";
/// The rule that results are compared by.
const RANKED_JUDGE_RULE: &str = "BEATORAJA";
/// The points of the best judgement.
const PGREAT_POINTS: i64 = 2;
/// The largest number that the columns of the database hold.
const MAX_COUNT: i64 = i32::MAX as i64;

/// How well something was played, from the lowest to the highest. The place is what the database stores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, EnumString, FromRepr)]
#[repr(i8)]
pub enum ClearLamp {
    #[default]
    NoPlay,
    Failed,
    AssistEasy,
    LightAssistEasy,
    Easy,
    Normal,
    Hard,
    ExHard,
    FullCombo,
    Perfect,
    Max,
}

/// The gauge that something was played with. The place is what the database stores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, EnumString, FromRepr)]
#[repr(i8)]
pub enum GaugeType {
    #[default]
    AssistEasy,
    Easy,
    Normal,
    Hard,
    ExHard,
    Hazard,
    Class,
    ExClass,
    ExHardClass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString)]
pub enum RandomOption {
    Off,
    Mirror,
    Random,
    RRandom,
    SRandom,
    Spiral,
    HRandom,
    AllScratch,
    Converge,
}

/// What is unusual about a play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString, IntoStaticStr)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
#[allow(dead_code, reason = "courses never have some of these, but stored ones are read")]
pub enum ScoreFlag {
    Autoplay,
    ScratchAuto,
    Assist,
    JudgeWidth,
    TotalOverride,
    JudgeRule,
    UnknownBuild,
    Guest,
}

/// What the server knows about the build of the game that sent something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildTrust {
    Trusted,
    Unknown,
    Untrusted,
}

/// A number of judgements, which fits into its column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Count(pub i64);

/// How often each judgement was given. Newer versions of the game tell the early ones (`e`) from the late ones (`l`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct Judge {
    pub pgreat: Count,
    pub great: Count,
    pub good: Count,
    pub bad: Count,
    pub poor: Count,
    pub miss: Count,
    pub fast: Count,
    pub slow: Count,
    pub combobreak: Count,
    #[serde(default)]
    pub epg: Count,
    #[serde(default)]
    pub lpg: Count,
    #[serde(default)]
    pub egr: Count,
    #[serde(default)]
    pub lgr: Count,
    #[serde(default)]
    pub egd: Count,
    #[serde(default)]
    pub lgd: Count,
    #[serde(default)]
    pub ebd: Count,
    #[serde(default)]
    pub lbd: Count,
    #[serde(default)]
    pub epr: Count,
    #[serde(default)]
    pub lpr: Count,
    #[serde(default)]
    pub ems: Count,
    #[serde(default)]
    pub lms: Count,
    #[serde(default, deserialize_with = "crate::javascript::number::deserialize_integer")]
    pub avgjudge: i64,
    #[serde(default)]
    pub empty_poor: Count,
}

/// What makes one result better than another: the lamp first, then how strong the gauge of an assisted clear was, then the points,
/// and at last the fewest mistakes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    pub clear: i8,
    pub assist_grade: i8,
    pub ex_score: i64,
    pub minbp: i64,
}

impl ClearLamp {
    pub fn from_id(id: i8) -> Self {
        Self::from_repr(id).unwrap_or_default()
    }

    pub const fn id(self) -> i8 {
        self as i8
    }
}

impl GaugeType {
    pub fn from_id(id: i8) -> Self {
        Self::from_repr(id).unwrap_or_default()
    }

    pub const fn id(self) -> i8 {
        self as i8
    }

    /// The gauges that go on from one chart of a course to the next.
    pub const fn is_of_course(self) -> bool {
        matches!(self, Self::Class | Self::ExClass | Self::ExHardClass)
    }

    const fn assist_grade(self) -> i8 {
        match self {
            Self::AssistEasy => 0,
            Self::Easy => 1,
            Self::Normal | Self::Class => 2,
            Self::Hard | Self::ExClass => 3,
            Self::ExHard | Self::Hazard | Self::ExHardClass => 4,
        }
    }
}

/// Tells apart what an automatic turntable has lowered to the same lamp: how strong the gauge was that would have been cleared.
pub fn assist_grade(clear: ClearLamp, gauge: Option<GaugeType>) -> i8 {
    match gauge {
        Some(gauge) if clear == ClearLamp::LightAssistEasy => gauge.assist_grade(),
        _ => 0,
    }
}

impl ScoreFlag {
    /// Whether a result with this has no place among the others.
    pub const fn blocks_rank(self) -> bool {
        !matches!(self, Self::ScratchAuto | Self::UnknownBuild)
    }
}

/// Whether the turntable was left to the game.
pub fn is_scratch_auto(scratch_auto: bool, assist: &[String]) -> bool {
    scratch_auto || assist.iter().any(|tag| tag == AUTO_SCRATCH)
}

/// The flags that a course can get, in the order of the original.
pub fn flags(scratch_auto: bool, assist: &[String], rule: &str, trust: BuildTrust) -> Vec<ScoreFlag> {
    [
        (is_scratch_auto(scratch_auto, assist), ScoreFlag::ScratchAuto),
        (assist.iter().any(|tag| tag != AUTO_SCRATCH), ScoreFlag::Assist),
        (!rule.is_empty() && rule.to_uppercase() != RANKED_JUDGE_RULE, ScoreFlag::JudgeRule),
        (trust != BuildTrust::Trusted, ScoreFlag::UnknownBuild),
    ]
    .into_iter()
    .filter_map(|(has_flag, flag)| has_flag.then_some(flag))
    .collect()
}

/// The sentence with which a new result is answered.
pub fn message(is_ranked: bool, flags: &[ScoreFlag]) -> String {
    let has_scratch_auto = flags.contains(&ScoreFlag::ScratchAuto);
    if is_ranked {
        return if has_scratch_auto { "saved (scratch auto)" } else { "saved" }.to_owned();
    }
    let reasons = flags
        .iter()
        .filter(|flag| **flag != ScoreFlag::ScratchAuto)
        .map(|flag| <&str>::from(*flag));
    format!("recorded (unranked: {})", reasons.collect::<Vec<_>>().join(",").to_lowercase())
}

impl<'de> Deserialize<'de> for Count {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let count = integer(&Number::deserialize(deserializer)?).filter(|count| (0..=MAX_COUNT).contains(count));
        count.map(Self).ok_or_else(|| D::Error::custom("expected a count"))
    }
}

impl From<i32> for Count {
    fn from(count: i32) -> Self {
        Self(count.into())
    }
}

/// The early and the late ones together, or the total of a game that does not tell them apart.
const fn settle(early: Count, late: Count, total: Count) -> Count {
    match early.0 + late.0 {
        0 => total,
        both => Count(both),
    }
}

impl Judge {
    /// Puts what the early and the late ones amount to in the place of the totals.
    pub const fn settled(self) -> Self {
        Self {
            pgreat: settle(self.epg, self.lpg, self.pgreat),
            great: settle(self.egr, self.lgr, self.great),
            good: settle(self.egd, self.lgd, self.good),
            bad: settle(self.ebd, self.lbd, self.bad),
            poor: settle(self.epr, self.lpr, self.poor),
            miss: settle(self.ems, self.lms, self.miss),
            ..self
        }
    }

    pub const fn ex_score(&self) -> i64 {
        let counts = self.settled();
        counts.pgreat.0 * PGREAT_POINTS + counts.great.0
    }

    /// The mistakes, with the presses that hit no note.
    pub const fn minbp(&self) -> i64 {
        let counts = self.settled();
        counts.bad.0 + counts.poor.0 + counts.miss.0
    }

    /// The most points that these judgements could have led to. A bad one is left out, because in one of the modes its note stays, and
    /// a course does not tell its mode.
    pub const fn max_ex_score(&self) -> i64 {
        let counts = self.settled();
        (counts.pgreat.0 + counts.great.0 + counts.good.0 + counts.poor.0) * PGREAT_POINTS
    }

    /// Whether what is worked out from these fits into the database.
    pub const fn is_storable(&self) -> bool {
        self.ex_score() <= MAX_COUNT && self.minbp() <= MAX_COUNT
    }
}

impl Standing {
    /// Whether this is better, and not just as good.
    pub fn beats(&self, other: &Self) -> bool {
        let key = |standing: &Self| (standing.clear, standing.assist_grade, standing.ex_score, -standing.minbp);
        key(self) > key(other)
    }
}

/// Reads a word by its name. Derived implementations would also accept an object in its place.
pub fn by_name<'de, D: Deserializer<'de>, T: FromStr>(deserializer: D) -> Result<T, D::Error> {
    let name = String::deserialize(deserializer)?;
    name.parse().map_err(|_| D::Error::custom("unknown variant"))
}

/// Like [`by_name`], for a field that may be `null`. One that may be missing also needs a default.
pub fn by_optional_name<'de, D: Deserializer<'de>, T: FromStr>(deserializer: D) -> Result<Option<T>, D::Error> {
    let name = Option::<String>::deserialize(deserializer)?;
    name.map(|name| name.parse().map_err(|_| D::Error::custom("unknown variant")))
        .transpose()
}
