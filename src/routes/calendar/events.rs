use axum::{extract::State, http::StatusCode};
use chrono::{Months, NaiveDate, NaiveTime, TimeDelta};
use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    calendar::{Calendar, CalendarEvent, EventContent, EventStatus, Recurrence, Transparency},
    error::{AppError, Result},
    extract::{CurrentUser, Id, Patch, ValidJson, ValidQuery},
    response::Success,
    time::Timestamp,
};

/// The assistant of the calendar app reads the months of one year before and after the current one.
const MAX_RANGE: TimeDelta = TimeDelta::days(25 * 31);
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
    #[garde(inner(custom(is_valid_rule)))]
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
    #[garde(custom(is_valid_rule_change))]
    rrule: Patch<Recurrence>,
    exdate: Patch<Vec<String>>,
    status: Patch<EventStatus>,
    transp: Patch<Transparency>,
    #[garde(custom(is_valid_priority_change))]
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
    #[garde(inner(custom(is_valid_rule)))]
    rrule: Option<Recurrence>,
}

#[derive(Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct EventFormChanges {
    #[garde(inner(length(chars, min = 1, max = 500)))]
    title: Option<String>,
    start_date: Option<NaiveDate>,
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
    #[garde(custom(is_valid_priority_change))]
    priority: Patch<i8>,
    categories: Patch<Vec<String>>,
    color: Patch<String>,
    #[garde(custom(is_valid_rule_change))]
    rrule: Patch<Recurrence>,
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

fn is_valid_rule(rule: &Recurrence, _: &()) -> garde::Result {
    if rule.is_valid() {
        Ok(())
    } else {
        Err(garde::Error::new("the recurrence rule is invalid"))
    }
}

fn is_valid_rule_change(rule: &Patch<Recurrence>, context: &()) -> garde::Result {
    rule.value().map_or(Ok(()), |rule| is_valid_rule(rule, context))
}

fn is_valid_priority_change(priority: &Patch<i8>, _: &()) -> garde::Result {
    match priority.value() {
        Some(priority) if !(0..=9).contains(priority) => Err(garde::Error::new("the priority must be between 0 and 9")),
        _ => Ok(()),
    }
}

fn check_order(start: Timestamp, end: Timestamp) -> Result<()> {
    if end < start {
        return Err(AppError::ValidationError("an event cannot end before it begins".to_owned()));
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
    fn apply_to(self, current: EventContent) -> EventContent {
        EventContent {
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
        }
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
    fn apply_to(self, current: EventContent) -> EventContent {
        let is_all_day = self.is_all_day.unwrap_or(current.is_all_day);
        EventContent {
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
        }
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
    start_date: String,
    end_date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(flatten)]
    details: Details,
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
        let date = |at: Timestamp| at.utc().format("%Y-%m-%d").to_string();
        let time = |at: Timestamp| (!content.is_all_day).then(|| at.utc().format(TIME_FORMAT).to_string());
        Self {
            id: event.uid.clone(),
            uid: event.uid,
            title: content.summary,
            start_date: date(content.dtstart),
            end_date: date(content.dtend),
            start_time: time(content.dtstart),
            end_time: time(content.dtend),
            status: content.status.map(|status| <&str>::from(status).to_lowercase()),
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

pub async fn month(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidQuery(MonthQuery { year, month }): ValidQuery<MonthQuery>,
) -> Result<Success<Vec<EventDetail>>> {
    let first = NaiveDate::from_ymd_opt(year, month + 1, 1).ok_or(AppError::CalendarInvalidDateRange)?;
    let from = combine(first, None, true);
    let to = combine(first + Months::new(1), None, true) - TimeDelta::seconds(1);
    let events = calendar.events_between(&user.id, from, to, None).await?;
    Ok(Success(events.into_iter().map(EventDetail::from).collect()))
}

pub async fn range(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidQuery(query): ValidQuery<RangeQuery>,
) -> Result<Success<Vec<EventView>>> {
    let from = combine(query.start_date, None, true);
    let to = combine(query.end_date, None, true) + LAST_SECOND;
    if from > to || to - from > MAX_RANGE {
        return Err(AppError::CalendarInvalidDateRange);
    }
    let group_id = query.group_id.as_deref();
    calendar.check_group(&user.id, group_id).await?;
    let events = calendar.events_between(&user.id, from, to, group_id).await?;
    Ok(Success(events.into_iter().map(EventView::from).collect()))
}

pub async fn show(CurrentUser(user): CurrentUser, State(calendar): State<Calendar>, Id(uid): Id<String>) -> Result<Success<EventView>> {
    Ok(Success(calendar.event(&user.id, &uid).await?.into()))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidJson(event): ValidJson<NewEvent>,
) -> Result<(StatusCode, Success<EventDetail>)> {
    check_order(event.dtstart, event.dtend)?;
    calendar.check_group(&user.id, event.group_id.as_deref()).await?;
    let event = calendar.create_event(&user.id, event.into()).await?;
    Ok((StatusCode::CREATED, Success(event.into())))
}

pub async fn create_from_form(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    ValidJson(form): ValidJson<EventForm>,
) -> Result<(StatusCode, Success<EventView>)> {
    let content = EventContent::from(form);
    check_order(content.dtstart, content.dtend)?;
    calendar.check_group(&user.id, content.group_id.as_deref()).await?;
    let event = calendar.create_event(&user.id, content).await?;
    Ok((StatusCode::CREATED, Success(event.into())))
}

pub async fn replace(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    Id(uid): Id<String>,
    ValidJson(replacement): ValidJson<EventReplacement>,
) -> Result<Success<EventDetail>> {
    if let Some((start, end)) = replacement.dtstart.zip(replacement.dtend) {
        check_order(start, end)?;
    }
    let current = calendar.event(&user.id, &uid).await?;
    calendar
        .check_group(&user.id, replacement.group_id.value().map(String::as_str))
        .await?;
    let content = replacement.apply_to(current.content.clone());
    Ok(Success(calendar.update_event(&user.id, current, content).await?.into()))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    Id(uid): Id<String>,
    ValidJson(changes): ValidJson<EventFormChanges>,
) -> Result<Success<EventView>> {
    let current = calendar.event(&user.id, &uid).await?;
    calendar.check_group(&user.id, changes.group_id.value().map(String::as_str)).await?;
    let has_both_dates = changes.start_date.is_some() && changes.end_date.is_some();
    let content = changes.apply_to(current.content.clone());
    if has_both_dates {
        check_order(content.dtstart, content.dtend)?;
    }
    Ok(Success(calendar.update_event(&user.id, current, content).await?.into()))
}

/// Succeeds without a body even when the event is already gone.
pub async fn remove(CurrentUser(user): CurrentUser, State(calendar): State<Calendar>, Id(uid): Id<String>) -> Result<StatusCode> {
    calendar.delete_event(&user.id, &uid).await?;
    Ok(StatusCode::NO_CONTENT)
}
