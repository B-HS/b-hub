//! Finds the rows of a source for a view: filtered, sorted, in groups, and with what is calculated from them.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet},
};

use chrono::{Datelike, NaiveDate};
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{MySqlConnection, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{
    Source,
    calculate::{Calculator, MAX_CALCULATED_ROWS},
    property::{Property, PropertyType, StatusGroup},
    row::Row,
    value::{DateValue, Moment, Value, Values, values_in, values_of},
    view::{View, ViewConfig},
};
use crate::{
    error::{AppError, Result},
    like,
    memo::{
        Memo,
        access::{Role, hidden_rows},
        filter::{Calendar, RowFilter},
        page::Page,
        search::{Direction, MAX_OFFSET, Offset, Sort},
        settings::{TimeZone, WeekStart},
        space::Space,
    },
};

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;
const DEFAULT_GROUP_LIMIT: u32 = 25;
/// How many rows are in one answer, however many groups there are. The others come group by group.
const MAX_GROUPED: usize = 1000;
const MAX_TEXT_CHARS: usize = 200;
const MAX_SORTS: usize = 10;
const MAX_CALCULATIONS: usize = 200;
const MAX_PROPERTIES: usize = 200;

/// How a query reads what was worked out for it. It has the names that the columns have in `memo_value`.
const MADE: &str = ", '$[*]' COLUMNS (
    page_id varchar(36) PATH '$.page_id', property_id varchar(36) PATH '$.property_id', position int PATH '$.position',
    text mediumtext PATH '$.text', number double PATH '$.number', date_from datetime(3) PATH '$.date_from',
    date_to datetime(3) PATH '$.date_to', has_time int PATH '$.has_time', target_user_id varchar(36) PATH '$.target_user_id',
    target_page_id varchar(36) PATH '$.target_page_id'
)) AS line) ";

/// Which rows somebody wants to see, and how. What is missing here comes from the view.
#[derive(Clone, Debug, Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct RowQuery {
    view_id: Option<Uuid>,
    #[garde(dive)]
    filter: Option<RowFilter>,
    /// Has to be true besides everything else, as what a dashboard says for all of its views.
    #[garde(dive)]
    also: Option<RowFilter>,
    #[garde(inner(length(max = MAX_SORTS)))]
    sorts: Option<Vec<RowSort>>,
    /// All of these words have to be in the title or in the values.
    #[garde(inner(length(chars, max = MAX_TEXT_CHARS)))]
    text: Option<String>,
    #[garde(dive)]
    group: Option<Grouping>,
    #[garde(dive)]
    subgroup: Option<Grouping>,
    /// Asks for more of one group, by the names of it and maybe of the one inside of it.
    #[garde(inner(length(min = 1, max = 2)))]
    group_keys: Option<Vec<serde_json::Value>>,
    #[garde(inner(length(max = MAX_CALCULATIONS)))]
    calculations: Option<Vec<Calculation>>,
    /// Which properties the rows are to have with them. Otherwise it is all of them.
    #[garde(inner(length(max = MAX_PROPERTIES)))]
    properties: Option<Vec<Uuid>>,
    time_zone: Option<TimeZone>,
    /// Charts need no rows, and ask for none with a zero.
    #[garde(inner(range(max = MAX_LIMIT)))]
    limit: Option<u32>,
    cursor: Option<Offset>,
}

/// What visitors of a published database may ask for.
#[derive(Clone, Debug, Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct VisitorQuery {
    /// Has to be true besides what the view says.
    #[garde(dive)]
    filter: Option<RowFilter>,
    #[garde(inner(length(max = MAX_SORTS)))]
    sorts: Option<Vec<RowSort>>,
    #[garde(inner(length(chars, max = MAX_TEXT_CHARS)))]
    text: Option<String>,
    #[garde(inner(length(min = 1, max = 2)))]
    group_keys: Option<Vec<serde_json::Value>>,
    pub(super) time_zone: Option<TimeZone>,
    #[garde(inner(range(max = MAX_LIMIT)))]
    limit: Option<u32>,
    cursor: Option<Offset>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RowSort {
    #[serde(rename_all = "camelCase")]
    Property {
        property_id: Uuid,
        #[serde(default)]
        direction: Direction,
    },
    /// Something that every page has.
    Page(Sort),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Grouping {
    pub(super) property_id: Uuid,
    #[serde(default)]
    by: GroupBy,
    /// How many numbers go into one group.
    #[garde(inner(range(min = 0.000_001)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<f64>,
    #[serde(default)]
    direction: Direction,
    /// Only clients need these two. They know about the groups without a row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    hides_empty: bool,
    #[garde(length(max = 500))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden: Vec<serde_json::Value>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GroupBy {
    /// The same option, person, number or text. For dates it is the day.
    #[default]
    Value,
    /// What the options of a status stand for.
    StatusGroup,
    /// The first letter of a text.
    Letter,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Calculation {
    pub(super) property_id: Uuid,
    function: Function,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Function {
    Count,
    CountValues,
    CountUnique,
    CountEmpty,
    CountNotEmpty,
    PercentEmpty,
    PercentNotEmpty,
    Sum,
    Average,
    Median,
    Min,
    Max,
    Range,
    Earliest,
    Latest,
    /// How many days are between the first and the last one.
    DateRange,
    Checked,
    Unchecked,
    PercentChecked,
    CountPerGroup,
    PercentPerGroup,
}

/// What a calculation comes to. It is `null` where there is nothing to calculate with.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Calculated {
    #[serde(flatten)]
    calculation: Calculation,
    value: serde_json::Value,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowsFound<R = Row> {
    /// How many rows there are in all. Only known when something had to look at every row.
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    calculations: Vec<Calculated>,
    /// The rows are in these if somebody has asked for groups.
    #[serde(skip_serializing_if = "Option::is_none")]
    groups: Option<Vec<Group<R>>>,
    items: Vec<R>,
    next_cursor: Option<Offset>,
}

impl<R> RowsFound<R> {
    /// Every row, whichever group it is in.
    pub fn rows_mut(&mut self) -> Vec<&mut R> {
        let grouped = self.groups.iter_mut().flatten().flat_map(Group::rows_mut);
        self.items.iter_mut().chain(grouped).collect()
    }
}

/// Groups without a row are not among the answers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Group<R> {
    /// The option, the person, the first day, the number, the text, or `null` for rows without anything.
    key: Key,
    count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    calculations: Vec<Calculated>,
    #[serde(skip_serializing_if = "Option::is_none")]
    groups: Option<Vec<Group<R>>>,
    items: Vec<R>,
    next_cursor: Option<Offset>,
}

impl<R> Group<R> {
    fn rows_mut(&mut self) -> Vec<&mut R> {
        let inner = self.groups.iter_mut().flatten().flat_map(Self::rows_mut);
        self.items.iter_mut().chain(inner).collect()
    }
}

/// What a group is called. They are in the order in which groups stand, and the one without anything is always the last.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
enum Key {
    Flag(bool),
    Number(f64),
    Day(NaiveDate),
    Status(StatusGroup),
    Option(Choice),
    Text(String),
    Nothing(()),
}

/// An option with its place among the others.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
struct Choice {
    #[serde(skip)]
    place: usize,
    id: String,
}

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Flag(a), Self::Flag(b)) => a.cmp(b),
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Day(a), Self::Day(b)) => a.cmp(b),
            (Self::Status(a), Self::Status(b)) => a.cmp(b),
            (Self::Option(a), Self::Option(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::Nothing(()), Self::Nothing(())) => Ordering::Equal,
            (Self::Nothing(()), _) => Ordering::Greater,
            (_, Self::Nothing(())) => Ordering::Less,
            // One property only makes keys of one kind.
            _ => Ordering::Equal,
        }
    }
}

/// Everything that decides which rows an answer has.
pub(super) struct Plan {
    filter: RowFilter,
    sorts: Vec<RowSort>,
    text: String,
    /// The text only counts where visitors can read it. Without this, that is everywhere.
    readable: Option<HashSet<Uuid>>,
    groupings: Vec<Grouping>,
    group_keys: Option<Vec<serde_json::Value>>,
    calculations: Vec<Calculation>,
    limit: Option<u32>,
    /// Whether every row is wanted at once.
    is_whole: bool,
    place: u32,
    calendar: Calendar,
    /// Rows that the user may not see, because somebody else has the source.
    pub(super) hidden: HashSet<String>,
    /// Only looks at these, if there are any.
    among: Option<Vec<String>>,
}

impl Plan {
    /// Every row of a view, without groups.
    pub(super) fn of_everything(view: Option<&View>, source: &Source, calendar: Calendar) -> Result<Self> {
        Ok(Self {
            groupings: Vec::new(),
            calculations: Vec::new(),
            is_whole: true,
            ..Self::new(&RowQuery::default(), view, source, calendar)?
        })
    }

    /// Puts together what was asked for, what the user has chosen for themselves, and what the view says.
    fn new(query: &RowQuery, view: Option<&View>, source: &Source, calendar: Calendar) -> Result<Self> {
        let empty = ViewConfig::default();
        let config = view.map_or(&empty, |view| &*view.config);
        let own = view.and_then(|view| view.preference.as_deref());
        let held = |id| source.held(id);
        let mut filter = if let Some(filter) = &query.filter {
            let mut filter = filter.clone();
            if !filter.fit(&held) {
                return Err(AppError::MemoFilterInvalid);
            }
            filter
        } else {
            let own = own.and_then(|own| own.filter.as_ref());
            let mut filter = own.or(config.filter.as_ref()).cloned().unwrap_or_default();
            // A property may be gone since the user has chosen this.
            filter.fit(&held);
            filter
        };
        if let Some(mut also) = query.also.clone() {
            if !also.fit(&held) {
                return Err(AppError::MemoFilterInvalid);
            }
            filter = filter.and(also);
        }
        let sorts = query.sorts.as_ref().or_else(|| own.and_then(|own| own.sorts.as_ref()));
        let has_property = |grouping: &&Grouping| source.kind_of(grouping.property_id).is_some_and(PropertyType::makes_groups);
        let group = query.group.as_ref().or(config.group.as_ref()).filter(has_property);
        let subgroup = query.subgroup.as_ref().or(config.subgroup.as_ref()).filter(has_property);
        let calculations = query.calculations.clone().unwrap_or_else(|| {
            let height = config.chart.as_ref().and_then(|chart| chart.value);
            let known = config.calculations.iter().copied();
            known.chain(height.filter(|height| !config.calculations.contains(height))).collect()
        });
        Ok(Self {
            filter,
            sorts: sorts.unwrap_or(&config.sorts).clone(),
            text: query.text.clone().unwrap_or_default(),
            readable: None,
            // There is nothing to split any further without a first group.
            groupings: group
                .into_iter()
                .flat_map(|group| [Some(group), subgroup])
                .flatten()
                .cloned()
                .collect(),
            group_keys: query.group_keys.clone(),
            calculations: calculations
                .into_iter()
                .filter(|calculation| source.kind_of(calculation.property_id).is_some())
                .collect(),
            limit: query.limit,
            // Whoever wants no rows wants to know how many there are.
            is_whole: query.limit == Some(0),
            place: query.cursor.map_or(0, |Offset(place)| place),
            calendar,
            hidden: HashSet::new(),
            among: None,
        })
    }

    /// The same for somebody who only sees what a view shows. They may look for less than that, but not for what is hidden.
    pub(super) fn for_visitors(
        query: VisitorQuery,
        view: &View,
        source: &Source,
        visible: &HashSet<Uuid>,
        calendar: Calendar,
    ) -> Result<Self> {
        let own = RowQuery {
            group_keys: query.group_keys,
            text: query.text,
            limit: query.limit,
            cursor: query.cursor,
            ..RowQuery::default()
        };
        // What the owner has chosen for themselves is nobody else's business.
        let view = View {
            preference: None,
            ..view.clone()
        };
        let mut plan = Self::new(&own, Some(&view), source, calendar)?;
        if let Some(mut filter) = query.filter {
            let held = |id| source.held(id).filter(|_| visible.contains(&id));
            if !filter.fit(&held) || !filter.is_only_about_properties() {
                return Err(AppError::MemoFilterInvalid);
            }
            plan.filter = plan.filter.and(filter);
        }
        if let Some(sorts) = query.sorts {
            let is_visible = |sort: &RowSort| matches!(sort, RowSort::Property { property_id, .. } if visible.contains(property_id));
            if !sorts.iter().all(is_visible) {
                return Err(AppError::MemoFilterInvalid);
            }
            plan.sorts = sorts;
        }
        plan.calculations.retain(|calculation| visible.contains(&calculation.property_id));
        plan.readable = Some(visible.clone());
        Ok(plan)
    }

    /// Whether every row has to be looked at, and not only those of the answer.
    fn needs_all(&self) -> bool {
        self.is_whole || !self.groupings.is_empty() || !self.calculations.is_empty()
    }

    /// What it filters and sorts by, as far as that is not stored with the rows.
    fn made(&self, source: &Source) -> Vec<Uuid> {
        let sorts = self.sorts.iter().filter_map(|sort| {
            if let RowSort::Property { property_id, .. } = sort {
                Some(*property_id)
            } else {
                None
            }
        });
        let ids: HashSet<_> = sorts.chain(self.filter.property_ids()).collect();
        ids.into_iter()
            .filter(|id| source.held(*id).is_some_and(|held| held.is_made))
            .collect()
    }

    /// Finds the pages of the rows in their order.
    pub(super) async fn ids(
        &self,
        connection: &mut MySqlConnection,
        (user_id, space_id): (&str, &str),
        source: &Source,
        calculator: &mut Calculator,
    ) -> Result<Vec<String>> {
        let mut query = QueryBuilder::new("");
        let made = self.made(source);
        if !made.is_empty() {
            let ids = rows_of(connection, source).await?;
            let lines = calculator.table(connection, source, &made, &ids).await?;
            query
                .push("WITH made AS (SELECT * FROM JSON_TABLE(")
                .push_bind(Json(lines))
                .push(MADE);
        }
        query.push("SELECT page.id FROM memo_page AS page");
        if self.filter.0.needs_text() {
            query.push(" LEFT JOIN memo_search AS search ON search.page_id = page.id");
        }
        let sorts: Vec<_> = self
            .sorts
            .iter()
            .enumerate()
            .map(|(index, sort)| sort.prepare(index, source))
            .collect();
        for (joined, _) in &sorts {
            query.push(joined);
        }
        query
            .push(" WHERE page.space_id = ")
            .push_bind(space_id.to_owned())
            .push(" AND page.source_id = ")
            .push_bind(source.id.clone())
            .push(" AND page.trashed_at IS NULL AND page.archived_at IS NULL AND page.is_template = FALSE AND ");
        self.filter.0.push_to(&mut query, user_id, self.calendar);
        if !self.hidden.is_empty() {
            query
                .push(" AND page.id NOT IN (SELECT id FROM JSON_TABLE(")
                .push_bind(Json(&self.hidden))
                .push(", '$[*]' COLUMNS (id varchar(36) PATH '$')) AS hidden)");
        }
        if let Some(among) = &self.among {
            query
                .push(" AND page.id IN (SELECT id FROM JSON_TABLE(")
                .push_bind(Json(among.clone()))
                .push(", '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)");
        }
        let readable = self.readable.as_ref().map(|ids| {
            let ids = ids.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
            format!("value.property_id IN ({}) AND ", if ids.is_empty() { "''" } else { &ids })
        });
        let readable = readable.unwrap_or_default();
        for word in self.text.split_whitespace() {
            let pattern = like::containing(word);
            query
                .push(" AND (page.title LIKE ")
                .push_bind(pattern.clone())
                .push(
                    " OR EXISTS (SELECT 1 FROM memo_value AS value JOIN memo_property AS property \
                     ON property.id = value.property_id AND property.deleted_at IS NULL AND property.source_id = page.source_id \
                     LEFT JOIN memo_option AS chosen ON chosen.id = value.option_id \
                     WHERE value.page_id = page.id AND ",
                )
                .push(&readable)
                .push("(value.text LIKE ")
                .push_bind(pattern.clone())
                .push(" OR chosen.name LIKE ")
                .push_bind(pattern)
                .push(")))");
        }
        query.push(" ORDER BY ");
        for (sort, (_, key)) in self.sorts.iter().zip(&sorts) {
            match (sort, key) {
                (RowSort::Page(sort), _) => sort.push_to(&mut query),
                (RowSort::Property { direction, .. }, Some(key)) => {
                    // Rows without anything come last in both directions, because nobody looks for them.
                    query.push(key).push(" IS NULL, ").push(key);
                    query.push(match direction {
                        Direction::Asc => " ASC, ",
                        Direction::Desc => " DESC, ",
                    });
                }
                (RowSort::Property { .. }, None) => {}
            }
        }
        query.push("page.position, page.id");
        if !self.needs_all() {
            let limit = self.limit.unwrap_or(DEFAULT_LIMIT);
            query.push(" LIMIT ").push_bind(limit + 1).push(" OFFSET ").push_bind(self.place);
        }
        Ok(query.build_query_scalar().fetch_all(connection).await?)
    }
}

impl PropertyType {
    fn makes_groups(self) -> bool {
        !matches!(self, Self::Files | Self::Verification | Self::Button)
    }
}

impl RowSort {
    /// What has to be joined to the pages for this, and what the rows are compared by then. The query calls the page of a row `page`.
    fn prepare(&self, index: usize, source: &Source) -> (String, Option<String>) {
        let property = match self {
            Self::Property { property_id, .. } => source.property(*property_id).ok(),
            Self::Page(_) => None,
        };
        let Some(property) = property else {
            return (String::new(), None);
        };
        let own = |column: &str| (String::new(), Some(column.to_owned()));
        let table = if property.is_made { "made" } else { "memo_value" };
        let joined = format!(
            " LEFT JOIN {table} AS sort_{index} ON sort_{index}.page_id = page.id AND sort_{index}.property_id = '{}' AND sort_{index}.position = 0",
            property.id
        );
        // What the value names has a name or a place itself.
        let named = |table: &str, name: &str, key: &str| {
            let table = format!(" LEFT JOIN {table} AS named_{index} ON named_{index}.id = sort_{index}.{key}");
            (joined.clone() + &table, Some(format!("named_{index}.{name}")))
        };
        let of_value = |column: &str| (joined.clone(), Some(format!("sort_{index}.{column}")));
        match property.kind {
            PropertyType::Title => own("NULLIF(page.title, '')"),
            PropertyType::UniqueId => own("page.item_number"),
            PropertyType::CreatedTime => own("page.created_at"),
            PropertyType::EditedTime => own("page.updated_at"),
            PropertyType::CreatedBy => own("page.created_by"),
            PropertyType::EditedBy => own("page.updated_by"),
            PropertyType::Text | PropertyType::Url | PropertyType::Email | PropertyType::Phone | PropertyType::Place => of_value("text"),
            PropertyType::Number => of_value("number"),
            PropertyType::Checkbox => (joined.clone(), Some(format!("COALESCE(sort_{index}.number, 0)"))),
            PropertyType::Date | PropertyType::Verification => of_value("date_from"),
            PropertyType::Select | PropertyType::MultiSelect | PropertyType::Status => named("memo_option", "position", "option_id"),
            PropertyType::Person => named("user", "name", "target_user_id"),
            PropertyType::Files => named("memo_file", "name", "file_id"),
            PropertyType::Relation => named("memo_page", "title", "target_page_id"),
            // A query knows the first two as what they come to, and a button has nothing to sort by.
            PropertyType::Rollup | PropertyType::Formula | PropertyType::Button => (String::new(), None),
        }
    }
}

impl Grouping {
    /// The groups that a row belongs to. With several options it is in several of them.
    fn keys(&self, property: &Property, value: Option<&Value>, calendar: Calendar) -> Vec<Key> {
        let nothing = || vec![Key::Nothing(())];
        if property.kind == PropertyType::Checkbox {
            return vec![Key::Flag(matches!(value, Some(Value::Checkbox(true))))];
        }
        let Some(value) = value else { return nothing() };
        let option = |id: &Uuid| {
            let id = id.to_string();
            let place = property.options.iter().position(|option| option.id == id);
            match (self.by, place) {
                (GroupBy::StatusGroup, Some(place)) => property.options[place].group.map_or(Key::Nothing(()), Key::Status),
                (_, place) => Key::Option(Choice {
                    place: place.unwrap_or(usize::MAX),
                    id,
                }),
            }
        };
        let keys = match value {
            Value::Select(id) | Value::Status(id) => vec![option(id)],
            Value::MultiSelect(ids) => ids.iter().map(option).collect(),
            Value::Person(ids) => ids.iter().cloned().map(Key::Text).collect(),
            Value::Number(number) => {
                let size = self.size.filter(|size| *size > 0.0);
                vec![Key::Number(size.map_or(*number, |size| (number / size).floor() * size))]
            }
            Value::Date(date) => vec![Key::Day(self.first_day(date.from, calendar))],
            Value::Text(text) | Value::Url(text) | Value::Email(text) | Value::Phone(text) => {
                let text = if self.by == GroupBy::Letter {
                    text.chars().next().into_iter().flat_map(char::to_uppercase).collect()
                } else {
                    text.clone()
                };
                vec![if text.is_empty() { Key::Nothing(()) } else { Key::Text(text) }]
            }
            Value::Checkbox(is_checked) => vec![Key::Flag(*is_checked)],
            Value::Relation(ids) => ids.iter().map(|id| Key::Text(id.to_string())).collect(),
            Value::Rollup(made) | Value::Formula(made) => vec![Key::Text(made.write())],
            Value::Place(place) => vec![Key::Text(place.name.clone())],
            Value::Files(_) | Value::Verification(_) => Vec::new(),
        };
        if keys.is_empty() { nothing() } else { keys }
    }

    /// The day that stands for the period.
    fn first_day(&self, moment: Moment, calendar: Calendar) -> NaiveDate {
        let day = moment.day_in(calendar.zone);
        match self.by {
            GroupBy::Week => {
                let past = match calendar.week_starts_on {
                    WeekStart::Sunday => day.weekday().num_days_from_sunday(),
                    WeekStart::Monday => day.weekday().num_days_from_monday(),
                };
                day.checked_sub_days(chrono::Days::new(past.into())).unwrap_or(day)
            }
            GroupBy::Month => day.with_day(1).unwrap_or(day),
            GroupBy::Year => NaiveDate::from_ymd_opt(day.year(), 1, 1).unwrap_or(day),
            GroupBy::Value | GroupBy::StatusGroup | GroupBy::Letter => day,
        }
    }
}

/// How large a part is of everything, from 0 to 1.
fn share(part: usize, whole: usize) -> serde_json::Value {
    #[expect(clippy::cast_precision_loss, reason = "there are never so many rows")]
    if whole == 0 {
        serde_json::Value::Null
    } else {
        json!(part as f64 / whole as f64)
    }
}

impl Calculation {
    fn carry_out(self, property: &Property, rows: &[&String], facts: &HashMap<String, Values>, calendar: Calendar) -> Calculated {
        let values: Vec<_> = rows
            .iter()
            .map(|id| facts.get(*id).and_then(|values| values.get(&self.property_id)))
            .collect();
        Calculated {
            calculation: self,
            value: self.function.of(property, &values, calendar),
        }
    }
}

impl Function {
    /// Whether it tells something about each group of a status.
    pub(super) fn is_per_group(self) -> bool {
        matches!(self, Self::CountPerGroup | Self::PercentPerGroup)
    }

    pub(super) fn finds_dates(self) -> bool {
        matches!(self, Self::Earliest | Self::Latest)
    }

    pub(super) fn of(self, property: &Property, values: &[Option<&Value>], calendar: Calendar) -> serde_json::Value {
        let there = || values.iter().copied().flatten();
        let count = there().count();
        let empty = values.len() - count;
        let numbers = || {
            let numbers = there().filter_map(|value| if let Value::Number(number) = value { Some(*number) } else { None });
            let mut numbers: Vec<_> = numbers.collect();
            numbers.sort_by(f64::total_cmp);
            numbers
        };
        let checked = there().filter(|value| matches!(value, Value::Checkbox(true))).count();
        let groups = || {
            let mut groups = BTreeMap::<_, usize>::new();
            for value in there() {
                if let Value::Status(id) = value
                    && let Some(option) = property.options.iter().find(|option| option.id == id.to_string())
                    && let Some(group) = option.group
                {
                    *groups.entry(group).or_default() += 1;
                }
            }
            groups
        };
        match self {
            Self::Count => json!(values.len()),
            Self::CountValues => json!(there().map(Value::count).sum::<usize>()),
            Self::CountUnique => json!(there().flat_map(Value::parts).collect::<HashSet<_>>().len()),
            Self::CountEmpty => json!(empty),
            Self::CountNotEmpty => json!(count),
            Self::PercentEmpty => share(empty, values.len()),
            Self::PercentNotEmpty => share(count, values.len()),
            Self::Checked => json!(checked),
            Self::Unchecked => json!(values.len() - checked),
            Self::PercentChecked => share(checked, values.len()),
            Self::CountPerGroup => json!(groups()),
            Self::PercentPerGroup => json!(
                groups()
                    .into_iter()
                    .map(|(group, part)| (group, share(part, values.len())))
                    .collect::<BTreeMap<_, _>>()
            ),
            Self::Sum | Self::Average | Self::Median | Self::Min | Self::Max | Self::Range => self.of_numbers(&numbers()),
            Self::Earliest | Self::Latest | Self::DateRange => {
                let dates = there().filter_map(|value| if let Value::Date(date) = value { Some(date) } else { None });
                self.of_dates(&dates.collect::<Vec<_>>(), calendar)
            }
        }
    }

    /// Works on numbers that are in their order.
    fn of_numbers(self, numbers: &[f64]) -> serde_json::Value {
        let (Some(first), Some(last)) = (numbers.first(), numbers.last()) else {
            return serde_json::Value::Null;
        };
        #[expect(clippy::cast_precision_loss, reason = "there are never so many rows")]
        let count = numbers.len() as f64;
        json!(match self {
            Self::Sum => numbers.iter().sum(),
            Self::Average => numbers.iter().sum::<f64>() / count,
            Self::Median => {
                let middle = numbers.len() / 2;
                if numbers.len().is_multiple_of(2) {
                    f64::midpoint(numbers[middle - 1], numbers[middle])
                } else {
                    numbers[middle]
                }
            }
            Self::Min => *first,
            Self::Max => *last,
            _ => last - first,
        })
    }

    fn of_dates(self, dates: &[&DateValue], calendar: Calendar) -> serde_json::Value {
        let day = |moment: &Moment| moment.day_in(calendar.zone);
        let ends = || dates.iter().map(|date| date.to.unwrap_or(date.from));
        let (Some(first), Some(last)) = (
            dates.iter().map(|date| date.from).min_by_key(|moment| moment.stored()),
            ends().max_by_key(|moment| moment.stored()),
        ) else {
            return serde_json::Value::Null;
        };
        match self {
            Self::Earliest => json!(first),
            Self::Latest => json!(last),
            _ => json!((day(&last) - day(&first)).num_days()),
        }
    }
}

/// Splits rows into groups, and those into further ones.
struct Splitter<'a> {
    plan: &'a Plan,
    source: &'a Source,
    facts: &'a HashMap<String, Values>,
    /// How many rows still fit into the answer.
    room: usize,
}

/// A group before its rows have been read.
struct GroupOfIds {
    key: Key,
    ids: Vec<String>,
    calculations: Vec<Calculated>,
    groups: Option<Vec<GroupOfIds>>,
    count: usize,
}

impl Splitter<'_> {
    fn calculate(&self, rows: &[&String]) -> Vec<Calculated> {
        let calculate = |calculation: &Calculation| {
            let property = self.source.property(calculation.property_id).ok()?;
            Some(calculation.carry_out(property, rows, self.facts, self.plan.calendar))
        };
        self.plan.calculations.iter().filter_map(calculate).collect()
    }

    fn members<'r>(&self, rows: &[&'r String], grouping: &Grouping) -> Vec<(Key, Vec<&'r String>)> {
        let Ok(property) = self.source.property(grouping.property_id) else {
            return Vec::new();
        };
        let mut groups = BTreeMap::<Key, Vec<&String>>::new();
        for id in rows {
            let value = self.facts.get(*id).and_then(|values| values.get(&grouping.property_id));
            for key in grouping.keys(property, value, self.plan.calendar) {
                let members = groups.entry(key).or_default();
                // Two words can have the same first letter.
                if members.last() != Some(id) {
                    members.push(id);
                }
            }
        }
        let nothing = groups.remove(&Key::Nothing(())).map(|members| (Key::Nothing(()), members));
        let mut groups: Vec<_> = groups.into_iter().collect();
        if grouping.direction == Direction::Desc {
            groups.reverse();
        }
        groups.extend(nothing);
        groups
    }

    fn split(&mut self, rows: &[&String], groupings: &[Grouping]) -> Vec<GroupOfIds> {
        let Some((grouping, further)) = groupings.split_first() else {
            return Vec::new();
        };
        let limit = self.plan.limit.unwrap_or(DEFAULT_GROUP_LIMIT) as usize;
        let mut groups = Vec::new();
        for (key, members) in self.members(rows, grouping) {
            let calculations = self.calculate(&members);
            let (ids, inner) = if further.is_empty() {
                let shown = members.len().min(limit).min(self.room);
                self.room -= shown;
                (members.iter().take(shown).copied().cloned().collect(), None)
            } else {
                (Vec::new(), Some(self.split(&members, further)))
            };
            groups.push(GroupOfIds {
                key,
                ids,
                calculations,
                groups: inner,
                count: members.len(),
            });
        }
        groups
    }

    /// The rows of one group.
    fn only<'r>(&self, mut rows: Vec<&'r String>, keys: &[serde_json::Value]) -> Vec<&'r String> {
        for (grouping, wanted) in self.plan.groupings.iter().zip(keys) {
            let groups = self.members(&rows, grouping);
            let found = groups.into_iter().find(|(key, _)| json!(key) == *wanted);
            rows = found.map_or_default(|(_, members)| members);
        }
        rows
    }
}

impl GroupOfIds {
    fn ids(&self) -> Vec<&String> {
        let inner = self.groups.iter().flatten().flat_map(Self::ids);
        self.ids.iter().chain(inner).collect()
    }

    fn into_group<R: Clone>(self, rows: &HashMap<String, R>) -> Group<R> {
        let has_more = self.groups.is_none() && self.ids.len() < self.count;
        Group {
            next_cursor: has_more.then(|| Offset(u32::try_from(self.ids.len()).unwrap_or(MAX_OFFSET))),
            items: self.ids.iter().filter_map(|id| rows.get(id).cloned()).collect(),
            groups: self
                .groups
                .map(|groups| groups.into_iter().map(|group| group.into_group(rows)).collect()),
            key: self.key,
            count: self.count,
            calculations: self.calculations,
        }
    }
}

/// The names of the rows that an answer has, before they are read.
pub(super) struct IdsFound {
    count: Option<usize>,
    calculations: Vec<Calculated>,
    groups: Option<Vec<GroupOfIds>>,
    ids: Vec<String>,
    next_cursor: Option<Offset>,
}

impl IdsFound {
    pub(super) fn all(&self) -> Vec<String> {
        let grouped = self.groups.iter().flatten().flat_map(GroupOfIds::ids);
        let mut known = HashSet::new();
        self.ids.iter().chain(grouped).filter(|id| known.insert(*id)).cloned().collect()
    }

    pub(super) fn with_rows<R: Clone>(self, rows: &HashMap<String, R>) -> RowsFound<R> {
        RowsFound {
            count: self.count,
            calculations: self.calculations,
            groups: self
                .groups
                .map(|groups| groups.into_iter().map(|group| group.into_group(rows)).collect()),
            items: self.ids.iter().filter_map(|id| rows.get(id).cloned()).collect(),
            next_cursor: self.next_cursor,
        }
    }
}

/// Finds rows as a plan says. `names` are what people are called, if somebody may only know that of them.
pub(super) async fn find_rows(
    connection: &mut MySqlConnection,
    (user_id, space_id): (&str, &str),
    source: &Source,
    plan: &Plan,
    calculator: &mut Calculator,
    has_names: bool,
) -> Result<IdsFound> {
    let ids = plan.ids(connection, (user_id, space_id), source, calculator).await?;
    if !plan.needs_all() {
        let limit = plan.limit.unwrap_or(DEFAULT_LIMIT);
        let has_more = ids.len() > limit as usize && plan.place + limit <= MAX_OFFSET;
        return Ok(IdsFound {
            count: None,
            calculations: Vec::new(),
            groups: None,
            ids: ids.into_iter().take(limit as usize).collect(),
            next_cursor: has_more.then_some(Offset(plan.place + limit)),
        });
    }
    let grouped = plan.groupings.iter().map(|grouping| grouping.property_id);
    let calculated = plan.calculations.iter().map(|calculation| calculation.property_id);
    let wanted: HashSet<_> = grouped.chain(calculated).collect();
    let is_made = |id: &Uuid| source.held(*id).is_some_and(|held| held.is_made);
    let (made, stored): (Vec<_>, Vec<_>) = wanted.into_iter().partition(is_made);
    let mut facts = facts(connection, source, &stored.into_iter().collect()).await?;
    if !made.is_empty() {
        for (page_id, id, value) in calculator.plain(connection, &made, &ids).await? {
            facts.entry(page_id).or_default().insert(id, value);
        }
    }
    if has_names {
        name_people(connection, facts.values_mut()).await?;
    }
    let mut splitter = Splitter {
        plan,
        source,
        facts: &facts,
        room: MAX_GROUPED,
    };
    let mut rows: Vec<_> = ids.iter().collect();
    if let Some(keys) = &plan.group_keys {
        rows = splitter.only(rows, keys);
    }
    let mut found = IdsFound {
        count: Some(rows.len()),
        calculations: splitter.calculate(&rows),
        groups: None,
        ids: Vec::new(),
        next_cursor: None,
    };
    if plan.groupings.is_empty() || plan.group_keys.is_some() {
        let limit = plan.limit.unwrap_or(DEFAULT_LIMIT);
        let end = plan.place + limit;
        let shown = rows.iter().skip(plan.place as usize).take(limit as usize);
        found.ids = shown.copied().cloned().collect();
        found.next_cursor = (limit > 0 && rows.len() > end as usize && end <= MAX_OFFSET).then_some(Offset(end));
    } else {
        found.groups = Some(splitter.split(&rows, &plan.groupings));
    }
    Ok(found)
}

/// Puts the names of people where their ids are, which are only for those who have an account.
pub(super) async fn name_people(connection: &mut MySqlConnection, rows: impl Iterator<Item = &mut Values>) -> sqlx::Result<()> {
    let mut people = Vec::new();
    let mut made = Vec::new();
    for value in rows.flat_map(BTreeMap::values_mut) {
        match value {
            Value::Person(ids) => people.push(ids),
            Value::Verification(verification) => verification.by = None,
            Value::Rollup(value) | Value::Formula(value) => made.extend(value.people()),
            _ => {}
        }
    }
    let ids = people.iter().flat_map(|ids| ids.iter().cloned());
    let ids: HashSet<_> = ids.chain(made.iter().map(|id| (*id).clone())).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let names = sqlx::query!(
        "SELECT id, name FROM user WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
        Json(ids)
    );
    let names = names.fetch_all(connection).await?;
    let names: HashMap<_, _> = names.into_iter().map(|user| (user.id, user.name)).collect();
    for ids in &mut people {
        **ids = ids.iter().filter_map(|id| names.get(id).cloned()).collect();
    }
    for id in made {
        *id = names.get(id).cloned().unwrap_or_default();
    }
    Ok(())
}

impl Memo {
    /// Finds rows. A view of another source would only confuse whoever asks.
    pub async fn rows(&self, user_id: &str, source_id: Uuid, query: RowQuery) -> Result<RowsFound> {
        let space = self.home(user_id, source_id, Role::Viewer).await?;
        let hidden = self.rows_kept_from(user_id, &space, source_id, query.view_id).await?;
        let calendar = self.calendar(user_id, query.time_zone).await?;
        let mut connection = self.database.acquire().await?;
        let source = Source::find(&mut connection, &space.id, &source_id.to_string()).await?;
        let view = match query.view_id {
            Some(id) => Some(View::find(&mut connection, user_id, &space.id, &id.to_string()).await?),
            None => None,
        };
        if view.as_ref().is_some_and(|view| view.source_id.as_ref() != Some(&source.id)) {
            return Err(AppError::MemoViewNotFound);
        }
        let mut calculator = Calculator::new(&mut connection, &space.id, source.clone(), calendar, true).await?;
        let seen = calculator.seen(&source);
        let mut plan = Plan::new(&query, view.as_ref(), &seen, calendar)?;
        plan.hidden = hidden;
        let found = find_rows(&mut connection, (user_id, &space.id), &seen, &plan, &mut calculator, false).await?;
        drop(connection);
        let mut rows = self
            .rows_in_order(&space.id, &found.all(), &source, query.properties.as_deref(), &mut calculator)
            .await?;
        self.show_rows_to(user_id, &space, &mut rows).await?;
        Ok(found.with_rows(&rows.into_iter().map(|row| (row.page.id.clone(), row)).collect()))
    }

    /// Finds the rows of a source that fit all of some filters, as an automation sees them. With `among`, it only looks at those.
    pub(in crate::memo) async fn matching(
        &self,
        user_id: &str,
        source_id: Uuid,
        filters: &[RowFilter],
        view_id: Option<Uuid>,
        among: Option<&[String]>,
    ) -> Result<Vec<String>> {
        let space = self.home(user_id, source_id, Role::Viewer).await?;
        let hidden = self.rows_kept_from(user_id, &space, source_id, view_id).await?;
        let calendar = self.calendar(user_id, None).await?;
        let mut connection = self.database.acquire().await?;
        let source = Source::find(&mut connection, &space.id, &source_id.to_string()).await?;
        let mut view = match view_id {
            Some(id) => Some(View::find(&mut connection, user_id, &space.id, &id.to_string()).await?),
            None => None,
        };
        if let Some(view) = &mut view {
            // What somebody has chosen for themselves does not change what happens.
            view.preference = None;
        }
        let mut calculator = Calculator::new(&mut connection, &space.id, source.clone(), calendar, true).await?;
        let seen = calculator.seen(&source);
        let mut plan = Plan::new(&RowQuery::default(), view.as_ref(), &seen, calendar)?;
        for filter in filters {
            let mut filter = filter.clone();
            // Without one of its conditions it would fit more rows than anybody wants.
            if !filter.fit(&|id| seen.held(id)) {
                return Err(AppError::MemoFilterInvalid);
            }
            plan.filter = plan.filter.and(filter);
        }
        plan.is_whole = true;
        plan.hidden = hidden;
        plan.among = among.map(<[String]>::to_vec);
        plan.ids(&mut connection, (user_id, &space.id), &seen, &mut calculator).await
    }

    /// Finds the rows that somebody may not see who was let into a source, and makes sure that they may see the view.
    pub(super) async fn rows_kept_from(
        &self,
        user_id: &str,
        space: &Space,
        source_id: Uuid,
        view_id: Option<Uuid>,
    ) -> Result<HashSet<String>> {
        if space.user_id == user_id {
            return Ok(HashSet::new());
        }
        if let Some(view_id) = view_id
            && self.home(user_id, view_id, Role::Viewer).await?.id != space.id
        {
            return Err(AppError::MemoViewNotFound);
        }
        let mut connection = self.database.acquire().await?;
        Ok(hidden_rows(&mut connection, user_id, &source_id.to_string()).await?)
    }

    async fn rows_in_order(
        &self,
        space_id: &str,
        ids: &[String],
        source: &Source,
        properties: Option<&[Uuid]>,
        calculator: &mut Calculator,
    ) -> Result<Vec<Row>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let pages: Vec<Page> = self.pages_in_order(space_id, ids).await?;
        let mut connection = self.database.acquire().await?;
        let is_wanted = |id: Uuid| properties.is_none_or(|wanted| wanted.contains(&id));
        let mut values = if properties == Some(&[]) {
            HashMap::new()
        } else {
            let mut values = values_of(&mut connection, &ids.iter().map(|id| &**id).collect::<Vec<_>>()).await?;
            for values in values.values_mut() {
                values.retain(|id, _| is_wanted(*id));
            }
            values
        };
        calculator.add_to(&mut connection, source, &mut values, ids, is_wanted).await?;
        let rows = pages.into_iter().filter(|page| page.source_id.as_ref() == Some(&source.id));
        let rows = rows.map(|page| Row {
            values: values.remove(&page.id).unwrap_or_default(),
            page,
        });
        Ok(rows.collect())
    }
}

/// Every row of a source that a view can show. There is a limit, because all of them are looked at.
async fn rows_of(connection: &mut MySqlConnection, source: &Source) -> Result<Vec<String>> {
    let ids = sqlx::query_scalar!(
        "SELECT id FROM memo_page WHERE source_id = ? AND trashed_at IS NULL AND archived_at IS NULL AND is_template = FALSE LIMIT ?",
        source.id,
        MAX_CALCULATED_ROWS as u64 + 1
    );
    let ids = ids.fetch_all(connection).await?;
    if ids.len() > MAX_CALCULATED_ROWS {
        return Err(AppError::MemoLimitReached);
    }
    Ok(ids)
}

/// What all rows of a source have in some properties, with those that the pages know themselves.
async fn facts(connection: &mut MySqlConnection, source: &Source, property_ids: &HashSet<Uuid>) -> Result<HashMap<String, Values>> {
    let mut facts = values_in(connection, source, property_ids).await?;
    let own = property_ids.iter().filter_map(|id| Some((*id, source.kind_of(*id)?)));
    let own: Vec<_> = own.filter(|(_, kind)| !kind.is_written()).collect();
    if own.is_empty() {
        return Ok(facts);
    }
    let pages = sqlx::query!(
        "SELECT id, title, item_number, created_at, created_by, updated_at, updated_by FROM memo_page WHERE source_id = ? AND trashed_at IS NULL",
        source.id
    );
    let at = |time| {
        Value::Date(DateValue {
            from: Moment::Time(time),
            to: None,
            time_zone: None,
            reminder: None,
        })
    };
    for page in pages.fetch_all(connection).await? {
        let facts = facts.entry(page.id).or_default();
        for (id, kind) in &own {
            let value = match kind {
                PropertyType::Title => (!page.title.is_empty()).then(|| Value::Text(page.title.clone())),
                PropertyType::UniqueId => page.item_number.map(|number| Value::Number(number.into())),
                PropertyType::CreatedTime => Some(at(page.created_at)),
                PropertyType::EditedTime => Some(at(page.updated_at)),
                PropertyType::CreatedBy => page.created_by.clone().map(|id| Value::Person(vec![id])),
                PropertyType::EditedBy => page.updated_by.clone().map(|id| Value::Person(vec![id])),
                _ => None,
            };
            facts.extend(value.map(|value| (*id, value)));
        }
    }
    Ok(facts)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value as Json, json};

    use super::*;
    use crate::{
        memo::{NewProperty, NewWrittenPage, StructureChange, settings::WeekStart},
        testing::TestServer,
    };

    const EXAMPLES: &str = include_str!("../../../contract/memo/row-filters.json");

    /// The application works out the same without the hub, and its tests read the same file.
    #[tokio::test]
    async fn finds_the_rows_that_the_application_finds() {
        let server = TestServer::start("memo_row_filters").await;
        let memo = &server.state.memo;
        let user_id = sqlx::query_scalar!("SELECT id FROM user LIMIT 1")
            .fetch_one(&server.database)
            .await
            .unwrap();
        let create = async |page: Json| {
            let page: NewWrittenPage = serde_json::from_value(page).unwrap();
            memo.create(&user_id, page).await.unwrap().id
        };
        let database = create(json!({ "kind": "database", "title": "할 일" })).await;
        let database = memo.database(&user_id, database.parse().unwrap()).await.unwrap();
        let source = &database.sources[0];
        let source_id: Uuid = source.id.parse().unwrap();
        // Every source comes with its title.
        let examples: Json = serde_json::from_str(EXAMPLES).unwrap();
        let examples = EXAMPLES
            .replace(examples["properties"][0]["id"].as_str().unwrap(), &source.properties[0].id)
            .replace(examples["me"].as_str().unwrap(), &user_id);
        let mut examples: Json = serde_json::from_str(&examples).unwrap();
        let of_status = examples["properties"][1]["id"].as_str().unwrap().to_owned();
        for (index, property) in examples["properties"].as_array_mut().unwrap().iter_mut().enumerate().skip(1) {
            property["name"] = json!(format!("속성 {index}"));
            let property: NewProperty = serde_json::from_value(property.take()).unwrap();
            let change = StructureChange::AddProperty(source_id, property);
            memo.restructure(&user_id, change).await.unwrap();
        }
        for row in examples["rows"].as_array().unwrap() {
            let (id, title, mut values) = (&row["id"], &row["title"], row["values"].clone());
            // A row that says nothing about its status gets the first one.
            values.as_object_mut().unwrap().entry(&of_status).or_insert(Json::Null);
            create(json!({ "id": id, "sourceId": source_id, "title": title, "values": values })).await;
        }

        let mut calendar = memo.calendar(&user_id, None).await.unwrap();
        calendar.now = format!("{}T03:00:00Z", examples["today"].as_str().unwrap()).parse().unwrap();
        calendar.week_starts_on = serde_json::from_value::<WeekStart>(examples["weekStartsOn"].clone()).unwrap();
        let space = memo.space(&user_id).await.unwrap();
        let mut connection = server.database.acquire().await.unwrap();
        let source = Source::find(&mut connection, &space.id, &source.id).await.unwrap();
        let mut calculator = Calculator::new(&mut connection, &space.id, source.clone(), calendar, true)
            .await
            .unwrap();
        for case in examples["cases"].as_array().unwrap() {
            let query: RowQuery = serde_json::from_value(json!({ "filter": case["filter"] })).unwrap();
            let plan = Plan::new(&query, None, &source, calendar).unwrap();
            let ids = plan
                .ids(&mut connection, (&user_id, &space.id), &source, &mut calculator)
                .await
                .unwrap();
            let rows = examples["rows"].as_array().unwrap().iter();
            let found = rows.filter(|row| ids.iter().any(|id| row["id"] == **id));
            let names: String = found.map(|row| row["name"].as_str().unwrap()).collect();
            assert_eq!(names, case["rows"], "{}", case["filter"]);
        }
        drop(connection);
        server.stop().await;
    }
}
