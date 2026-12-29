//! Conditions for what rows have in the properties of their source.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use sqlx::{MySql, QueryBuilder};
use uuid::Uuid;

use super::{Calendar, DateTest, FlagTest, SetTest, TextTest, push_period};
use crate::{
    memo::source::{Held, PropertyType, StatusGroup},
    time::Timestamp,
};

/// Stands for whoever asks, so that everybody finds their own rows with the same view.
const ME: &str = "me";

/// A condition for one property. Its type tells which operators there are, and only the source knows the type. So this is kept as it was
/// sent, and read whenever somebody asks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertyRule {
    pub property_id: Uuid,
    operator: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
    /// Which end of a period in a date counts.
    #[serde(default, skip_serializing_if = "Side::is_start")]
    side: Side,
    #[serde(skip)]
    test: Option<PropertyTest>,
    /// Whether what the rows have was worked out for this query.
    #[serde(skip)]
    is_made: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    #[default]
    Start,
    End,
    /// Any time in between, as calendars need it.
    Any,
}

/// What a condition asks for, once the type of the property is known.
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyTest {
    Title(TextTest),
    Text(TextTest),
    Number(NumberTest),
    ItemNumber(NumberTest),
    Checkbox(FlagTest),
    /// Files as well, which are only asked whether there are any.
    Options(SetTest<Uuid>),
    Groups(GroupTest),
    People(SetTest<String>),
    Date(DateTest),
    HasDate(Presence),
    HasFiles(Presence),
    Related(SetTest<Uuid>),
    /// When the page was made or changed.
    PageTime(&'static str, DateTest),
    PagePerson(&'static str, SetTest<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operator", content = "value", rename_all = "snake_case")]
pub enum NumberTest {
    #[serde(rename = "=")]
    Is(f64),
    #[serde(rename = "!=")]
    IsNot(f64),
    #[serde(rename = ">")]
    Above(f64),
    #[serde(rename = "<")]
    Below(f64),
    #[serde(rename = ">=")]
    AtLeast(f64),
    #[serde(rename = "<=")]
    AtMost(f64),
    Empty,
    NotEmpty,
}

/// Tests a status for what its option stands for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operator", content = "value", rename_all = "snake_case")]
pub enum GroupTest {
    GroupAnyOf(Vec<StatusGroup>),
    GroupNoneOf(Vec<StatusGroup>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operator", rename_all = "snake_case")]
pub enum Presence {
    Empty,
    NotEmpty,
}

impl Side {
    // Serde asks with a reference.
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde wants it this way")]
    fn is_start(&self) -> bool {
        *self == Self::Start
    }
}

impl PropertyRule {
    fn read<T: DeserializeOwned>(&self) -> Option<T> {
        let mut test = Map::from_iter([("operator".to_owned(), Value::from(self.operator.clone()))]);
        if let Some(value) = &self.value {
            test.insert("value".to_owned(), value.clone());
        }
        serde_json::from_value(Value::Object(test)).ok()
    }

    /// Reads the test as the type of the property wants it, and tells whether that was possible.
    pub(super) fn fit(&mut self, Held { kind, is_made }: Held) -> bool {
        self.is_made = is_made;
        let texts = || self.read::<TextTest>().filter(TextTest::is_short);
        let dates = || self.read::<DateTest>().filter(DateTest::is_short);
        let people = || self.read::<SetTest<String>>().filter(SetTest::is_short);
        self.test = match kind {
            PropertyType::Title => texts().map(PropertyTest::Title),
            PropertyType::Text | PropertyType::Url | PropertyType::Email | PropertyType::Phone | PropertyType::Place => {
                texts().map(PropertyTest::Text)
            }
            PropertyType::Number => self.read().map(PropertyTest::Number),
            PropertyType::UniqueId => self.read().map(PropertyTest::ItemNumber),
            PropertyType::Checkbox => self.read().map(PropertyTest::Checkbox),
            PropertyType::Select | PropertyType::MultiSelect | PropertyType::Status => {
                let groups = (kind == PropertyType::Status)
                    .then(|| self.read().map(PropertyTest::Groups))
                    .flatten();
                groups.or_else(|| self.read().filter(SetTest::is_short).map(PropertyTest::Options))
            }
            PropertyType::Person => people().map(PropertyTest::People),
            PropertyType::Verification => self.read().map(PropertyTest::HasDate),
            PropertyType::Button => None,
            PropertyType::Date => self.read().map(PropertyTest::HasDate).or_else(|| dates().map(PropertyTest::Date)),
            PropertyType::Files => self.read().map(PropertyTest::HasFiles),
            PropertyType::Relation => self.read().filter(SetTest::is_short).map(PropertyTest::Related),
            // What they come to is not known here, only when the rows are asked for.
            PropertyType::Rollup | PropertyType::Formula => return true,
            PropertyType::CreatedTime => dates().map(|test| PropertyTest::PageTime("page.created_at", test)),
            PropertyType::EditedTime => dates().map(|test| PropertyTest::PageTime("page.updated_at", test)),
            PropertyType::CreatedBy => people().map(|test| PropertyTest::PagePerson("page.created_by", test)),
            PropertyType::EditedBy => people().map(|test| PropertyTest::PagePerson("page.updated_by", test)),
        };
        self.test.is_some()
    }

    /// Adds what is true for the rows that it finds. The query calls the page of the row `page`.
    pub(super) fn push_to(&self, query: &mut QueryBuilder<MySql>, user_id: &str, calendar: Calendar) {
        let id = self.property_id;
        let table = if self.is_made { "made" } else { "memo_value" };
        let rows = format!("FROM {table} AS value WHERE value.page_id = page.id AND value.property_id = '{id}'");
        let first = |column: &str| format!("(SELECT value.{column} {rows} AND value.position = 0)");
        let presence = |query: &mut QueryBuilder<MySql>, presence: Presence| {
            query.push(match presence {
                Presence::Empty => "NOT EXISTS (SELECT 1 ",
                Presence::NotEmpty => "EXISTS (SELECT 1 ",
            });
            query.push(&rows).push(")");
        };
        let person = |id: &String| if id == ME { user_id.to_owned() } else { id.clone() };
        match &self.test {
            // Nobody has asked for the type yet, or it has no such test.
            None => {
                query.push("TRUE");
            }
            Some(PropertyTest::Title(test)) => test.push_to(query, "page.title"),
            Some(PropertyTest::Text(test)) => test.push_to(query, &format!("COALESCE({}, '')", first("text"))),
            Some(PropertyTest::Number(test)) => test.push_to(query, &first("number")),
            Some(PropertyTest::ItemNumber(test)) => test.push_to(query, "page.item_number"),
            Some(PropertyTest::Checkbox(FlagTest::Is(is_true))) => {
                query
                    .push("(COALESCE(")
                    .push(first("number"))
                    .push(", 0) = ")
                    .push_bind(*is_true)
                    .push(")");
            }
            Some(PropertyTest::Options(test)) => test.push_to(query, &rows, "value.option_id", ToString::to_string),
            Some(PropertyTest::Related(test)) => test.push_to(query, &rows, "value.target_page_id", ToString::to_string),
            Some(PropertyTest::Groups(test)) => {
                let (GroupTest::GroupAnyOf(groups) | GroupTest::GroupNoneOf(groups)) = test;
                if matches!(test, GroupTest::GroupNoneOf(_)) {
                    query.push("NOT ");
                }
                query
                    .push("EXISTS (SELECT 1 FROM memo_value AS value JOIN memo_option AS chosen ON chosen.id = value.option_id ")
                    .push(format!("WHERE value.page_id = page.id AND value.property_id = '{id}' AND (FALSE"));
                for group in groups {
                    query.push(" OR chosen.status_group = ").push_bind(*group);
                }
                query.push("))");
            }
            Some(PropertyTest::People(test)) => test.push_to(query, &rows, "value.target_user_id", person),
            Some(PropertyTest::HasDate(test) | PropertyTest::HasFiles(test)) => presence(query, *test),
            Some(PropertyTest::Date(test)) => {
                query.push("EXISTS (SELECT 1 ").push(&rows).push(" AND IF(value.has_time, ");
                self.push_dates(query, test.period(calendar));
                query.push(", ");
                self.push_dates(query, test.period(calendar.of_days()));
                query.push("))");
            }
            Some(PropertyTest::PageTime(column, test)) => push_period(query, column, test.period(calendar)),
            Some(PropertyTest::PagePerson(column, test)) => test.push_to(query, "FROM DUAL WHERE TRUE", column, person),
        }
    }

    fn push_dates(&self, query: &mut QueryBuilder<MySql>, (from, to): super::Period) {
        const END: &str = "COALESCE(value.date_to, value.date_from)";
        match self.side {
            Side::Start => push_period(query, "value.date_from", (from, to)),
            Side::End => push_period(query, END, (from, to)),
            Side::Any => {
                query.push("(TRUE");
                if let Some(from) = from {
                    query.push(" AND ").push(END).push(" >= ").push_bind(Timestamp::from(from));
                }
                if let Some(to) = to {
                    query.push(" AND value.date_from < ").push_bind(Timestamp::from(to));
                }
                query.push(")");
            }
        }
    }
}

impl NumberTest {
    fn push_to(self, query: &mut QueryBuilder<MySql>, column: &str) {
        let (operator, number) = match self {
            Self::Is(number) => (" = ", number),
            // Rows without a number have another one, too.
            Self::IsNot(number) => {
                query.push("NOT (").push(column).push(" <=> ").push_bind(number).push(")");
                return;
            }
            Self::Above(number) => (" > ", number),
            Self::Below(number) => (" < ", number),
            Self::AtLeast(number) => (" >= ", number),
            Self::AtMost(number) => (" <= ", number),
            Self::Empty => {
                query.push("(").push(column).push(" IS NULL)");
                return;
            }
            Self::NotEmpty => {
                query.push("(").push(column).push(" IS NOT NULL)");
                return;
            }
        };
        query.push("(").push(column).push(operator).push_bind(number).push(")");
    }
}
