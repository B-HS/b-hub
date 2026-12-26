//! Checks the filters of a question and turns them into conditions. What does not pass is only reported, and nothing is searched then.

use std::sync::LazyLock;

use chrono::{DateTime, NaiveDate, NaiveTime};
use regex::Regex;
use serde::Serialize;
use strum::{EnumString, IntoStaticStr, VariantArray};
use unicode_normalization::UnicodeNormalization;

use super::super::{DAY_MS, count_characters};
use crate::{
    javascript::{
        number::round,
        text::{length, trim},
    },
    rbms::{
        analysis::pattern_tags::PatternTag,
        score::play::Lamp,
        table::{Table, TableEntry},
    },
};

pub const MAX_FILTERS: usize = 8;
pub const MAX_ROWS: i64 = 100;
pub const MAX_TITLE_LENGTH: usize = 100;
const MAX_VALUES: usize = 20;
const MAX_VALUE_LENGTH: usize = 200;
/// Shares are compared as integers, so that 99.99 percent never becomes 100.
const BASIS_POINTS_PER_PERCENT: f64 = 100.0;
const MAX_INTEGER: f64 = 2_147_483_647.0;

pub const LAMPS: [&str; 11] = [
    "NoPlay",
    "Failed",
    "AssistEasy",
    "LightAssistEasy",
    "Easy",
    "Normal",
    "Hard",
    "ExHard",
    "FullCombo",
    "Perfect",
    "Max",
];
pub const GAUGES: [&str; 9] = [
    "AssistEasy",
    "Easy",
    "Normal",
    "Hard",
    "ExHard",
    "Hazard",
    "Class",
    "ExClass",
    "ExHardClass",
];
pub const ARRANGEMENTS: [&str; 9] = [
    "Off",
    "Mirror",
    "Random",
    "RRandom",
    "SRandom",
    "Spiral",
    "HRandom",
    "AllScratch",
    "Converge",
];

static PERCENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{1,3}(\.[0-9]{1,2})?$").expect("the expression is valid"));
static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9]{4}-[0-9]{2}-[0-9]{2}$").expect("the expression is valid"));
static DATE_TIME: LazyLock<Regex> = LazyLock::new(|| {
    let time = r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T([01][0-9]|2[0-3]):[0-5][0-9]:[0-5][0-9](\.[0-9]+)?(Z|[+-]([01][0-9]|2[0-3]):[0-5][0-9])$";
    Regex::new(time).expect("the expression is valid")
});

/// What a filter is about. The names are those that the model and the pages use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString, IntoStaticStr, VariantArray)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Field {
    Level,
    Lamp,
    ExRate,
    Bp,
    PlayedAt,
    Random,
    Gauge,
    ScratchAuto,
    Title,
    Table,
    Tag,
    Training,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Op {
    Eq,
    Ne,
    Gte,
    Lte,
    In,
    Contains,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum SortField {
    PlayedAt,
    ExRate,
    Bp,
    Level,
    Lamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum SortDirection {
    Asc,
    Desc,
}

/// A filter as somebody wrote it.
#[derive(Clone, Copy, Debug)]
pub struct RawFilter<'a> {
    pub field: Field,
    pub op: Op,
    pub value: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    OpNotAllowed,
    ValueInvalid,
    TooManyFilters,
}

/// Why a filter cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Issue {
    index: usize,
    reason: Problem,
}

/// A filter that was read. Those for the level, the table, and the title in a table choose charts instead.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    test,
    derive(Serialize),
    serde(tag = "field", rename_all = "snake_case", rename_all_fields = "camelCase")
)]
pub enum Condition {
    Lamp { op: Op, values: Vec<i8> },
    Gauge { op: Op, values: Vec<i8> },
    Random { op: Op, values: Vec<&'static str> },
    ExRate { op: Op, basis_points: i64 },
    Bp { op: Op, value: i64 },
    PlayedAt { op: Op, at: i64 },
    ScratchAuto { op: Op, value: bool },
    Title { op: Op, text: String },
    Tag { op: Op, tags: Vec<PatternTag> },
    Training { op: Op, value: bool },
}

/// What to search.
#[derive(Debug)]
pub struct Compiled {
    pub conditions: Vec<Condition>,
    /// The places of the charts in the table to find the best results of. Without them, all plays are searched.
    pub entries: Option<Vec<usize>>,
}

struct LevelRule<'a> {
    op: Op,
    levels: Vec<&'a str>,
}

impl Field {
    /// The comparisons that make sense for a field.
    pub const fn ops(self) -> &'static [Op] {
        match self {
            Self::Level | Self::Lamp => &[Op::Eq, Op::Ne, Op::In, Op::Gte, Op::Lte],
            Self::ExRate | Self::PlayedAt => &[Op::Gte, Op::Lte],
            Self::Bp => &[Op::Eq, Op::Gte, Op::Lte],
            Self::Random | Self::Gauge => &[Op::Eq, Op::Ne, Op::In],
            Self::ScratchAuto | Self::Table | Self::Training => &[Op::Eq],
            Self::Title => &[Op::Contains],
            Self::Tag => &[Op::Eq, Op::In],
        }
    }
}

/// Makes different ways to write the same text equal.
fn comparable(text: &str) -> String {
    text.nfkc().collect::<String>().to_lowercase()
}

fn split(op: Op, value: &str) -> Vec<&str> {
    if op == Op::In {
        value.split(',').map(trim).collect()
    } else {
        vec![trim(value)]
    }
}

/// Finds the places of names in a list, whatever case they are written in.
fn find_names(names: &[&'static str], op: Op, value: &str) -> Option<Vec<usize>> {
    let values = split(op, value);
    if values.len() > MAX_VALUES {
        return None;
    }
    let find = |value: &str| {
        let value = value.to_lowercase();
        names.iter().position(|name| name.to_lowercase() == value)
    };
    values.into_iter().map(find).collect()
}

/// The ids of names are their places.
fn find_ids(names: &[&'static str], op: Op, value: &str) -> Option<Vec<i8>> {
    let places = find_names(names, op, value)?.into_iter();
    places.map(|place| i8::try_from(place).ok()).collect()
}

fn read_basis_points(value: &str) -> Option<i64> {
    let value = trim(value);
    let value = value.strip_suffix('%').unwrap_or(value);
    let percent: f64 = value.parse().ok().filter(|_| PERCENT.is_match(value))?;
    #[expect(clippy::cast_possible_truncation, reason = "this is a whole number up to 10,000")]
    (percent <= 100.0).then(|| round(percent * BASIS_POINTS_PER_PERCENT) as i64)
}

fn read_count(value: &str) -> Option<i64> {
    let value = trim(value);
    let is_plain = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    let count: f64 = value.parse().ok().filter(|_| is_plain)?;
    #[expect(clippy::cast_possible_truncation, reason = "this is a whole number that fits into a column")]
    (count <= MAX_INTEGER).then_some(count as i64)
}

fn read_flag(value: &str) -> Option<bool> {
    trim(value).to_lowercase().parse().ok()
}

/// Reads a day in UTC, which begins or ends at the bound, or a moment.
fn read_time(op: Op, value: &str) -> Option<i64> {
    let value = trim(value);
    if DATE.is_match(value) {
        let day = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
        let start = day.and_time(NaiveTime::MIN).and_utc().timestamp_millis();
        return Some(if op == Op::Gte { start } else { start + DAY_MS - 1 });
    }
    let time = DateTime::parse_from_rfc3339(value).ok().filter(|_| DATE_TIME.is_match(value))?;
    Some(time.timestamp_millis())
}

fn read_title(value: &str) -> Option<String> {
    let title = trim(value);
    (1..=MAX_TITLE_LENGTH).contains(&count_characters(title)).then(|| title.to_owned())
}

fn read_tags(op: Op, value: &str) -> Option<Vec<PatternTag>> {
    let names: Vec<&'static str> = PatternTag::VARIANTS.iter().map(Into::into).collect();
    let mut tags = Vec::new();
    for place in find_names(&names, op, value)? {
        let tag = PatternTag::VARIANTS[place];
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    Some(tags)
}

fn read_condition(RawFilter { field, op, value }: RawFilter<'_>) -> Option<Condition> {
    Some(match field {
        Field::Lamp => Condition::Lamp {
            op,
            values: find_ids(&LAMPS, op, value)?,
        },
        Field::Gauge => Condition::Gauge {
            op,
            values: find_ids(&GAUGES, op, value)?,
        },
        Field::Random => Condition::Random {
            op,
            values: find_names(&ARRANGEMENTS, op, value)?
                .into_iter()
                .map(|place| ARRANGEMENTS[place])
                .collect(),
        },
        Field::ExRate => Condition::ExRate {
            op,
            basis_points: read_basis_points(value)?,
        },
        Field::Bp => Condition::Bp {
            op,
            value: read_count(value)?,
        },
        Field::PlayedAt => Condition::PlayedAt {
            op,
            at: read_time(op, value)?,
        },
        Field::ScratchAuto => Condition::ScratchAuto {
            op,
            value: read_flag(value)?,
        },
        Field::Title => Condition::Title {
            op,
            text: read_title(value)?,
        },
        Field::Tag => Condition::Tag {
            op,
            tags: read_tags(op, value)?,
        },
        Field::Training => Condition::Training {
            op,
            value: read_flag(value)?,
        },
        Field::Level | Field::Table => return None,
    })
}

impl<'a> LevelRule<'a> {
    fn read(filter: RawFilter<'a>, table: &Table) -> Option<Self> {
        let levels = split(filter.op, filter.value);
        let levels: Vec<_> = levels
            .into_iter()
            .map(|level| level.strip_prefix(table.symbol.as_str()).unwrap_or(level))
            .collect();
        let is_known = levels.len() <= MAX_VALUES && levels.iter().all(|level| table.levels.iter().any(|known| known == level));
        is_known.then_some(Self { op: filter.op, levels })
    }

    fn accepts(&self, table: &Table, level: &str) -> bool {
        let first = self.levels.first().copied().unwrap_or_default();
        let place = |level: &str| table.levels.iter().position(|known| known == level);
        let is_ordered = |compare: fn(&usize, &usize) -> bool| {
            place(level)
                .zip(place(first))
                .is_some_and(|(actual, bound)| compare(&actual, &bound))
        };
        match self.op {
            Op::Eq => level == first,
            Op::Ne => level != first,
            Op::Gte => is_ordered(usize::ge),
            Op::Lte => is_ordered(usize::le),
            Op::In | Op::Contains => self.levels.contains(&level),
        }
    }
}

/// Whether a chart that nobody has played passes every condition. It has no value for anything but its lamp.
pub fn accepts_unplayed(conditions: &[Condition]) -> bool {
    let unplayed = Lamp::NoPlay.id();
    conditions.iter().all(|condition| match condition {
        Condition::Lamp { op, values } => match (op, values.first()) {
            (Op::Eq, Some(first)) => unplayed == *first,
            (Op::Ne, Some(first)) => unplayed != *first,
            (Op::Gte, Some(first)) => unplayed >= *first,
            (Op::Lte, Some(first)) => unplayed <= *first,
            _ => values.contains(&unplayed),
        },
        _ => false,
    })
}

/// Checks all filters, and names every one that cannot be used.
pub fn compile(filters: &[RawFilter<'_>], table: &Table) -> Result<Compiled, Vec<Issue>> {
    let mut issues = Vec::new();
    let mut conditions = Vec::new();
    let mut rules = Vec::new();
    let mut is_about_table = false;
    for (index, filter) in filters.iter().enumerate() {
        let mut refuse = |reason| issues.push(Issue { index, reason });
        if index >= MAX_FILTERS {
            refuse(Problem::TooManyFilters);
            continue;
        }
        if !filter.field.ops().contains(&filter.op) {
            refuse(Problem::OpNotAllowed);
            continue;
        }
        if length(filter.value) > MAX_VALUE_LENGTH {
            refuse(Problem::ValueInvalid);
            continue;
        }
        match filter.field {
            Field::Table if trim(filter.value).to_lowercase() == table.id => is_about_table = true,
            Field::Level => match LevelRule::read(*filter, table) {
                Some(rule) => rules.push(rule),
                None => refuse(Problem::ValueInvalid),
            },
            _ => match read_condition(*filter) {
                Some(condition) => conditions.push(condition),
                None => refuse(Problem::ValueInvalid),
            },
        }
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    if !is_about_table && rules.is_empty() {
        return Ok(Compiled { conditions, entries: None });
    }

    let mut titles = Vec::new();
    conditions.retain(|condition| {
        if let Condition::Title { text, .. } = condition {
            titles.push(comparable(text));
            return false;
        }
        true
    });
    let has_title = |entry: &TableEntry| {
        titles.is_empty() || {
            let title = comparable(&entry.title);
            titles.iter().all(|part| title.contains(part))
        }
    };
    let entries = table.entries.iter().enumerate();
    let entries = entries.filter(|(_, entry)| rules.iter().all(|rule| rule.accepts(table, &entry.level)) && has_title(entry));
    Ok(Compiled {
        conditions,
        entries: Some(entries.map(|(place, _)| place).collect()),
    })
}
