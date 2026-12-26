//! What the game sends after a course. The original server decides what is accepted.

use std::{
    fmt::{self, Formatter},
    marker::PhantomData,
};

use garde::Validate;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use serde_json::{Map, Value};
use strum::{EnumString, IntoStaticStr};

use super::play::{BuildTrust, ClearLamp, Count, GaugeType, Judge, RandomOption, by_name, by_optional_name};
use crate::{
    extract::Reason,
    javascript::number::deserialize_integer,
    rbms::{
        Account,
        error::{Code, RbmsError, Result},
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
const RULE_LENGTH: usize = 16;
const PLATFORM_LENGTH: usize = 32;
/// The largest number that a column for short fractions holds.
const MAX_FLOAT: f64 = 3.402_823_466e38;
/// How deep the database accepts JSON, where a value that contains nothing is one level.
const MAX_JSON_DEPTH: usize = 100;
/// The longest name in JSON that the database accepts.
const MAX_JSON_NAME_BYTES: usize = 65_535;
/// How far the clock of a player may be ahead.
const FUTURE_TOLERANCE_MILLIS: i64 = 5 * 60 * 1000;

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
    #[serde(deserialize_with = "by_name")]
    pub gauge: GaugeType,
    #[serde(deserialize_with = "by_name")]
    pub random: RandomOption,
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
    #[serde(deserialize_with = "object")]
    pub player: PlayerId,
    #[serde(default, deserialize_with = "deserialize_integer")]
    #[allow(dead_code, reason = "only its form is checked")]
    lntype: i64,
    #[serde(deserialize_with = "by_name")]
    pub clear: ClearLamp,
    pub ex_score: Count,
    #[serde(default)]
    pub max_ex_score: Count,
    #[serde(deserialize_with = "object")]
    pub judge: Judge,
    #[serde(default)]
    pub max_combo: Count,
    #[serde(default)]
    #[garde(range(min = -MAX_FLOAT, max = MAX_FLOAT))]
    pub gauge_value: f64,
    #[serde(default)]
    pub minbp: Count,
    #[serde(default, deserialize_with = "objects")]
    #[garde(length(max = MAX_CHARTS), dive)]
    pub charts: Vec<ChartId>,
    #[garde(inner(length(chars, max = MAX_TROPHY_LENGTH)))]
    pub trophy: Option<String>,
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 0))]
    pub played_at: i64,
    #[serde(default)]
    pub scratch_auto: bool,
    #[serde(default)]
    #[garde(length(max = MAX_ASSIST_TAGS), inner(length(chars, max = MAX_ASSIST_TAG_LENGTH)))]
    pub assist: Vec<String>,
    #[serde(default, deserialize_with = "cut::<_, RULE_LENGTH>")]
    pub rule: String,
    #[garde(inner(custom(hexadecimal), length(max = SHA256_LENGTH)))]
    pub client_build_sha256: Option<String>,
    #[serde(default, deserialize_with = "cut_optional::<_, PLATFORM_LENGTH>")]
    pub client_platform: Option<String>,
    #[serde(default, deserialize_with = "by_optional_name")]
    pub gauge: Option<GaugeType>,
    #[serde(default, deserialize_with = "by_optional_name")]
    pub course_gauge: Option<CourseGauge>,
    #[serde(default, deserialize_with = "objects")]
    #[garde(length(max = MAX_CHARTS))]
    pub stages: Vec<StagePlay>,
    #[serde(default)]
    #[garde(custom(fits_column))]
    pub extra: Map<String, Value>,
}

/// Something that has to be written as an object. What is derived also reads a list of the fields.
struct Object<T>(T);

struct ObjectVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
    type Value = Object<T>;

    fn expecting(&self, formatter: &mut Formatter) -> fmt::Result {
        formatter.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, fields: A) -> Result<Object<T>, A::Error> {
        T::deserialize(MapAccessDeserializer::new(fields)).map(Object)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    Object::deserialize(deserializer).map(|Object(value)| value)
}

fn objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    let values = Vec::<Object<T>>::deserialize(deserializer)?;
    Ok(values.into_iter().map(|Object(value)| value).collect())
}

const fn first_version() -> i64 {
    API_VERSION
}

fn cut<'de, D: Deserializer<'de>, const LENGTH: usize>(deserializer: D) -> Result<String, D::Error> {
    Ok(String::deserialize(deserializer)?.chars().take(LENGTH).collect())
}

fn cut_optional<'de, D: Deserializer<'de>, const LENGTH: usize>(deserializer: D) -> Result<Option<String>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.map(|text| text.chars().take(LENGTH).collect()))
}

fn hexadecimal(text: &str, (): &()) -> garde::Result {
    if text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

fn is_storable(value: &Value, levels: usize) -> bool {
    levels > 0
        && match value {
            Value::Array(items) => items.iter().all(|item| is_storable(item, levels - 1)),
            Value::Object(fields) => are_storable(fields, levels - 1),
            _ => true,
        }
}

fn are_storable(fields: &Map<String, Value>, levels: usize) -> bool {
    fields
        .iter()
        .all(|(name, value)| name.len() <= MAX_JSON_NAME_BYTES && is_storable(value, levels))
}

fn fits_column(fields: &Map<String, Value>, (): &()) -> garde::Result {
    if are_storable(fields, MAX_JSON_DEPTH - 1) {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

impl CourseSubmission {
    /// Refuses what the form alone does not tell, in the order of the original.
    pub fn check(&self, account: &Account, now: i64, is_build_hash_required: bool) -> Result<()> {
        if self.api_version != API_VERSION {
            return Err(Code::IrApiVersionUnsupported.into());
        }
        if self.player.id != account.login_id {
            return Err(Code::Forbidden.into());
        }
        if self.played_at - now > FUTURE_TOLERANCE_MILLIS {
            return Err(RbmsError::from(Code::ValidationError).with_field("played_at"));
        }
        if is_build_hash_required && self.build_hash().is_none() {
            return Err(RbmsError::from(Code::ValidationError).with_field("client_build_sha256"));
        }
        self.check_counts()
    }

    /// Refuses numbers that no run can lead to. The lamp is not compared with them, because the first version of the game sends that of
    /// the last chart.
    pub fn check_counts(&self) -> Result<()> {
        let judge = &self.judge;
        let (ex_score, minbp) = (self.ex_score.0, self.minbp.0);
        if ex_score != 0 && ex_score != judge.ex_score() {
            Err(RbmsError::invalid("ex_score", "ex_score does not match the judge counts"))
        } else if judge.max_ex_score() > self.max_ex_score.0 {
            Err(RbmsError::invalid("judge", "judge count exceeds the notes of the course"))
        } else if minbp != 0 && minbp < judge.minbp() {
            Err(RbmsError::invalid("minbp", "minbp is below the BAD, POOR and empty POOR count"))
        } else if !judge.is_storable() {
            Err(RbmsError::invalid("judge", "judge counts add up past what a score can hold"))
        } else {
            Ok(())
        }
    }

    /// The build that the game says it is. An empty text says nothing.
    pub fn build_hash(&self) -> Option<&str> {
        self.client_build_sha256.as_deref().filter(|hash| !hash.is_empty())
    }

    /// Whether a run with these flags can have a place in the list.
    pub fn is_blocked_by_build(trust: BuildTrust, is_build_hash_required: bool) -> bool {
        trust == BuildTrust::Untrusted || trust == BuildTrust::Unknown && is_build_hash_required
    }
}
