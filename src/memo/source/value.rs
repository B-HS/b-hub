//! What a row has in its properties. Every kind of value has columns of its own, so that the database can sort and compare them.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{
    Source,
    property::{Property, PropertyType},
};
use crate::time::Timestamp;

pub(super) const MAX_TEXT_CHARS: usize = 20_000;
const MAX_ADDRESS_BYTES: usize = 2048;
const MAX_EMAIL_BYTES: usize = 320;
const MAX_PHONE_CHARS: usize = 50;
/// How many options, people or files one property of a row has.
const MAX_ITEMS: usize = 100;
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
    target_user_id: Option<String>,
    file_id: Option<String>,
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
        }
    }

    /// Whether it says as much as no value at all.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(text) | Self::Url(text) | Self::Email(text) | Self::Phone(text) => text.is_empty(),
            Self::MultiSelect(ids) | Self::Files(ids) => ids.is_empty(),
            Self::Person(ids) => ids.is_empty(),
            Self::Checkbox(is_checked) => !is_checked,
            Self::Number(_) | Self::Select(_) | Self::Status(_) | Self::Date(_) => false,
        }
    }

    /// How many options, people or files it consists of.
    pub(super) fn count(&self) -> usize {
        match self {
            Self::MultiSelect(ids) | Self::Files(ids) => ids.len(),
            Self::Person(ids) => ids.len(),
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
            Self::MultiSelect(ids) | Self::Files(ids) => ids.iter().map(Uuid::to_string).collect(),
            Self::Person(ids) => ids.clone(),
            Self::Date(date) => vec![format!("{} {:?}", String::from(date.from), date.to.map(String::from))],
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
                Self::Person(ids) => is_unique(ids),
                Self::Files(ids) => is_unique(ids),
                Self::Checkbox(_) => true,
            }
    }

    pub fn files(&self) -> &[Uuid] {
        if let Self::Files(ids) = self { ids } else { &[] }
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
            PropertyType::Person => Self::Person(cells.iter().filter_map(|cell| cell.target_user_id.clone()).collect()),
            PropertyType::Date => Self::Date(DateValue {
                from: Moment::read(first.date_from?, first.has_time),
                to: first.date_to.map(|to| Moment::read(to, first.has_time)),
                time_zone: first.time_zone.clone(),
            }),
            PropertyType::Title
            | PropertyType::UniqueId
            | PropertyType::CreatedTime
            | PropertyType::CreatedBy
            | PropertyType::EditedTime
            | PropertyType::EditedBy => return None,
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
            target_user_id: $row.target_user_id,
            file_id: $row.file_id,
        }
    };
}

/// Reads the values of rows, as far as they belong to the source that each of them is in now.
pub async fn values_of(connection: &mut MySqlConnection, page_ids: &[&str]) -> sqlx::Result<HashMap<String, Values>> {
    if page_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let cells = sqlx::query!(
        r#"SELECT value.page_id, value.property_id, property.type AS "kind: PropertyType", value.text, value.number,
                  value.date_from, value.date_to, value.has_time AS "has_time: bool", value.time_zone, value.option_id,
                  value.target_user_id, value.file_id
           FROM memo_value AS value
           JOIN memo_property AS property ON property.id = value.property_id AND property.deleted_at IS NULL
           JOIN memo_page AS page ON page.id = value.page_id AND page.source_id = property.source_id
           WHERE value.page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
           ORDER BY value.page_id, value.property_id, value.position"#,
        Json(page_ids)
    );
    let mut pages: HashMap<String, HashMap<String, (PropertyType, Vec<Cell>)>> = HashMap::new();
    for cell in cells.fetch_all(connection).await? {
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
    Ok(read.collect())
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
                      target_user_id, file_id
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
             target_user_id, file_id) ",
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
                .push_bind(&cell.target_user_id)
                .push_bind(&cell.file_id);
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
