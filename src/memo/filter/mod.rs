//! Conditions for pages. Smart folders and views keep them, and requests bring their own.

mod property;

use chrono::{DateTime, Datelike, Days, Months, NaiveDate, NaiveTime, TimeDelta, Utc, Weekday};
use chrono_tz::Tz;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySql, QueryBuilder};
use uuid::Uuid;

use super::{
    MAX_DEPTH,
    file::FileKind,
    settings::{TimeZone, WeekStart},
    source::Held,
};
use crate::{
    extract::Reason,
    like,
    sql::push_list,
    time::{Timestamp, moment_at},
};

use property::PropertyRule;

const MAX_NESTING: usize = 3;
const MAX_CONDITIONS: usize = 100;
const MAX_VALUES: usize = 100;
const MAX_TEXT_CHARS: usize = 200;
/// Longer periods reach beyond what a calendar knows.
const MAX_SPAN: u32 = 10_000;

/// Finds the pages of which all or any of some conditions are true. Without a condition, it finds every page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Filter {
    #[serde(rename = "match", default)]
    pub mode: Match,
    pub conditions: Vec<Rule>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Match {
    #[default]
    All,
    Any,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Rule {
    Group(Filter),
    /// Only rows of a database can have these, so only their views do.
    Property(PropertyRule),
    Condition(Condition),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "camelCase")]
pub enum Condition {
    Tag(SetTest<String>),
    /// The kinds of files on the page.
    Attachment(SetTest<FileKind>),
    /// The folder or page that it is in, however deep.
    Folder(SetTest<Uuid>),
    /// The pages that it has links to.
    LinksTo(SetTest<Uuid>),
    CreatedAt(DateTest),
    EditedAt(DateTest),
    Title(TextTest),
    /// Everything that is written on the page, with its title and what devices have read in its files.
    Text(TextTest),
    Checklist(ChecklistTest),
    QuickNote(FlagTest),
    Pinned(FlagTest),
    Favorite(FlagTest),
    ReadOnly(FlagTest),
}

/// A test for something that a page can have several of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operator", content = "value", rename_all = "snake_case")]
pub enum SetTest<T> {
    AnyOf(Vec<T>),
    AllOf(Vec<T>),
    NoneOf(Vec<T>),
    Empty,
    NotEmpty,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operator", content = "value", rename_all = "snake_case")]
pub enum TextTest {
    Is(String),
    IsNot(String),
    Contains(String),
    NotContains(String),
    StartsWith(String),
    EndsWith(String),
    Empty,
    NotEmpty,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operator", content = "value", rename_all = "snake_case")]
pub enum FlagTest {
    Is(bool),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operator", content = "value", rename_all = "snake_case")]
pub enum ChecklistTest {
    Is(Checklist),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checklist {
    /// Has an item, whether it is done or not.
    Any,
    /// Has an item that is not done.
    Unchecked,
    /// Has items, and all of them are done.
    Checked,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operator", content = "value", rename_all = "snake_case")]
pub enum DateTest {
    Is(Moment),
    Before(Moment),
    After(Moment),
    OnOrBefore(Moment),
    OnOrAfter(Moment),
    Between([Moment; 2]),
    Within(Span),
}

/// A day where the user is, or an exact time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Moment {
    Day(NaiveDate),
    Time(DateTime<Utc>),
}

/// A period around today, which is always a part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Span {
    Last { last: u32, unit: Unit },
    Next { next: u32, unit: Unit },
    This { this: Unit },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Day,
    Week,
    Month,
    Year,
}

/// What a date means depends on where and when somebody asks.
#[derive(Clone, Copy, Debug)]
pub struct Calendar {
    pub zone: Tz,
    pub week_starts_on: WeekStart,
    pub now: DateTime<Utc>,
    /// Whether it is asked about days without a time, which the database keeps as if every day began at midnight in UTC.
    has_only_days: bool,
}

/// From a time up to another one, which is not a part of it.
type Period = (Option<DateTime<Utc>>, Option<DateTime<Utc>>);

impl Calendar {
    pub fn new(TimeZone(zone): TimeZone, week_starts_on: WeekStart) -> Self {
        Self {
            zone,
            week_starts_on,
            now: Utc::now(),
            has_only_days: false,
        }
    }

    /// The same for days without a time.
    fn of_days(self) -> Self {
        Self {
            has_only_days: true,
            ..self
        }
    }

    pub fn today(self) -> NaiveDate {
        self.now.with_timezone(&self.zone).date_naive()
    }

    /// When a day begins.
    fn start_of(self, day: NaiveDate) -> Option<DateTime<Utc>> {
        let midnight = day.and_time(NaiveTime::MIN);
        if self.has_only_days {
            return Some(midnight.and_utc());
        }
        moment_at(midnight, self.zone)
    }

    fn period_of(self, moment: Moment) -> Period {
        match moment {
            Moment::Day(day) => (self.start_of(day), day.succ_opt().and_then(|next| self.start_of(next))),
            Moment::Time(time) if self.has_only_days => self.period_of(Moment::Day(time.with_timezone(&self.zone).date_naive())),
            Moment::Time(time) => (Some(time), Some(time + TimeDelta::milliseconds(1))),
        }
    }

    fn days_of(self, span: Span) -> (Option<NaiveDate>, Option<NaiveDate>) {
        let today = self.today();
        let tomorrow = today.succ_opt();
        match span {
            Span::Last { last, unit } => (tomorrow.and_then(|day| unit.before(day, last)), tomorrow),
            Span::Next { next, unit } => (Some(today), unit.after(today, next)),
            Span::This { this } => {
                let start = match this {
                    Unit::Day => Some(today),
                    Unit::Week => {
                        let first = match self.week_starts_on {
                            WeekStart::Sunday => Weekday::Sun,
                            WeekStart::Monday => Weekday::Mon,
                        };
                        today.checked_sub_days(Days::new(today.weekday().days_since(first).into()))
                    }
                    Unit::Month => today.with_day(1),
                    Unit::Year => NaiveDate::from_ymd_opt(today.year(), 1, 1),
                };
                (start, start.and_then(|start| this.after(start, 1)))
            }
        }
    }
}

impl Unit {
    fn after(self, day: NaiveDate, count: u32) -> Option<NaiveDate> {
        match self {
            Self::Day => day.checked_add_days(Days::new(count.into())),
            Self::Week => day.checked_add_days(Days::new(u64::from(count) * 7)),
            Self::Month => day.checked_add_months(Months::new(count)),
            Self::Year => day.checked_add_months(Months::new(count * 12)),
        }
    }

    fn before(self, day: NaiveDate, count: u32) -> Option<NaiveDate> {
        match self {
            Self::Day => day.checked_sub_days(Days::new(count.into())),
            Self::Week => day.checked_sub_days(Days::new(u64::from(count) * 7)),
            Self::Month => day.checked_sub_months(Months::new(count)),
            Self::Year => day.checked_sub_months(Months::new(count * 12)),
        }
    }
}

impl DateTest {
    fn is_short(&self) -> bool {
        match self {
            Self::Within(Span::Last { last: count, .. } | Span::Next { next: count, .. }) => (1..=MAX_SPAN).contains(count),
            _ => true,
        }
    }

    /// The time in which the test is true.
    fn period(&self, calendar: Calendar) -> Period {
        match *self {
            Self::Is(moment) => calendar.period_of(moment),
            Self::Before(moment) => (None, calendar.period_of(moment).0),
            Self::After(moment) => (calendar.period_of(moment).1, None),
            Self::OnOrBefore(moment) => (None, calendar.period_of(moment).1),
            Self::OnOrAfter(moment) => (calendar.period_of(moment).0, None),
            Self::Between([from, to]) => (calendar.period_of(from).0, calendar.period_of(to).1),
            Self::Within(span) => {
                let (from, to) = calendar.days_of(span);
                (
                    from.and_then(|day| calendar.start_of(day)),
                    to.and_then(|day| calendar.start_of(day)),
                )
            }
        }
    }
}

impl Validate for Filter {
    type Context = ();

    fn validate_into(&self, (): &(), parent: &mut dyn FnMut() -> garde::Path, report: &mut garde::Report) {
        if let Err(error) = self.check(1, &mut 0, false) {
            report.append(parent(), error);
        }
    }
}

impl Filter {
    fn check(&self, nesting: usize, conditions: &mut usize, is_for_rows: bool) -> garde::Result {
        if nesting > MAX_NESTING {
            return Err(Reason::TooLong.with_limit(MAX_NESTING));
        }
        for rule in &self.conditions {
            match rule {
                Rule::Group(filter) => filter.check(nesting + 1, conditions, is_for_rows)?,
                Rule::Property(_) if is_for_rows => *conditions += 1,
                Rule::Property(_) => return Err(Reason::InvalidValue.into()),
                Rule::Condition(condition) => {
                    *conditions += 1;
                    condition.check()?;
                }
            }
        }
        if *conditions > MAX_CONDITIONS {
            return Err(Reason::TooLong.with_limit(MAX_CONDITIONS));
        }
        Ok(())
    }

    /// Lets something happen with every condition. Those for which it returns `false` are taken away, and so are groups that have none
    /// left. Returns `false` if nothing is left at all.
    pub fn retain(&mut self, keep: &mut impl FnMut(&mut Condition) -> bool) -> bool {
        self.conditions.retain_mut(|rule| match rule {
            Rule::Group(filter) => filter.retain(keep),
            Rule::Property(_) => true,
            Rule::Condition(condition) => keep(condition),
        });
        !self.conditions.is_empty()
    }

    fn fit(&mut self, kind_of: &impl Fn(Uuid) -> Option<Held>, is_fine: &mut bool) {
        self.conditions.retain_mut(|rule| match rule {
            Rule::Group(filter) => {
                let had_any = !filter.conditions.is_empty();
                filter.fit(kind_of, is_fine);
                // An empty group is true for every row, which nobody has asked for.
                !(had_any && filter.conditions.is_empty())
            }
            Rule::Property(rule) => {
                let fits = kind_of(rule.property_id).is_some_and(|held| rule.fit(held));
                *is_fine &= fits;
                fits
            }
            Rule::Condition(_) => true,
        });
    }

    /// Whether it reads what is written on the pages, for which the query needs `memo_search`.
    pub fn needs_text(&self) -> bool {
        self.conditions.iter().any(|rule| match rule {
            Rule::Group(filter) => filter.needs_text(),
            Rule::Condition(Condition::Text(_)) => true,
            _ => false,
        })
    }

    /// Adds what is true for the pages that it finds. The query calls the page `page`, and its row in `memo_search` `search`.
    pub fn push_to(&self, query: &mut QueryBuilder<MySql>, user_id: &str, calendar: Calendar) {
        let separator = match self.mode {
            Match::All => " AND ",
            Match::Any => " OR ",
        };
        query.push("(");
        if self.conditions.is_empty() {
            query.push("TRUE");
        }
        for (index, rule) in self.conditions.iter().enumerate() {
            if index > 0 {
                query.push(separator);
            }
            match rule {
                Rule::Group(filter) => filter.push_to(query, user_id, calendar),
                Rule::Property(rule) => rule.push_to(query, user_id, calendar),
                Rule::Condition(condition) => condition.push_to(query, user_id, calendar),
            }
        }
        query.push(")");
    }
}

impl Condition {
    fn check(&self) -> garde::Result {
        let is_fine = match self {
            Self::Tag(test) => test.is_short(),
            Self::Attachment(test) => test.is_short(),
            Self::Folder(test) | Self::LinksTo(test) => test.is_short(),
            Self::Title(test) | Self::Text(test) => test.is_short(),
            Self::CreatedAt(test) | Self::EditedAt(test) => test.is_short(),
            _ => true,
        };
        if is_fine { Ok(()) } else { Err(Reason::InvalidValue.into()) }
    }

    fn push_to(&self, query: &mut QueryBuilder<MySql>, user_id: &str, calendar: Calendar) {
        match self {
            Self::Tag(test) => test.push_to(
                query,
                "FROM memo_page_tag AS used JOIN memo_tag AS tag ON tag.id = used.tag_id WHERE used.page_id = page.id",
                "tag.name",
                Clone::clone,
            ),
            Self::Attachment(test) => test.push_to(
                query,
                "FROM memo_file_page AS used JOIN memo_file AS file ON file.id = used.file_id AND file.space_id = page.space_id
                 WHERE used.page_id = page.id",
                "file.kind",
                |kind| *kind,
            ),
            Self::Folder(test) => test.push_to(query, &way_up(), "way.id", ToString::to_string),
            Self::LinksTo(test) => test.push_to(
                query,
                "FROM memo_link AS link WHERE link.page_id = page.id",
                "link.target_page_id",
                ToString::to_string,
            ),
            Self::CreatedAt(test) => push_period(query, "page.created_at", test.period(calendar)),
            Self::EditedAt(test) => push_period(query, "page.updated_at", test.period(calendar)),
            Self::Title(test) => test.push_to(query, "page.title"),
            Self::Text(test) => test.push_to(query, WRITTEN),
            Self::Checklist(ChecklistTest::Is(checklist)) => {
                const ITEMS: &str = "EXISTS (SELECT 1 FROM memo_block AS block WHERE block.page_id = page.id AND block.is_checked";
                match checklist {
                    Checklist::Any => query.push(ITEMS).push(" IS NOT NULL)"),
                    Checklist::Unchecked => query.push(ITEMS).push(" = FALSE)"),
                    Checklist::Checked => query.push("(").push(ITEMS).push(" = TRUE) AND NOT ").push(ITEMS).push(" = FALSE))"),
                };
            }
            Self::QuickNote(FlagTest::Is(is_true)) => {
                query
                    .push("(EXISTS (SELECT 1 FROM memo_page AS folder WHERE folder.id = page.parent_id AND folder.system_name = 'quick_notes') = ")
                    .push_bind(*is_true)
                    .push(")");
            }
            Self::Pinned(FlagTest::Is(is_true)) => {
                query.push("(page.is_pinned = ").push_bind(*is_true).push(")");
            }
            Self::ReadOnly(FlagTest::Is(is_true)) => {
                query.push("(page.is_read_only = ").push_bind(*is_true).push(")");
            }
            Self::Favorite(FlagTest::Is(is_true)) => {
                query
                    .push("(EXISTS (SELECT 1 FROM memo_page_state AS state WHERE state.page_id = page.id AND state.favorite_position IS NOT NULL AND state.user_id = ")
                    .push_bind(user_id.to_owned())
                    .push(") = ")
                    .push_bind(*is_true)
                    .push(")");
            }
        }
    }
}

/// The same for rows of a database, which have properties as well.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RowFilter(pub Filter);

impl Validate for RowFilter {
    type Context = ();

    fn validate_into(&self, (): &(), parent: &mut dyn FnMut() -> garde::Path, report: &mut garde::Report) {
        if let Err(error) = self.0.check(1, &mut 0, true) {
            report.append(parent(), error);
        }
    }
}

impl RowFilter {
    /// Whether nothing is asked about the page itself.
    pub fn is_only_about_properties(&self) -> bool {
        fn is_only(filter: &Filter) -> bool {
            filter.conditions.iter().all(|rule| match rule {
                Rule::Group(filter) => is_only(filter),
                Rule::Property(_) => true,
                Rule::Condition(_) => false,
            })
        }
        is_only(&self.0)
    }

    /// The properties that it asks about.
    pub fn property_ids(&self) -> Vec<Uuid> {
        fn collect(filter: &Filter, ids: &mut Vec<Uuid>) {
            for rule in &filter.conditions {
                match rule {
                    Rule::Group(filter) => collect(filter, ids),
                    Rule::Property(rule) => ids.push(rule.property_id),
                    Rule::Condition(_) => {}
                }
            }
        }
        let mut ids = Vec::new();
        collect(&self.0, &mut ids);
        ids
    }

    /// Finds the rows for which another one is true as well.
    pub fn and(self, other: Self) -> Self {
        Self(Filter {
            mode: Match::All,
            conditions: vec![Rule::Group(self.0), Rule::Group(other.0)],
        })
    }

    /// Reads the conditions for properties as their types want it. Returns whether all of them fit. Those that do not are taken away.
    pub fn fit(&mut self, kind_of: &impl Fn(Uuid) -> Option<Held>) -> bool {
        let mut is_fine = true;
        self.0.fit(kind_of, &mut is_fine);
        is_fine
    }
}

/// Everything that a page says, as one text.
const WRITTEN: &str = "CONCAT_WS('\\n', page.title, search.body, search.file_text)";

/// The pages above a page.
fn way_up() -> String {
    format!(
        "FROM (
            WITH RECURSIVE way (id, parent_id, depth) AS (
                SELECT id, parent_id, 1 FROM memo_page WHERE id = page.parent_id
                UNION ALL
                SELECT parent.id, parent.parent_id, way.depth + 1 FROM memo_page AS parent JOIN way ON parent.id = way.parent_id
                WHERE way.depth <= {MAX_DEPTH}
            )
            SELECT id FROM way
         ) AS way WHERE TRUE"
    )
}

fn push_period(query: &mut QueryBuilder<MySql>, column: &str, (from, to): Period) {
    query.push("(TRUE");
    if let Some(from) = from {
        query.push(" AND ").push(column).push(" >= ").push_bind(Timestamp::from(from));
    }
    if let Some(to) = to {
        query.push(" AND ").push(column).push(" < ").push_bind(Timestamp::from(to));
    }
    query.push(")");
}

impl<T> SetTest<T> {
    fn is_short(&self) -> bool {
        match self {
            Self::AnyOf(values) | Self::AllOf(values) | Self::NoneOf(values) => (1..=MAX_VALUES).contains(&values.len()),
            Self::Empty | Self::NotEmpty => true,
        }
    }

    /// `rows` finds everything of this kind that the page has, and `column` is what the values are compared with.
    fn push_to<V>(&self, query: &mut QueryBuilder<MySql>, rows: &str, column: &str, bind: impl Fn(&T) -> V)
    where
        V: for<'q> sqlx::Encode<'q, MySql> + sqlx::Type<MySql> + Send + 'static,
    {
        let any_of = |query: &mut QueryBuilder<MySql>, values: &[T]| {
            query.push("EXISTS (SELECT 1 ").push(rows).push(" AND ").push(column).push(" IN ");
            push_list(query, values.iter().map(&bind));
            query.push(")");
        };
        match self {
            Self::AnyOf(values) => any_of(query, values),
            Self::NoneOf(values) => {
                query.push("NOT ");
                any_of(query, values);
            }
            Self::AllOf(values) => {
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        query.push(" AND ");
                    }
                    any_of(query, std::slice::from_ref(value));
                }
            }
            Self::Empty => {
                query.push("NOT EXISTS (SELECT 1 ").push(rows).push(")");
            }
            Self::NotEmpty => {
                query.push("EXISTS (SELECT 1 ").push(rows).push(")");
            }
        }
    }
}

impl TextTest {
    fn is_short(&self) -> bool {
        match self {
            Self::Is(text)
            | Self::IsNot(text)
            | Self::Contains(text)
            | Self::NotContains(text)
            | Self::StartsWith(text)
            | Self::EndsWith(text) => (1..=MAX_TEXT_CHARS).contains(&text.chars().count()),
            Self::Empty | Self::NotEmpty => true,
        }
    }

    fn push_to(&self, query: &mut QueryBuilder<MySql>, column: &str) {
        let (operator, value) = match self {
            Self::Is(text) => (" = ", text.clone()),
            Self::IsNot(text) => (" <> ", text.clone()),
            Self::Contains(text) => (" LIKE ", like::containing(text)),
            Self::NotContains(text) => (" NOT LIKE ", like::containing(text)),
            Self::StartsWith(text) => (" LIKE ", like::containing(text)[1..].to_owned()),
            Self::EndsWith(text) => {
                let mut pattern = like::containing(text);
                pattern.pop();
                (" LIKE ", pattern)
            }
            Self::Empty => (" = ", String::new()),
            Self::NotEmpty => (" <> ", String::new()),
        };
        query.push("(").push(column).push(operator).push_bind(value).push(")");
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Midnight has passed in Seoul, but not in UTC.
    fn calendar(week_starts_on: WeekStart) -> Calendar {
        Calendar {
            zone: Tz::Asia__Seoul,
            week_starts_on,
            now: "2026-12-29T20:00:00Z".parse().unwrap(),
            has_only_days: false,
        }
    }

    #[test]
    fn reads_what_the_contract_shows() {
        let written = json!({
            "match": "all",
            "conditions": [
                { "field": "tag", "operator": "any_of", "value": ["여행", "계획"] },
                { "field": "editedAt", "operator": "within", "value": { "last": 7, "unit": "day" } },
                { "field": "createdAt", "operator": "between", "value": ["2026-12-01", "2026-12-24T09:00:00Z"] },
                { "match": "any", "conditions": [
                    { "field": "checklist", "operator": "is", "value": "unchecked" },
                    { "field": "attachment", "operator": "any_of", "value": ["pdf", "scan"] },
                    { "field": "tag", "operator": "empty" }
                ] }
            ]
        });
        let filter: Filter = serde_json::from_value(written.clone()).unwrap();
        assert!(filter.validate().is_ok());
        assert_eq!(json!(filter), written);
        for invalid in [
            json!({ "field": "nothing", "operator": "is", "value": true }),
            json!({ "field": "tag", "operator": "contains", "value": "여행" }),
            json!({ "field": "createdAt", "operator": "is", "value": "yesterday" }),
        ] {
            assert!(
                serde_json::from_value::<Filter>(json!({ "conditions": [invalid] })).is_err(),
                "{invalid}"
            );
        }
    }

    /// The application works out the same without the hub, and its tests read the same file.
    #[test]
    fn finds_the_days_that_the_application_finds() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Example {
            today: NaiveDate,
            week_starts_on: WeekStart,
            #[serde(flatten)]
            test: DateTest,
            from: Option<NaiveDate>,
            to: Option<NaiveDate>,
        }

        let examples: Vec<Example> = serde_json::from_str(include_str!("../../../contract/memo/periods.json")).unwrap();
        for example in examples {
            let calendar = Calendar {
                zone: Tz::UTC,
                now: example.today.and_time(NaiveTime::MIN).and_utc(),
                ..calendar(example.week_starts_on)
            };
            let (from, to) = example.test.period(calendar.of_days());
            let days = (from.map(|from| from.date_naive()), to.map(|to| to.date_naive()));
            assert_eq!(days, (example.from, example.to), "{} {:?}", example.today, example.test);
        }
    }

    #[test]
    fn has_limits() {
        let nest = |filter: Filter| Filter {
            conditions: vec![Rule::Group(filter)],
            ..Filter::default()
        };
        let three = nest(nest(Filter::default()));
        assert!(three.validate().is_ok());
        assert!(nest(three).validate().is_err());
        for condition in [
            Condition::Tag(SetTest::AnyOf(Vec::new())),
            Condition::Text(TextTest::Contains(String::new())),
            Condition::EditedAt(DateTest::Within(Span::Last { last: 0, unit: Unit::Day })),
        ] {
            let filter = Filter {
                conditions: vec![Rule::Condition(condition)],
                ..Filter::default()
            };
            assert!(filter.validate().is_err(), "{filter:?}");
        }
    }

    #[test]
    fn knows_when_days_begin() {
        let day = |text: &str| Moment::Day(text.parse().unwrap());
        let time = |text: &str| Some(text.parse::<DateTime<Utc>>().unwrap());
        let sunday = calendar(WeekStart::Sunday);
        let within = |calendar: Calendar, span: serde_json::Value| DateTest::Within(serde_json::from_value(span).unwrap()).period(calendar);
        assert_eq!(
            DateTest::Is(day("2026-12-24")).period(sunday),
            (time("2026-12-23T15:00:00Z"), time("2026-12-24T15:00:00Z"))
        );
        assert_eq!(
            DateTest::After(day("2026-12-24")).period(sunday),
            (time("2026-12-24T15:00:00Z"), None)
        );
        assert_eq!(
            DateTest::OnOrBefore(day("2026-12-24")).period(sunday),
            (None, time("2026-12-24T15:00:00Z"))
        );
        // It is the 30th, a Wednesday.
        for (span, from, to) in [
            (json!({ "last": 1, "unit": "day" }), "2026-12-29T15:00:00Z", "2026-12-30T15:00:00Z"),
            (json!({ "last": 7, "unit": "day" }), "2026-12-23T15:00:00Z", "2026-12-30T15:00:00Z"),
            (
                json!({ "next": 1, "unit": "month" }),
                "2026-12-29T15:00:00Z",
                "2027-01-29T15:00:00Z",
            ),
            (json!({ "this": "week" }), "2026-12-26T15:00:00Z", "2027-01-02T15:00:00Z"),
            (json!({ "this": "month" }), "2026-11-30T15:00:00Z", "2026-12-31T15:00:00Z"),
            (json!({ "this": "year" }), "2025-12-31T15:00:00Z", "2026-12-31T15:00:00Z"),
        ] {
            assert_eq!(within(sunday, span.clone()), (time(from), time(to)), "{span}");
        }
        let monday = calendar(WeekStart::Monday);
        assert_eq!(within(monday, json!({ "this": "week" })).0, time("2026-12-27T15:00:00Z"));
    }
}
