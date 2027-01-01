//! What a row has in its properties. Every kind of value has columns of its own, so that the database can sort and compare them.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use sqlx::{MySqlConnection, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{
    Source,
    property::{Property, PropertyType},
};
use crate::{
    memo::{formula::Fact, origin::is_one_place, schedule::Reminder},
    time::Timestamp,
};

pub(super) const MAX_TEXT_CHARS: usize = 20_000;
const MAX_ADDRESS_BYTES: usize = 2048;
const MAX_EMAIL_BYTES: usize = 320;
const MAX_PLACE_CHARS: usize = 500;
const MAX_PHONE_CHARS: usize = 50;
/// How many options, people or files one property of a row has.
const MAX_ITEMS: usize = 100;
/// How many rows a relation of one row leads to.
const MAX_RELATED: usize = 1000;
/// How many of these come along with the row. The others are for those who ask for them.
pub(super) const RELATED_SHOWN: usize = 100;
/// So many cells go into one statement, which has a limit for its placeholders.
const CELLS_AT_ONCE: usize = 1000;

/// The values of a page by the names of the properties. What is empty is missing.
pub type Values = BTreeMap<Uuid, Value>;
/// `null` empties a property.
pub type ValueChanges = HashMap<Uuid, Option<Value>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Text(String),
    Number(f64),
    Select(Uuid),
    MultiSelect(Vec<Uuid>),
    Status(Uuid),
    Date(DateValue),
    Person(Vec<String>),
    Files(Vec<Uuid>),
    Checkbox(bool),
    Url(String),
    Email(String),
    Phone(String),
    Relation(Vec<Uuid>),
    Place(Place),
    Verification(Verification),
    /// These two are worked out by the hub, and nobody can write them.
    Rollup(Made),
    Formula(Made),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Place {
    /// What the user has written, also when they have looked for it.
    pub name: String,
    #[serde(default, deserialize_with = "or_nothing", skip_serializing_if = "String::is_empty")]
    address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    latitude: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    longitude: Option<f64>,
    /// The number that Apple has for it. Clients ask with that for everything else, because nobody may keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place_id: Option<String>,
}

/// Only the end comes from the user. The hub knows the rest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verification {
    #[serde(default)]
    pub until: Option<Moment>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub at: Option<Timestamp>,
}

/// What a formula or a rollup comes to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Made {
    Text(String),
    Number(f64),
    Checkbox(bool),
    Date(DateValue),
    Person(String),
    Page(String),
    List(Vec<Made>),
}

/// A day or a moment, or everything between two of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DateValue {
    pub from: Moment,
    #[serde(default)]
    pub to: Option<Moment>,
    /// Where the clock hangs that the user has read the time from. Clients show it there.
    #[serde(default)]
    pub time_zone: Option<String>,
    /// Lets the hub and the devices of the user tell them of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminder: Option<Reminder>,
}

/// Either a day as `2027-02-03`, or a moment as `2027-02-03T04:00:00.000Z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Moment {
    Day(NaiveDate),
    Time(Timestamp),
}

/// One row of the table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    text: Option<String>,
    number: Option<f64>,
    date_from: Option<Timestamp>,
    date_to: Option<Timestamp>,
    has_time: bool,
    time_zone: Option<String>,
    option_id: Option<String>,
    target_page_id: Option<String>,
    target_user_id: Option<String>,
    file_id: Option<String>,
    /// What the other columns have no room for. It depends on the type of the property.
    content: Option<Json<serde_json::Value>>,
}

impl TryFrom<String> for Moment {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if let Ok(day) = NaiveDate::parse_from_str(&text, "%Y-%m-%d") {
            // This knows which years the database understands.
            return Timestamp::checked(day.and_time(NaiveTime::MIN).and_utc())
                .map(|_| Self::Day(day))
                .map_err(|_| "the year is out of range");
        }
        text.parse().map(Self::Time).map_err(|_| "neither a day nor a moment")
    }
}

impl From<Moment> for String {
    fn from(moment: Moment) -> Self {
        match moment {
            Moment::Day(day) => day.format("%Y-%m-%d").to_string(),
            Moment::Time(time) => time.to_string(),
        }
    }
}

impl Moment {
    /// Days begin at midnight in UTC in the database, wherever the user is.
    pub(super) fn stored(self) -> Timestamp {
        match self {
            Self::Day(day) => day.and_time(NaiveTime::MIN).and_utc().into(),
            Self::Time(time) => time,
        }
    }

    /// The day on which it is where the user is.
    pub(super) fn day_in(self, zone: chrono_tz::Tz) -> NaiveDate {
        match self {
            Self::Day(day) => day,
            Self::Time(time) => time.utc().with_timezone(&zone).date_naive(),
        }
    }

    fn read(stored: Timestamp, has_time: bool) -> Self {
        if has_time {
            Self::Time(stored)
        } else {
            Self::Day(stored.utc().date_naive())
        }
    }

    fn has_time(self) -> bool {
        matches!(self, Self::Time(_))
    }
}

impl DateValue {
    fn is_valid(&self) -> bool {
        let is_in_order = self
            .to
            .is_none_or(|to| to.has_time() == self.from.has_time() && to.stored() >= self.from.stored());
        let is_known = |zone: &String| self.from.has_time() && zone.parse::<chrono_tz::Tz>().is_ok();
        is_in_order && self.time_zone.as_ref().is_none_or(is_known)
    }
}

/// `null` is the same as an empty text.
fn or_nothing<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

impl Place {
    fn is_valid(&self) -> bool {
        (1..=MAX_PLACE_CHARS).contains(&self.name.chars().count())
            && self.address.chars().count() <= MAX_PLACE_CHARS
            && (self.address.is_empty() || self.place_id.is_none())
            && is_one_place(self.latitude, self.longitude, self.place_id.as_deref())
    }

    /// The same for the same place.
    fn write(&self) -> String {
        match (&self.place_id, self.latitude, self.longitude) {
            (None, Some(latitude), Some(longitude)) => format!("{} {latitude} {longitude}", self.name),
            (id, ..) => format!("{} {}", self.name, id.as_deref().unwrap_or_default()),
        }
    }
}

impl Made {
    /// What a formula has come to, if that is anything.
    pub(super) fn of(fact: &Fact) -> Option<Self> {
        Some(match fact {
            Fact::Nothing => return None,
            Fact::Text(text) => Self::Text(text.clone()),
            Fact::Number(number) => Self::Number(*number),
            Fact::Flag(is_true) => Self::Checkbox(*is_true),
            Fact::Date(date) => Self::Date(date.clone()),
            Fact::Person(id) => Self::Person(id.clone()),
            Fact::Page(id) => Self::Page(id.clone()),
            Fact::List(items) => Self::List(items.iter().filter_map(Self::of).collect()),
        })
    }

    /// Everything that is not a list itself.
    pub(super) fn items(&self) -> Vec<&Self> {
        if let Self::List(items) = self {
            items.iter().flat_map(Self::items).collect()
        } else {
            vec![self]
        }
    }

    fn retain_pages(&mut self, is_wanted: &impl Fn(&str) -> bool) {
        match self {
            Self::List(items) => {
                items.retain(|item| !matches!(item, Self::Page(id) if !is_wanted(id)));
                for item in items {
                    item.retain_pages(is_wanted);
                }
            }
            Self::Page(id) if !is_wanted(id) => *self = Self::List(Vec::new()),
            _ => {}
        }
    }

    /// The ids of everybody in it.
    pub(super) fn people(&mut self) -> Vec<&mut String> {
        match self {
            Self::Person(id) => vec![id],
            Self::List(items) => items.iter_mut().flat_map(Self::people).collect(),
            _ => Vec::new(),
        }
    }

    pub(in crate::memo) fn write(&self) -> String {
        match self {
            Self::Text(text) | Self::Person(text) | Self::Page(text) => text.clone(),
            Self::Number(number) => number.to_string(),
            Self::Checkbox(is_checked) => is_checked.to_string(),
            Self::Date(date) => date.write(),
            Self::List(_) => self.items().into_iter().map(Self::write).collect::<Vec<_>>().join(", "),
        }
    }
}

impl DateValue {
    fn write(&self) -> String {
        format!("{} {:?}", String::from(self.from), self.to.map(String::from))
    }
}

fn is_unique<T: std::hash::Hash + Eq>(items: &[T]) -> bool {
    items.len() <= MAX_ITEMS && items.iter().collect::<HashSet<_>>().len() == items.len()
}

impl Value {
    pub fn kind(&self) -> PropertyType {
        match self {
            Self::Text(_) => PropertyType::Text,
            Self::Number(_) => PropertyType::Number,
            Self::Select(_) => PropertyType::Select,
            Self::MultiSelect(_) => PropertyType::MultiSelect,
            Self::Status(_) => PropertyType::Status,
            Self::Date(_) => PropertyType::Date,
            Self::Person(_) => PropertyType::Person,
            Self::Files(_) => PropertyType::Files,
            Self::Checkbox(_) => PropertyType::Checkbox,
            Self::Url(_) => PropertyType::Url,
            Self::Email(_) => PropertyType::Email,
            Self::Phone(_) => PropertyType::Phone,
            Self::Relation(_) => PropertyType::Relation,
            Self::Place(_) => PropertyType::Place,
            Self::Verification(_) => PropertyType::Verification,
            Self::Rollup(_) => PropertyType::Rollup,
            Self::Formula(_) => PropertyType::Formula,
        }
    }

    /// The same as if somebody had written it, so that rows are compared and counted by it.
    pub(super) fn plain(fact: &Fact) -> Option<Self> {
        let value = match fact {
            Fact::Nothing => return None,
            Fact::Text(text) => Self::Text(text.clone()),
            Fact::Number(number) => Self::Number(*number),
            Fact::Flag(is_true) => Self::Checkbox(*is_true),
            Fact::Date(date) => Self::Date(date.clone()),
            Fact::Person(id) => Self::Person(vec![id.clone()]),
            Fact::Page(id) => Self::Relation(vec![id.parse().ok()?]),
            Fact::List(items) => {
                let people = items
                    .iter()
                    .map(|item| if let Fact::Person(id) = item { Some(id.clone()) } else { None });
                let pages = items
                    .iter()
                    .map(|item| if let Fact::Page(id) = item { id.parse().ok() } else { None });
                if let Some(ids) = people.collect() {
                    Self::Person(ids)
                } else if let Some(ids) = pages.collect() {
                    Self::Relation(ids)
                } else {
                    Self::Formula(Made::of(fact)?)
                }
            }
        };
        (!value.is_empty()).then_some(value)
    }

    /// Whether it says as much as no value at all.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(text) | Self::Url(text) | Self::Email(text) | Self::Phone(text) => text.is_empty(),
            Self::MultiSelect(ids) | Self::Files(ids) | Self::Relation(ids) => ids.is_empty(),
            Self::Rollup(Made::List(items)) | Self::Formula(Made::List(items)) => items.is_empty(),
            Self::Person(ids) => ids.is_empty(),
            Self::Checkbox(is_checked) => !is_checked,
            Self::Number(_)
            | Self::Select(_)
            | Self::Status(_)
            | Self::Date(_)
            | Self::Place(_)
            | Self::Verification(_)
            | Self::Rollup(_)
            | Self::Formula(_) => false,
        }
    }

    /// How many options, people or files it consists of.
    pub(super) fn count(&self) -> usize {
        match self {
            Self::MultiSelect(ids) | Self::Files(ids) | Self::Relation(ids) => ids.len(),
            Self::Person(ids) => ids.len(),
            Self::Rollup(made) | Self::Formula(made) => made.items().len(),
            _ => 1,
        }
    }

    /// What it consists of, in words that are the same for the same things.
    pub(super) fn parts(&self) -> Vec<String> {
        match self {
            Self::Text(text) | Self::Url(text) | Self::Email(text) | Self::Phone(text) => vec![text.clone()],
            Self::Number(number) => vec![number.to_string()],
            Self::Checkbox(is_checked) => vec![is_checked.to_string()],
            Self::Select(id) | Self::Status(id) => vec![id.to_string()],
            Self::MultiSelect(ids) | Self::Files(ids) | Self::Relation(ids) => ids.iter().map(Uuid::to_string).collect(),
            Self::Rollup(made) | Self::Formula(made) => made.items().into_iter().map(Made::write).collect(),
            Self::Person(ids) => ids.clone(),
            Self::Date(date) => vec![date.write()],
            Self::Place(place) => vec![place.write()],
            Self::Verification(verification) => vec![format!("{:?}", verification.until.map(String::from))],
        }
    }

    /// Whether a property can have it. Who the people are and whose the files are is not known here.
    pub fn fits(&self, property: &Property) -> bool {
        let has_option = |id: &Uuid| property.options.iter().any(|option| option.id == id.to_string());
        self.kind() == property.kind
            && match self {
                Self::Text(text) => text.chars().count() <= MAX_TEXT_CHARS,
                Self::Url(address) => address.len() <= MAX_ADDRESS_BYTES,
                Self::Email(address) => address.len() <= MAX_EMAIL_BYTES,
                Self::Phone(number) => number.chars().count() <= MAX_PHONE_CHARS,
                Self::Number(number) => number.is_finite(),
                Self::Select(id) | Self::Status(id) => has_option(id),
                Self::MultiSelect(ids) => is_unique(ids) && ids.iter().all(has_option),
                Self::Date(date) => date.is_valid(),
                Self::Place(place) => place.is_valid(),
                Self::Person(ids) => is_unique(ids),
                Self::Files(ids) => is_unique(ids),
                Self::Relation(ids) => {
                    let most = if property.config.is_single == Some(true) { 1 } else { MAX_RELATED };
                    ids.len() <= most && ids.iter().collect::<HashSet<_>>().len() == ids.len()
                }
                Self::Checkbox(_) | Self::Verification(_) => true,
                Self::Rollup(_) | Self::Formula(_) => false,
            }
    }

    pub fn files(&self) -> &[Uuid] {
        if let Self::Files(ids) = self { ids } else { &[] }
    }

    /// Every page that it leads to, also through what was worked out.
    pub(super) fn pages(&self) -> Vec<String> {
        match self {
            Self::Relation(ids) => ids.iter().map(Uuid::to_string).collect(),
            Self::Rollup(made) | Self::Formula(made) => {
                let pages = made.items().into_iter();
                pages
                    .filter_map(|item| if let Made::Page(id) = item { Some(id.clone()) } else { None })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn retain_pages(&mut self, is_wanted: &impl Fn(&str) -> bool) {
        match self {
            Self::Relation(ids) => ids.retain(|id| is_wanted(&id.to_string())),
            Self::Rollup(made) | Self::Formula(made) => made.retain_pages(is_wanted),
            _ => {}
        }
    }

    pub fn related(&self) -> &[Uuid] {
        if let Self::Relation(ids) = self { ids } else { &[] }
    }

    /// Names other options, for the copy of a property. An option without a copy is left out.
    pub fn with_options(self, other: impl Fn(Uuid) -> Option<Uuid>) -> Option<Self> {
        match self {
            Self::Select(id) => other(id).map(Self::Select),
            Self::Status(id) => other(id).map(Self::Status),
            Self::MultiSelect(ids) => Some(Self::MultiSelect(ids.into_iter().filter_map(other).collect())),
            value => Some(value),
        }
    }

    pub fn into_cells(self) -> Vec<Cell> {
        let of_text = |text| {
            vec![Cell {
                text: Some(text),
                ..Cell::default()
            }]
        };
        let of_number = |number| {
            vec![Cell {
                number: Some(number),
                ..Cell::default()
            }]
        };
        let of_option = |id: Uuid| Cell {
            option_id: Some(id.to_string()),
            ..Cell::default()
        };
        match self {
            Self::Text(text) | Self::Url(text) | Self::Email(text) | Self::Phone(text) => of_text(text),
            Self::Number(number) => of_number(number),
            Self::Checkbox(is_checked) => of_number(f64::from(u8::from(is_checked))),
            Self::Select(id) | Self::Status(id) => vec![of_option(id)],
            Self::MultiSelect(ids) => ids.into_iter().map(of_option).collect(),
            Self::Date(date) => vec![Cell {
                has_time: date.from.has_time(),
                date_from: Some(date.from.stored()),
                date_to: date.to.map(Moment::stored),
                time_zone: date.time_zone,
                content: date.reminder.map(|reminder| Json(json!(reminder))),
                ..Cell::default()
            }],
            Self::Person(ids) => {
                let cells = ids.into_iter().map(|id| Cell {
                    target_user_id: Some(id),
                    ..Cell::default()
                });
                cells.collect()
            }
            Self::Files(ids) => {
                let cells = ids.into_iter().map(|id| Cell {
                    file_id: Some(id.to_string()),
                    ..Cell::default()
                });
                cells.collect()
            }
            Self::Relation(ids) => {
                let cells = ids.into_iter().map(|id| Cell {
                    target_page_id: Some(id.to_string()),
                    ..Cell::default()
                });
                cells.collect()
            }
            Self::Place(place) => vec![Cell {
                content: Some(Json(json!(place))),
                text: Some(place.name),
                ..Cell::default()
            }],
            Self::Verification(verification) => vec![Cell {
                target_user_id: verification.by,
                date_from: verification.at,
                date_to: verification.until.map(Moment::stored),
                has_time: verification.until.is_some_and(Moment::has_time),
                ..Cell::default()
            }],
            Self::Rollup(_) | Self::Formula(_) => Vec::new(),
        }
    }

    /// Reads the cells of one property, in their order.
    fn read(kind: PropertyType, cells: &[Cell]) -> Option<Self> {
        let ids = |of: fn(&Cell) -> Option<&String>| cells.iter().filter_map(of).filter_map(|id| id.parse().ok()).collect::<Vec<Uuid>>();
        let first = cells.first()?;
        let value = match kind {
            PropertyType::Text => Self::Text(first.text.clone()?),
            PropertyType::Url => Self::Url(first.text.clone()?),
            PropertyType::Email => Self::Email(first.text.clone()?),
            PropertyType::Phone => Self::Phone(first.text.clone()?),
            PropertyType::Number => Self::Number(first.number?),
            PropertyType::Checkbox => Self::Checkbox(first.number? > 0.0),
            PropertyType::Select => Self::Select(*ids(|cell| cell.option_id.as_ref()).first()?),
            PropertyType::Status => Self::Status(*ids(|cell| cell.option_id.as_ref()).first()?),
            PropertyType::MultiSelect => Self::MultiSelect(ids(|cell| cell.option_id.as_ref())),
            PropertyType::Files => Self::Files(ids(|cell| cell.file_id.as_ref())),
            PropertyType::Relation => Self::Relation(ids(|cell| cell.target_page_id.as_ref())),
            PropertyType::Person => Self::Person(cells.iter().filter_map(|cell| cell.target_user_id.clone()).collect()),
            PropertyType::Date => Self::Date(DateValue {
                from: Moment::read(first.date_from?, first.has_time),
                to: first.date_to.map(|to| Moment::read(to, first.has_time)),
                time_zone: first.time_zone.clone(),
                reminder: first
                    .content
                    .clone()
                    .and_then(|Json(reminder)| serde_json::from_value(reminder).ok()),
            }),
            PropertyType::Place => Self::Place(serde_json::from_value(first.content.clone()?.0).ok()?),
            PropertyType::Verification => Self::Verification(Verification {
                until: first.date_to.map(|until| Moment::read(until, first.has_time)),
                by: first.target_user_id.clone(),
                at: first.date_from,
            }),
            PropertyType::Title
            | PropertyType::Rollup
            | PropertyType::Formula
            | PropertyType::UniqueId
            | PropertyType::CreatedTime
            | PropertyType::CreatedBy
            | PropertyType::EditedTime
            | PropertyType::EditedBy
            | PropertyType::Button => return None,
        };
        (!value.is_empty()).then_some(value)
    }
}

/// The files among some values.
pub fn files_of(values: &Values) -> impl Iterator<Item = &Uuid> {
    values.values().flat_map(Value::files)
}

/// Puts the columns of a value together.
macro_rules! to_cell {
    ($row:expr) => {
        Cell {
            text: $row.text,
            number: $row.number,
            date_from: $row.date_from,
            date_to: $row.date_to,
            has_time: $row.has_time,
            time_zone: $row.time_zone,
            option_id: $row.option_id,
            target_page_id: $row.target_page_id,
            target_user_id: $row.target_user_id,
            file_id: $row.file_id,
            content: $row.content,
        }
    };
}

/// Reads the values of rows, as far as they belong to the source that each of them is in now. Of the rows that a relation leads to, only the
/// first ones are among them.
pub async fn values_of(connection: &mut MySqlConnection, page_ids: &[&str]) -> sqlx::Result<HashMap<String, Values>> {
    let mut rows = all_values_of(connection, page_ids).await?;
    for value in rows.values_mut().flat_map(BTreeMap::values_mut) {
        if let Value::Relation(ids) = value {
            ids.truncate(RELATED_SHOWN);
        }
    }
    Ok(rows)
}

/// Reads the values of rows with everything that their relations lead to.
pub async fn all_values_of(connection: &mut MySqlConnection, page_ids: &[&str]) -> sqlx::Result<HashMap<String, Values>> {
    if page_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let cells = sqlx::query!(
        r#"SELECT value.page_id, value.property_id, property.type AS "kind: PropertyType", value.text, value.number,
                  value.date_from, value.date_to, value.has_time AS "has_time: bool", value.time_zone, value.option_id,
                  value.target_page_id, value.target_user_id, value.file_id, value.content AS "content: Json<serde_json::Value>"
           FROM memo_value AS value
           JOIN memo_property AS property ON property.id = value.property_id AND property.deleted_at IS NULL
           JOIN memo_page AS page ON page.id = value.page_id AND page.source_id = property.source_id
           WHERE value.page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
           ORDER BY value.page_id, value.property_id, value.position"#,
        Json(page_ids)
    );
    let mut pages: HashMap<String, HashMap<String, (PropertyType, Vec<Cell>)>> = HashMap::new();
    for cell in cells.fetch_all(&mut *connection).await? {
        let properties = pages.entry(cell.page_id).or_default();
        let (_, cells) = properties.entry(cell.property_id).or_insert_with(|| (cell.kind, Vec::new()));
        cells.push(to_cell!(cell));
    }
    let read = pages.into_iter().map(|(page_id, properties)| {
        let values = properties
            .into_iter()
            .filter_map(|(id, (kind, cells))| Some((id.parse().ok()?, Value::read(kind, &cells)?)));
        (page_id, values.collect())
    });
    let mut read: HashMap<String, Values> = read.collect();
    let mirrored = sqlx::query!(
        r#"SELECT page.id AS page_id, mirror.id AS property_id, value.page_id AS target_id
           FROM memo_page AS page
           JOIN memo_property AS mirror ON mirror.source_id = page.source_id AND mirror.deleted_at IS NULL AND mirror.mirror_of IS NOT NULL
           JOIN memo_property AS original ON original.id = mirror.mirror_of
           JOIN memo_value AS value ON value.target_page_id = page.id AND value.property_id = original.id
           JOIN memo_page AS origin ON origin.id = value.page_id AND origin.source_id = original.source_id
           WHERE page.id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
           ORDER BY origin.position, origin.id"#,
        Json(page_ids)
    );
    for row in mirrored.fetch_all(connection).await? {
        let (Ok(property_id), Ok(target_id)) = (row.property_id.parse(), row.target_id.parse()) else {
            continue;
        };
        let values = read.entry(row.page_id).or_default();
        if let Value::Relation(ids) = values.entry(property_id).or_insert_with(|| Value::Relation(Vec::new())) {
            ids.push(target_id);
        }
    }
    Ok(read)
}

/// Reads what all rows of a source have in some properties. Pages that have left the source may be among them, because looking at every
/// page would take several times as long.
pub(super) async fn values_in(
    connection: &mut MySqlConnection,
    source: &Source,
    property_ids: &HashSet<Uuid>,
) -> sqlx::Result<HashMap<String, Values>> {
    let mut rows = HashMap::<String, Values>::new();
    for id in property_ids {
        let Some(kind) = source.kind_of(*id) else { continue };
        let cells = sqlx::query!(
            r#"SELECT page_id, position, text, number, date_from, date_to, has_time AS "has_time: bool", time_zone, option_id,
                      target_page_id, target_user_id, file_id, content AS "content: Json<serde_json::Value>"
               FROM memo_value WHERE property_id = ?"#,
            id.to_string()
        );
        let mut pages: HashMap<String, Vec<(u16, Cell)>> = HashMap::new();
        for cell in cells.fetch_all(&mut *connection).await? {
            pages.entry(cell.page_id).or_default().push((cell.position, to_cell!(cell)));
        }
        for (page_id, mut cells) in pages {
            cells.sort_by_key(|(position, _)| *position);
            let cells: Vec<_> = cells.into_iter().map(|(_, cell)| cell).collect();
            if let Some(value) = Value::read(kind, &cells) {
                rows.entry(page_id).or_default().insert(*id, value);
            }
        }
    }
    Ok(rows)
}

/// Reads what some pages have in one property that is stored with them.
pub(super) async fn values_among(
    connection: &mut MySqlConnection,
    property: &Property,
    page_ids: &[&str],
) -> sqlx::Result<HashMap<String, Value>> {
    let cells = sqlx::query!(
        r#"SELECT page_id, text, number, date_from, date_to, has_time AS "has_time: bool", time_zone, option_id, target_page_id,
                  target_user_id, file_id, content AS "content: Json<serde_json::Value>"
           FROM memo_value WHERE property_id = ? AND page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
           ORDER BY page_id, position"#,
        property.id,
        Json(page_ids)
    );
    let mut pages: HashMap<String, Vec<Cell>> = HashMap::new();
    for cell in cells.fetch_all(connection).await? {
        pages.entry(cell.page_id).or_default().push(to_cell!(cell));
    }
    let values = pages
        .into_iter()
        .filter_map(|(id, cells)| Some((id, Value::read(property.kind, &cells)?)));
    Ok(values.collect())
}

/// Writes values for rows that have none in these properties yet.
pub async fn insert(connection: &mut MySqlConnection, values: Vec<(String, String, Value)>) -> sqlx::Result<()> {
    let cells: Vec<_> = values
        .into_iter()
        .filter(|(_, _, value)| !value.is_empty())
        .flat_map(|(page_id, property_id, value)| {
            let cells = value.into_cells().into_iter().enumerate();
            cells.map(move |(position, cell)| (page_id.clone(), property_id.clone(), position, cell))
        })
        .collect();
    for cells in cells.chunks(CELLS_AT_ONCE) {
        let mut query = QueryBuilder::new(
            "INSERT INTO memo_value (page_id, property_id, position, text, number, date_from, date_to, has_time, time_zone, option_id, \
             target_page_id, target_user_id, file_id, content) ",
        );
        query.push_values(cells, |mut row, (page_id, property_id, position, cell)| {
            row.push_bind(page_id)
                .push_bind(property_id)
                .push_bind(u16::try_from(*position).unwrap_or(u16::MAX))
                .push_bind(&cell.text)
                .push_bind(cell.number)
                .push_bind(cell.date_from)
                .push_bind(cell.date_to)
                .push_bind(cell.has_time)
                .push_bind(&cell.time_zone)
                .push_bind(&cell.option_id)
                .push_bind(&cell.target_page_id)
                .push_bind(&cell.target_user_id)
                .push_bind(&cell.file_id)
                .push_bind(&cell.content);
        });
        query.build().execute(&mut *connection).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn date(value: serde_json::Value) -> Option<bool> {
        serde_json::from_value::<DateValue>(value).ok().map(|date| date.is_valid())
    }

    #[test]
    fn knows_days_and_moments() {
        assert_eq!(date(json!({ "from": "2027-02-03" })), Some(true));
        assert_eq!(date(json!({ "from": "2027-02-03", "to": "2027-02-01" })), Some(false));
        assert_eq!(date(json!({ "from": "2027-02-03", "to": "2027-02-04T10:00:00Z" })), Some(false));
        assert_eq!(
            date(json!({ "from": "2027-02-03", "timeZone": "Asia/Seoul" })),
            Some(false),
            "a day has no zone"
        );
        assert_eq!(
            date(json!({ "from": "2027-02-03T10:00:00+09:00", "timeZone": "Asia/Seoul" })),
            Some(true)
        );
        assert_eq!(
            date(json!({ "from": "2027-02-03T10:00:00Z", "timeZone": "Moon/Crater" })),
            Some(false)
        );
        assert_eq!(date(json!({ "from": "tomorrow" })), None);
    }

    #[test]
    fn comes_back_from_the_table() {
        let id = Uuid::new_v4();
        for value in [
            Value::Text("글".to_owned()),
            Value::Number(-1.5),
            Value::Checkbox(true),
            Value::Select(id),
            Value::MultiSelect(vec![id, Uuid::new_v4()]),
            Value::Files(vec![id]),
            Value::Relation(vec![id, Uuid::new_v4()]),
            Value::Person(vec!["user".to_owned()]),
            serde_json::from_value(json!({ "date": { "from": "2027-02-03", "to": "2027-02-05", "timeZone": null } })).unwrap(),
            serde_json::from_value(json!({ "date": { "from": "2027-02-03T01:00:00.000Z", "to": null, "timeZone": "Asia/Seoul" } }))
                .unwrap(),
        ] {
            assert_eq!(Value::read(value.kind(), &value.clone().into_cells()), Some(value));
        }
        assert_eq!(Value::read(PropertyType::Checkbox, &Value::Checkbox(false).into_cells()), None);
    }
}
