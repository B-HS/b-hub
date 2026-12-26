//! Reads the long lists of a trace or a chart. What is wrong with an item is told with its place, and a list ends the reading as soon as it
//! is too long, so that nobody can fill the memory with one.

use std::{
    fmt::{self, Formatter},
    marker::PhantomData,
    str::FromStr,
};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, SeqAccess, Visitor},
};

use crate::{
    javascript::number::deserialize_integer,
    rbms::{analysis::pattern_tags::TempoPoint, score::value::Object},
};

/// The latest time of a note or a change of the tempo, which is a day.
pub const MAX_TIME_US: i64 = 24 * 60 * 60 * 1_000_000;
pub const MAX_NOTES: usize = 200_000;

/// What a list is read from.
pub trait Item {
    type Value;

    fn into_value(self) -> Self::Value;
}

/// An integer from the smallest to the largest one that is allowed.
pub struct Within<T, const MIN: i64, const MAX: i64>(T);

/// Any integer that JavaScript can tell from its neighbours.
pub type Whole<T> = Within<T, { i64::MIN }, { i64::MAX }>;

/// A change of the tempo as it is sent and stored.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct TempoChange {
    #[serde(deserialize_with = "deserialize_within::<_, _, 0, MAX_TIME_US>")]
    pub t_us: i64,
    bpm: f64,
    #[serde(deserialize_with = "deserialize_integer")]
    stop_us: i64,
    scroll: f64,
}

struct ListVisitor<I, const MAX: usize>(PhantomData<I>);

impl Item for f64 {
    type Value = Self;

    fn into_value(self) -> Self {
        self
    }
}

impl Item for bool {
    type Value = Self;

    fn into_value(self) -> Self {
        self
    }
}

impl<T> Item for Object<T> {
    type Value = T;

    fn into_value(self) -> T {
        self.0
    }
}

impl<T, const MIN: i64, const MAX: i64> Item for Within<T, MIN, MAX> {
    type Value = T;

    fn into_value(self) -> T {
        self.0
    }
}

impl<'de, T: TryFrom<i64>, const MIN: i64, const MAX: i64> Deserialize<'de> for Within<T, MIN, MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserialize_within::<_, _, MIN, MAX>(deserializer).map(Self)
    }
}

impl From<TempoChange> for TempoPoint {
    fn from(change: TempoChange) -> Self {
        Self {
            time_us: change.t_us,
            bpm: change.bpm,
            stop_us: change.stop_us,
            scroll: change.scroll,
        }
    }
}

impl<'de, I: Item + Deserialize<'de>, const MAX: usize> Visitor<'de> for ListVisitor<I, MAX> {
    type Value = Vec<I::Value>;

    fn expecting(&self, formatter: &mut Formatter) -> fmt::Result {
        write!(formatter, "a list of at most {MAX}")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::new();
        while let Some(item) = items.next_element::<I>()? {
            if values.len() == MAX {
                return Err(A::Error::invalid_length(values.len() + 1, &self));
            }
            values.push(item.into_value());
        }
        Ok(values)
    }
}

pub fn deserialize_list<'de, D, I, const MAX: usize>(deserializer: D) -> Result<Vec<I::Value>, D::Error>
where
    D: Deserializer<'de>,
    I: Item + Deserialize<'de>,
{
    deserializer.deserialize_seq(ListVisitor::<I, MAX>(PhantomData))
}

pub fn deserialize_within<'de, D, T, const MIN: i64, const MAX: i64>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: TryFrom<i64>,
{
    let integer = deserialize_integer::<_, i64>(deserializer)?;
    let allowed = Some(integer).filter(|integer| (MIN..=MAX).contains(integer));
    allowed
        .and_then(|integer| T::try_from(integer).ok())
        .ok_or_else(|| D::Error::custom("expected an integer in range"))
}

/// Reads one of several names.
pub fn deserialize_name<'de, D: Deserializer<'de>, T: FromStr>(deserializer: D) -> Result<T, D::Error> {
    parse_name(&String::deserialize(deserializer)?)
}

/// Like [`deserialize_name`], for a field that may be `null` but has to be there.
pub fn deserialize_optional_name<'de, D: Deserializer<'de>, T: FromStr>(deserializer: D) -> Result<Option<T>, D::Error> {
    Option::<String>::deserialize(deserializer)?.as_deref().map(parse_name).transpose()
}

fn parse_name<T: FromStr, E: Error>(name: &str) -> Result<T, E> {
    name.parse().map_err(|_| E::custom("this name is not known"))
}
