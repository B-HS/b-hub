use axum::{extract::State, http::StatusCode};
use chrono::{Months, NaiveDate, NaiveTime, TimeDelta};
use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    calendar::{
        Calendar, CalendarEvent, EventContent, EventSearch, EventStatus, FoundEvent, Recurrence, Schedule, Scope, Selection, Transparency,
        is_storable_date,
    },
    error::{AppError, Result},
    extract::{CurrentUser, Id, Patch, Reason, ValidJson, ValidQuery},
    response::{Page, Success},
    time::Timestamp,
};

const MAX_RANGE: TimeDelta = TimeDelta::days(366);
const LAST_SECOND: TimeDelta = TimeDelta::seconds(24 * 60 * 60 - 1);
const TIME_FORMAT: &str = "%H:%M";
const TIME_LENGTH: usize = "00:00".len();

#[derive(Deserialize, Validate)]
pub struct MonthQuery {
    #[garde(range(min = 1000, max = 9999))]
    year: i32,
    /// Counts from 0 for January.
    #[garde(range(max = 11))]
    month: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct RangeQuery {
    start_date: NaiveDate,
    end_date: NaiveDate,
    group_id: Option<String>,
}

/// An event with exact times.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewEvent {
    #[garde(length(chars, min = 1, max = 500))]
    summary: String,
    dtstart: Timestamp,
    dtend: Timestamp,
    #[serde(default)]
    is_all_day: bool,
    #[garde(inner(length(chars, max = 5000)))]
    description: Option<String>,
    #[garde(inner(length(chars, max = 500)))]
    location: Option<String>,
    #[garde(dive)]
    rrule: Option<Recurrence>,
    status: Option<EventStatus>,
    transp: Option<Transparency>,
    #[garde(inner(range(min = 0, max = 9)))]
    priority: Option<i8>,
    categories: Option<Vec<String>>,
    color: Option<String>,
    group_id: Option<String>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
#[derive(Default)]
pub struct EventReplacement {
    #[garde(inner(length(chars, min = 1, max = 500)))]
    summary: Option<String>,
    dtstart: Option<Timestamp>,
    dtend: Option<Timestamp>,
    is_all_day: Option<bool>,
    description: Patch<String>,
    location: Patch<String>,
    #[garde(dive)]
    rrule: Patch<Recurrence>,
    exdate: Patch<Vec<String>>,
    status: Patch<EventStatus>,
    transp: Patch<Transparency>,
    #[garde(inner(range(min = 0, max = 9)))]
    priority: Patch<i8>,
    categories: Patch<Vec<String>>,
    color: Patch<String>,
    group_id: Patch<String>,
}

/// An event as entered in a form, with dates and times apart.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct EventForm {
    #[garde(length(chars, min = 1, max = 500))]
    title: String,
    start_date: NaiveDate,
    end_date: NaiveDate,
    #[serde(default, deserialize_with = "clock_time")]
    start_time: Option<NaiveTime>,
    #[serde(default, deserialize_with = "clock_time")]
    end_time: Option<NaiveTime>,
    #[serde(default)]
    is_all_day: bool,
    group_id: Option<String>,
    #[garde(inner(length(chars, max = 5000)))]
    description: Option<String>,
    #[garde(inner(length(chars, max = 500)))]
    location: Option<String>,
    status: Option<EventStatus>,
    transp: Option<Transparency>,
    #[garde(inner(range(min = 0, max = 9)))]
    priority: Option<i8>,
    categories: Option<Vec<String>>,
    color: Option<String>,
    #[garde(dive)]
    rrule: Option<Recurrence>,
}

#[derive(Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct EventFormChanges {
    /// Leaves the other repetitions of the event as they are.
    scope: Option<Scope>,
    #[garde(inner(custom(is_storable_date)))]
    occurrence_date: Option<NaiveDate>,
    #[garde(inner(length(chars, min = 1, max = 500)))]
    title: Option<String>,
    #[garde(inner(custom(is_storable_date)))]
    start_date: Option<NaiveDate>,
    #[garde(inner(custom(is_storable_date)))]
    end_date: Option<NaiveDate>,
    #[serde(deserialize_with = "clock_time")]
    start_time: Option<NaiveTime>,
    #[serde(deserialize_with = "clock_time")]
    end_time: Option<NaiveTime>,
    is_all_day: Option<bool>,
    group_id: Patch<String>,
    description: Patch<String>,
    location: Patch<String>,
    status: Patch<EventStatus>,
    transp: Patch<Transparency>,
    #[garde(inner(range(min = 0, max = 9)))]
    priority: Patch<i8>,
    categories: Patch<Vec<String>>,
    color: Patch<String>,
    #[garde(dive)]
    rrule: Patch<Recurrence>,
}

/// Which repetitions to delete. Without a scope the event goes with all of them.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Removal {
    scope: Option<Scope>,
    #[garde(inner(custom(is_storable_date)))]
    occurrence_date: Option<NaiveDate>,
}

/// A scope needs one of the repetitions to start from.
fn selection(scope: Option<Scope>, date: Option<NaiveDate>) -> Result<Option<Selection>> {
    let select = |scope| match date {
        Some(date) => Ok(Selection { scope, date }),
        None => Err(AppError::invalid_field("occurrenceDate", Reason::Required)),
    };
    scope.map(select).transpose()
}

fn clock_time<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<NaiveTime>, D::Error> {
    let parse = |time: String| {
        let is_complete = time.len() == TIME_LENGTH;
        NaiveTime::parse_from_str(&time, TIME_FORMAT)
            .ok()
            .filter(|_| is_complete)
            .ok_or_else(|| serde::de::Error::custom("times are written as 09:00"))
    };
    Option::<String>::deserialize(deserializer)?.map(parse).transpose()
}

/// Blames the field that contains the end when it lies before the start.
fn check_order(field: &str, start: Timestamp, end: Timestamp) -> Result<()> {
    if end < start {
        return Err(AppError::invalid_field(field, Reason::BeforeStart));
    }
    Ok(())
}

fn combine(date: NaiveDate, time: Option<NaiveTime>, is_all_day: bool) -> Timestamp {
    let time = time.filter(|_| !is_all_day).unwrap_or(NaiveTime::MIN);
    date.and_time(time).and_utc().into()
}

impl From<NewEvent> for EventContent {
    fn from(event: NewEvent) -> Self {
        Self {
            summary: event.summary,
            description: event.description,
            location: event.location,
            dtstart: event.dtstart,
            dtend: event.dtend,
            is_all_day: event.is_all_day,
            rrule: event.rrule,
            exdate: None,
            status: event.status,
            transp: event.transp,
            priority: event.priority,
            categories: event.categories,
            color: event.color,
            group_id: event.group_id,
        }
    }
}

impl From<EventForm> for EventContent {
    fn from(form: EventForm) -> Self {
        Self {
            summary: form.title,
            description: form.description,
            location: form.location,
            dtstart: combine(form.start_date, form.start_time, form.is_all_day),
            dtend: combine(form.end_date, form.end_time, form.is_all_day),
            is_all_day: form.is_all_day,
            rrule: form.rrule,
            exdate: None,
            status: form.status,
            transp: form.transp,
            priority: form.priority,
            categories: form.categories,
            color: form.color,
            group_id: form.group_id,
        }
    }
}

impl EventReplacement {
    /// Checks the order only when the times change, so that events can still be edited that were stored the wrong way round.
    fn apply_to(self, current: EventContent) -> Result<EventContent> {
        let changes_times = self.dtstart.is_some() || self.dtend.is_some() || self.is_all_day.is_some();
        let content = EventContent {
            summary: self.summary.unwrap_or(current.summary),
            description: self.description.or_keep(current.description),
            location: self.location.or_keep(current.location),
            dtstart: self.dtstart.unwrap_or(current.dtstart),
            dtend: self.dtend.unwrap_or(current.dtend),
            is_all_day: self.is_all_day.unwrap_or(current.is_all_day),
            rrule: self.rrule.or_keep(current.rrule),
            exdate: self.exdate.or_keep(current.exdate),
            status: self.status.or_keep(current.status),
            transp: self.transp.or_keep(current.transp),
            priority: self.priority.or_keep(current.priority),
            categories: self.categories.or_keep(current.categories),
            color: self.color.or_keep(current.color),
            group_id: self.group_id.or_keep(current.group_id),
        };
        if changes_times {
            check_order("dtend", content.dtstart, content.dtend)?;
        }
        Ok(content)
    }
}

/// Changes the date, the time or both of an instant.
fn move_to(current: Timestamp, date: Option<NaiveDate>, time: Option<NaiveTime>, is_all_day: bool) -> Timestamp {
    if date.is_none() && time.is_none() {
        return current;
    }
    let current = current.utc().naive_utc();
    combine(date.unwrap_or(current.date()), time.or(Some(current.time())), is_all_day)
}

impl EventFormChanges {
    /// Checks the order only when the times change, so that events can still be edited that were stored the wrong way round.
    fn apply_to(self, current: EventContent) -> Result<EventContent> {
        let changes_dates = self.start_date.is_some() || self.end_date.is_some();
        let changes_times = self.start_time.is_some() || self.end_time.is_some() || self.is_all_day.is_some();
        let is_all_day = self.is_all_day.unwrap_or(current.is_all_day);
        let content = EventContent {
            summary: self.title.unwrap_or(current.summary),
            description: self.description.or_keep(current.description),
            location: self.location.or_keep(current.location),
            dtstart: move_to(current.dtstart, self.start_date, self.start_time, is_all_day),
            dtend: move_to(current.dtend, self.end_date, self.end_time, is_all_day),
            is_all_day,
            rrule: self.rrule.or_keep(current.rrule),
            exdate: current.exdate,
            status: self.status.or_keep(current.status),
            transp: self.transp.or_keep(current.transp),
            priority: self.priority.or_keep(current.priority),
            categories: self.categories.or_keep(current.categories),
            color: self.color.or_keep(current.color),
            group_id: self.group_id.or_keep(current.group_id),
        };
        if changes_dates || changes_times {
            let start = content.dtstart.utc().naive_utc();
            // What lasts all day may end on the day on which it starts, even if it is stored with a time.
            check_order("endDate", combine(start.date(), Some(start.time()), is_all_day), content.dtend)?;
        }
        Ok(content)
    }
}

/// An event with exact times.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDetail {
    uid: String,
    summary: String,
    dtstart: Timestamp,
    dtend: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    exdate: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<EventStatus>,
    created: Timestamp,
    last_modified: Timestamp,
    #[serde(flatten)]
    details: Details,
}

/// An event with dates and times apart, as forms show it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventView {
    id: String,
    uid: String,
    title: String,
    #[serde(flatten)]
    schedule: Schedule,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
    #[serde(flatten)]
    details: Details,
}

/// One repetition of an event. All of them have the identifier of the event.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Occurrence<T> {
    occurrence_id: String,
    occurrence_date: NaiveDate,
    #[serde(flatten)]
    event: T,
}

/// An event in a list of those that match a search.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventMatch {
    #[serde(flatten)]
    event: EventView,
    next_occurrence: Option<NaiveDate>,
}

/// What both notations have in common.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    is_all_day: bool,
    group_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transp: Option<Transparency>,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<i8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    categories: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rrule: Option<Recurrence>,
    sequence: i8,
}

impl From<CalendarEvent> for EventDetail {
    fn from(event: CalendarEvent) -> Self {
        let content = event.content;
        Self {
            uid: event.uid,
            summary: content.summary,
            dtstart: content.dtstart,
            dtend: content.dtend,
            exdate: content.exdate,
            status: content.status,
            created: event.created_at,
            last_modified: event.updated_at,
            details: Details {
                is_all_day: content.is_all_day,
                group_id: content.group_id,
                description: content.description,
                location: content.location,
                transp: content.transp,
                priority: content.priority,
                categories: content.categories,
                color: content.color,
                rrule: content.rrule,
                sequence: event.sequence,
            },
        }
    }
}

impl From<CalendarEvent> for EventView {
    fn from(event: CalendarEvent) -> Self {
        let content = event.content;
        Self {
            id: event.uid.clone(),
            uid: event.uid,
            title: content.summary,
            schedule: Schedule::new(content.dtstart, content.dtend, content.is_all_day),
            status: content.status.map(EventStatus::in_lowercase),
            created_at: event.created_at,
            updated_at: event.updated_at,
            details: Details {
                is_all_day: content.is_all_day,
                group_id: content.group_id,
                description: content.description,
                location: content.location,
                transp: content.transp,
                priority: content.priority,
                categories: content.categories,
                color: content.color,
                rrule: content.rrule,
                sequence: event.sequence,
            },
        }
    }
}

impl<T: From<CalendarEvent>> From<CalendarEvent> for Occurrence<T> {
    fn from(event: CalendarEvent) -> Self {
        let date = event.content.dtstart.utc().date_naive();
        Self {
            occurrence_id: format!("{}:{date}", event.uid),
            occurrence_date: date,
            event: event.into(),
        }
    }
}

impl From<FoundEvent> for EventMatch {
    fn from(FoundEvent { event, next_occurrence }: FoundEvent) -> Self {
        Self {
            next_occurrence,
            event: event.into(),
        }
    }
}

pub async fn month(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidQuery(MonthQuery { year, month }): ValidQuery<MonthQuery>,
) -> Result<Success<Vec<Occurrence<EventDetail>>>> {
    let first = NaiveDate::from_ymd_opt(year, month + 1, 1).ok_or(AppError::CalendarInvalidDateRange)?;
    let from = combine(first, None, true);
    let to = combine(first + Months::new(1), None, true) - TimeDelta::seconds(1);
    let events = calendar.events_between(&user.id, from, to, None).await?;
    Ok(Success(events.into_iter().map(Occurrence::from).collect()))
}

pub async fn range(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidQuery(query): ValidQuery<RangeQuery>,
) -> Result<Success<Vec<Occurrence<EventView>>>> {
    let from = combine(query.start_date, None, true);
    let to = combine(query.end_date, None, true) + LAST_SECOND;
    if from > to || to - from > MAX_RANGE {
        return Err(AppError::CalendarInvalidDateRange);
    }
    let group_id = query.group_id.as_deref();
    calendar.check_group(&user.id, group_id).await?;
    let events = calendar.events_between(&user.id, from, to, group_id).await?;
    Ok(Success(events.into_iter().map(Occurrence::from).collect()))
}

pub async fn search(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidQuery(search): ValidQuery<EventSearch>,
) -> Result<Page<EventMatch>> {
    let found = calendar.search_events(&user.id, search).await?;
    Ok(Page {
        items: found.items.into_iter().map(EventMatch::from).collect(),
        page: found.page,
        limit: found.limit,
        total: found.total,
    })
}

pub async fn show(CurrentUser(user): CurrentUser, State(calendar): State<Calendar>, Id(uid): Id<String>) -> Result<Success<EventView>> {
    Ok(Success(calendar.event(&user.id, &uid).await?.into()))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidJson(event): ValidJson<NewEvent>,
) -> Result<(StatusCode, Success<EventDetail>)> {
    check_order("dtend", event.dtstart, event.dtend)?;
    let event = calendar.create_event(&user.id, event.into()).await?;
    Ok((StatusCode::CREATED, Success(event.into())))
}

pub async fn create_from_form(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidJson(form): ValidJson<EventForm>,
) -> Result<(StatusCode, Success<EventView>)> {
    let content = EventContent::from(form);
    check_order("endDate", content.dtstart, content.dtend)?;
    let event = calendar.create_event(&user.id, content).await?;
    Ok((StatusCode::CREATED, Success(event.into())))
}

pub async fn replace(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    Id(uid): Id<String>,
    ValidJson(replacement): ValidJson<EventReplacement>,
) -> Result<Success<EventDetail>> {
    let event = calendar
        .update_event(&user.id, &uid, |current| replacement.apply_to(current))
        .await?;
    Ok(Success(event.into()))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    Id(uid): Id<String>,
    ValidJson(changes): ValidJson<EventFormChanges>,
) -> Result<Success<EventView>> {
    let selection = selection(changes.scope, changes.occurrence_date)?;
    let change = |current| changes.apply_to(current);
    let event = match selection {
        Some(selection) => calendar.update_occurrences(&user.id, &uid, selection, change).await?,
        None => calendar.update_event(&user.id, &uid, change).await?,
    };
    Ok(Success(event.into()))
}

/// Succeeds without a body even when the event is already gone.
pub async fn remove(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    Id(uid): Id<String>,
    ValidQuery(Removal { scope, occurrence_date }): ValidQuery<Removal>,
) -> Result<StatusCode> {
    match selection(scope, occurrence_date)? {
        Some(selection) => calendar.delete_occurrences(&user.id, &uid, selection).await?,
        None => calendar.delete_event(&user.id, &uid).await?,
    }
    Ok(StatusCode::NO_CONTENT)
}
