use chrono::NaiveDate;
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlExecutor, QueryBuilder, types::Json};

use super::{Calendar, Recurrence, change_tag, closest_storable, group::find_group};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Older clients leave this out when they refer to an event.
pub(super) const UID_SUFFIX: &str = "@b-calendar";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, strum::IntoStaticStr, strum::EnumString)]
#[serde(rename_all = "UPPERCASE")]
#[sqlx(rename_all = "UPPERCASE")]
#[strum(serialize_all = "UPPERCASE")]
pub enum EventStatus {
    Tentative,
    Confirmed,
    Cancelled,
}

impl EventStatus {
    /// Answers that have dates and times apart write it like this.
    pub fn in_lowercase(self) -> String {
        <&str>::from(self).to_lowercase()
    }
}

/// Whether an event blocks the time it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, strum::IntoStaticStr, strum::EnumString)]
#[serde(rename_all = "UPPERCASE")]
#[sqlx(rename_all = "UPPERCASE")]
#[strum(serialize_all = "UPPERCASE")]
pub enum Transparency {
    Transparent,
    Opaque,
}

/// What users decide about an event.
#[derive(Clone, Debug)]
pub struct EventContent {
    pub summary: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub dtstart: Timestamp,
    pub dtend: Timestamp,
    pub is_all_day: bool,
    pub rrule: Option<Recurrence>,
    pub exdate: Option<Vec<String>>,
    pub status: Option<EventStatus>,
    pub transp: Option<Transparency>,
    pub priority: Option<i8>,
    pub categories: Option<Vec<String>>,
    pub color: Option<String>,
    pub group_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CalendarEvent {
    pub uid: String,
    pub content: EventContent,
    pub sequence: i8,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// The dates and times of an event apart, as forms show them. What lasts all day has no times.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    start_date: NaiveDate,
    end_date: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_time: Option<String>,
}

#[derive(FromRow)]
pub(super) struct EventRow {
    uid: String,
    summary: String,
    description: Option<String>,
    location: Option<String>,
    dtstart: Timestamp,
    dtend: Timestamp,
    is_all_day: bool,
    rrule: Option<Json<Recurrence>>,
    exdate: Option<Json<Vec<String>>>,
    status: Option<EventStatus>,
    transp: Option<Transparency>,
    priority: Option<i8>,
    categories: Option<Json<Vec<String>>>,
    color: Option<String>,
    group_id: Option<String>,
    sequence: i8,
    created_at: Timestamp,
    updated_at: Timestamp,
}

pub struct BusyTime {
    pub start: Timestamp,
    pub end: Timestamp,
    pub is_tentative: bool,
}

/// What changed in a calendar since a client looked at it last.
pub struct Changes {
    pub changed: Vec<CalendarEvent>,
    pub deleted: Vec<String>,
}

macro_rules! select_events {
    ($condition:literal, $($argument:expr),+ $(,)?) => {
        sqlx::query_as!(
            EventRow,
            r#"SELECT uid, summary, description, location, dtstart, dtend, is_all_day AS "is_all_day: bool",
                      rrule AS "rrule: Json<Recurrence>", exdate AS "exdate: Json<Vec<String>>", status AS "status: EventStatus",
                      transp AS "transp: Transparency", priority, categories AS "categories: Json<Vec<String>>", color, group_id,
                      sequence, created_at, updated_at
               FROM calendar_event WHERE "# + $condition,
            $($argument),+
        )
    };
}

impl From<EventRow> for CalendarEvent {
    fn from(row: EventRow) -> Self {
        Self {
            uid: row.uid,
            content: EventContent {
                summary: row.summary,
                description: row.description,
                location: row.location,
                dtstart: row.dtstart,
                dtend: row.dtend,
                is_all_day: row.is_all_day,
                rrule: row.rrule.map(|rule| rule.0),
                exdate: row.exdate.map(|dates| dates.0),
                status: row.status,
                transp: row.transp,
                priority: row.priority,
                categories: row.categories.map(|categories| categories.0),
                color: row.color,
                group_id: row.group_id,
            },
            sequence: row.sequence,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

impl Schedule {
    pub fn new(start: Timestamp, end: Timestamp, is_all_day: bool) -> Self {
        let time = |at: Timestamp| (!is_all_day).then(|| at.utc().format("%H:%M").to_string());
        Self {
            start_date: start.utc().date_naive(),
            end_date: end.utc().date_naive(),
            start_time: time(start),
            end_time: time(end),
        }
    }
}

impl CalendarEvent {
    /// Changes whenever the event does.
    pub fn etag(&self) -> String {
        let prefix: String = self.uid.chars().take(8).collect();
        format!("{}-{prefix}", change_tag(self.updated_at))
    }

    /// The repetition that begins on a day, unless there is none. Without a day it is the event itself, as it is for one that takes
    /// place only once.
    pub fn occurrence(mut self, date: Option<NaiveDate>, zone: Tz) -> Option<Self> {
        let Some(date) = date.filter(|_| self.content.rrule.is_some()) else {
            return Some(self);
        };
        let start = self.content.start_on(date);
        if !self.content.has_start(start, zone) {
            return None;
        }
        self.content.dtend = start + self.content.duration();
        self.content.dtstart = start;
        Some(self)
    }

    /// The part of the identifier that is used in addresses.
    pub fn short_uid(&self) -> &str {
        self.uid.split('@').next().unwrap_or_default()
    }
}

impl EventContent {
    /// Describes an event with nothing but what every event needs.
    pub fn new(summary: String, dtstart: Timestamp, dtend: Timestamp) -> Self {
        Self {
            summary,
            dtstart,
            dtend,
            description: None,
            location: None,
            is_all_day: false,
            rrule: None,
            exdate: None,
            status: None,
            transp: None,
            priority: None,
            categories: None,
            color: None,
            group_id: None,
        }
    }

    /// Replaces empty values, which mean the same as missing ones, before the event is stored. Rules that would end at a time that
    /// cannot be stored end as close to it as possible, because nobody could read the event any more.
    pub(super) fn normalized(self) -> Self {
        let text = |text: Option<String>| text.filter(|text| !text.is_empty());
        let list = |list: Option<Vec<String>>| list.filter(|list| !list.is_empty());
        let ending = |rule: Recurrence| Recurrence {
            until: rule.until.map(closest_storable),
            ..rule
        };
        Self {
            description: text(self.description),
            location: text(self.location),
            rrule: self.rrule.map(ending),
            exdate: list(self.exdate),
            categories: list(self.categories),
            color: text(self.color),
            group_id: text(self.group_id),
            ..self
        }
    }
}

/// Repeats every event as often as it takes place between two instants, both included.
fn expand(events: Vec<CalendarEvent>, from: Timestamp, to: Timestamp, zone: Tz) -> Vec<CalendarEvent> {
    let repeat = |event: CalendarEvent| {
        if event.content.rrule.is_none() {
            return vec![event];
        }
        let duration = event.content.duration();
        let starts = event.content.starts_during(Some(from), Some(to), zone);
        let occurrence = |start| CalendarEvent {
            content: EventContent {
                dtstart: start,
                dtend: start + duration,
                ..event.content.clone()
            },
            ..event.clone()
        };
        starts.map(occurrence).collect()
    };
    events.into_iter().flat_map(repeat).collect()
}

pub(super) fn into_events(rows: Vec<EventRow>) -> Vec<CalendarEvent> {
    rows.into_iter().map(CalendarEvent::from).collect()
}

pub(super) async fn find_event(database: impl MySqlExecutor<'_>, user_id: &str, uid: &str) -> sqlx::Result<Option<CalendarEvent>> {
    select_events!(
        "user_id = ? AND uid IN (?, ?) ORDER BY uid = ? DESC LIMIT 1",
        user_id,
        uid,
        format!("{uid}{UID_SUFFIX}"),
        uid
    )
    .fetch_optional(database)
    .await
    .map(|row| row.map(CalendarEvent::from))
}

impl Calendar {
    /// Lists every occurrence between two instants. A group limits the list to its events.
    pub async fn events_between(
        &self,
        user_id: &str,
        from: Timestamp,
        to: Timestamp,
        group_id: Option<&str>,
    ) -> sqlx::Result<Vec<CalendarEvent>> {
        let rows = select_events!(
            "user_id = ? AND dtstart <= ? AND (dtend >= ? OR rrule IS NOT NULL) AND (? IS NULL OR group_id = ?) ORDER BY created_at, id",
            user_id,
            to,
            from,
            group_id,
            group_id
        )
        .fetch_all(&self.database);
        let (rows, zone) = tokio::try_join!(rows, self.zone(user_id))?;
        Ok(expand(into_events(rows), from, to, zone))
    }

    /// The timezone whose clocks a user reads.
    pub async fn zone(&self, user_id: &str) -> sqlx::Result<Tz> {
        let timezone = sqlx::query_scalar!("SELECT timezone FROM user WHERE id = ?", user_id)
            .fetch_one(&self.database)
            .await?;
        Ok(timezone.parse().unwrap_or(Tz::UTC))
    }

    /// Whether a user has ever had an event, or shows the calendar in another application.
    pub async fn is_used(&self, user_id: &str) -> sqlx::Result<bool> {
        let is_used = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM calendar_event WHERE user_id = ?) OR EXISTS (SELECT 1 FROM deleted_calendar_event WHERE user_id = ?)
                      OR EXISTS (SELECT 1 FROM calendar_subscription WHERE user_id = ?) AS "is_used!: bool""#,
            user_id,
            user_id,
            user_id
        );
        is_used.fetch_one(&self.database).await
    }

    /// Finds those of some events that the user has, and the timezone of their times.
    pub async fn events_named(&self, user_id: &str, uids: &[&str]) -> sqlx::Result<(Vec<CalendarEvent>, Tz)> {
        if uids.is_empty() {
            return Ok((Vec::new(), Tz::UTC));
        }
        let events = select_events!(
            "user_id = ? AND uid IN (SELECT uid FROM JSON_TABLE(?, '$[*]' COLUMNS (uid varchar(255) PATH '$')) AS wanted)",
            user_id,
            Json(uids)
        );
        let (events, zone) = tokio::try_join!(events.fetch_all(&self.database), self.zone(user_id))?;
        Ok((into_events(events), zone))
    }

    pub async fn events(&self, user_id: &str) -> sqlx::Result<Vec<CalendarEvent>> {
        select_events!("user_id = ? ORDER BY created_at, id", user_id)
            .fetch_all(&self.database)
            .await
            .map(into_events)
    }

    pub async fn event(&self, user_id: &str, uid: &str) -> Result<CalendarEvent> {
        find_event(&self.database, user_id, uid)
            .await?
            .ok_or(AppError::CalendarEventNotFound)
    }

    /// Finds several events at once. The result is in no particular order.
    pub async fn events_by_uid(&self, user_id: &str, uids: &[&str]) -> sqlx::Result<Vec<CalendarEvent>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new("SELECT * FROM calendar_event WHERE user_id = ");
        query.push_bind(user_id).push(" AND uid IN (");
        let mut list = query.separated(", ");
        for uid in uids {
            list.push_bind(*uid).push_bind(format!("{uid}{UID_SUFFIX}"));
        }
        query.push(")");
        query.build_query_as().fetch_all(&self.database).await.map(into_events)
    }

    /// Lists what changed after a change tag. Without a valid one, everything counts as changed.
    pub async fn changes_since(&self, user_id: &str, tag: Option<&str>) -> sqlx::Result<Changes> {
        let Some((tag, since)) = tag.and_then(|tag| Some((tag, super::parse_change_tag(tag)?))) else {
            return Ok(Changes {
                changed: self.events(user_id).await?,
                deleted: Vec::new(),
            });
        };
        let changed = select_events!("user_id = ? AND updated_at > ? ORDER BY updated_at, id", user_id, since);
        let deleted = sqlx::query_scalar!(
            "SELECT uid FROM deleted_calendar_event WHERE user_id = ? AND sync_token >= ? ORDER BY sync_token, id",
            user_id,
            tag
        );
        let (changed, deleted) = tokio::try_join!(changed.fetch_all(&self.database), deleted.fetch_all(&self.database))?;
        Ok(Changes {
            changed: into_events(changed),
            deleted,
        })
    }

    pub async fn busy_times(&self, user_id: &str, from: Timestamp, to: Timestamp) -> sqlx::Result<Vec<BusyTime>> {
        sqlx::query_as!(
            BusyTime,
            r#"
            SELECT dtstart AS start, dtend AS end, COALESCE(status = 'TENTATIVE', FALSE) AS "is_tentative!: bool"
            FROM calendar_event
            WHERE user_id = ? AND transp = 'OPAQUE' AND dtend >= ? AND dtstart <= ?
            ORDER BY created_at, id
            "#,
            user_id,
            from,
            to
        )
        .fetch_all(&self.database)
        .await
    }

    /// Makes sure that a group belongs to the user.
    pub async fn check_group(&self, user_id: &str, group_id: Option<&str>) -> Result<()> {
        let Some(group_id) = group_id.filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        find_group(&self.database, user_id, group_id).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_event_however_often_others_repeat() {
        const DAYS: usize = 365;
        const HABITS: usize = 40;
        let at = |text: &str| text.parse::<Timestamp>().unwrap();
        let event = |uid: &str, rule: &str| CalendarEvent {
            uid: uid.to_owned(),
            content: EventContent {
                rrule: serde_json::from_str(rule).unwrap(),
                ..EventContent::new("제목".to_owned(), at("2027-01-01T09:00:00Z"), at("2027-01-01T10:00:00Z"))
            },
            sequence: 0,
            created_at: at("2027-01-01"),
            updated_at: at("2027-01-01"),
        };
        let mut events = vec![event("habit", r#"{"freq":"DAILY"}"#); HABITS];
        events.push(event("appointment", "null"));
        let listed = expand(events, at("2027-01-01"), at("2027-12-31T23:59:59Z"), Tz::UTC);
        assert_eq!(listed.len(), HABITS * DAYS + 1);
        assert_eq!(listed.last().unwrap().uid, "appointment");
    }
}
