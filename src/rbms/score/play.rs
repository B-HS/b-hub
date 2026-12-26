//! The names that the game has for how charts are played, and what it counts. The game cannot read an answer with any other name.

use serde::{Deserialize, Deserializer, Serialize, de::Error};
use sqlx::FromRow;
use strum::{EnumString, FromRepr, IntoStaticStr};

use super::value::Count;
use crate::javascript::{number::deserialize_integer, text::trim};

const EX_PER_PGREAT: i64 = 2;
/// The only mode in which a BAD leaves its note to be judged again.
const MODE_WHERE_BAD_KEEPS_NOTE: &str = "POPN_9K";

/// How a run ended, from the worst to the best.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, EnumString, FromRepr)]
#[repr(i8)]
pub enum Lamp {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString, FromRepr)]
#[repr(i8)]
pub enum Gauge {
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

/// What happens to the lanes of a chart. These are stored by their names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, EnumString, IntoStaticStr)]
pub enum Arrangement {
    #[default]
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

/// Reads names as text. Otherwise something that is no text would count as a mistake in the notation, whose place nobody is told.
macro_rules! deserialize_names {
    ($($name:ident),+) => {
        $(impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let name = String::deserialize(deserializer)?;
                name.parse().map_err(|_| D::Error::custom("this name is not known"))
            }
        })+
    };
}

deserialize_names!(Lamp, Gauge, Arrangement);

/// How the notes of a run were judged. Those that were hit early and late are counted once more on their own.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, FromRow)]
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
    #[serde(default, deserialize_with = "deserialize_integer")]
    pub avgjudge: i64,
    #[serde(default)]
    pub empty_poor: Count,
}

/// The six numbers that a [`Judge`] stands for. Everything is worked out from these, so that nobody can send a sum for the score and
/// other parts for the checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judgements {
    pub pgreat: i64,
    pub great: i64,
    pub good: i64,
    pub bad: i64,
    pub poor: i64,
    /// Presses without a note, which take none.
    pub miss: i64,
}

impl Lamp {
    pub const fn id(self) -> i8 {
        self as i8
    }

    pub fn from_id(id: i8) -> Self {
        Self::from_repr(id).unwrap_or(Self::NoPlay)
    }
}

impl Gauge {
    pub const fn id(self) -> i8 {
        self as i8
    }

    pub fn from_id(id: i8) -> Self {
        Self::from_repr(id).unwrap_or(Self::AssistEasy)
    }
}

/// How hard the gauge was that somebody cleared with an automatic turntable, from the ids that a run is stored with. The game gives all
/// of these runs the same lamp, and no other lamp has a grade.
pub fn assist_grade(clear: i8, gauge: i8) -> i8 {
    if clear != Lamp::LightAssistEasy.id() {
        return 0;
    }
    match Gauge::from_id(gauge) {
        Gauge::AssistEasy => 0,
        Gauge::Easy => 1,
        Gauge::Normal | Gauge::Class => 2,
        Gauge::Hard | Gauge::ExClass => 3,
        Gauge::ExHard | Gauge::Hazard | Gauge::ExHardClass => 4,
    }
}

impl Judge {
    pub fn judgements(&self) -> Judgements {
        let count = |early: Count, late: Count, all: Count| match i64::from(early) + i64::from(late) {
            0 => all.into(),
            sum => sum,
        };
        Judgements {
            pgreat: count(self.epg, self.lpg, self.pgreat),
            great: count(self.egr, self.lgr, self.great),
            good: count(self.egd, self.lgd, self.good),
            bad: count(self.ebd, self.lbd, self.bad),
            poor: count(self.epr, self.lpr, self.poor),
            miss: count(self.ems, self.lms, self.miss),
        }
    }

    /// Replaces the sums by those that were checked and scored.
    #[must_use]
    pub fn as_scored(self) -> Self {
        let judgements = self.judgements();
        Self {
            pgreat: judgements.pgreat.into(),
            great: judgements.great.into(),
            good: judgements.good.into(),
            bad: judgements.bad.into(),
            poor: judgements.poor.into(),
            miss: judgements.miss.into(),
            ..self
        }
    }
}

impl Judgements {
    pub const fn ex_score(&self) -> i64 {
        self.pgreat * EX_PER_PGREAT + self.great
    }

    pub const fn minbp(&self) -> i64 {
        self.bad + self.poor + self.miss
    }

    /// How many notes were judged for good.
    pub const fn notes_taken(&self, does_bad_take_note: bool) -> i64 {
        let bad = if does_bad_take_note { self.bad } else { 0 };
        self.pgreat + self.great + self.good + bad + self.poor
    }
}

pub fn does_bad_take_note(mode: &str) -> bool {
    trim(mode).to_uppercase().replace('-', "_") != MODE_WHERE_BAD_KEEPS_NOTE
}
