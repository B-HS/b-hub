use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlConnection, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{Calendar, Recurrence, change_tag, mark_changed};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Older clients leave this out when they refer to an event.
const UID_SUFFIX: &str = "@b-calendar";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, strum::IntoStaticStr, strum::EnumString)]
#[serde(rename_all = "UPPERCASE")]
#[sqlx(rename_all = "UPPERCASE")]
#[strum(serialize_all = "UPPERCASE")]
pub enum EventStatus {
    Tentative,
    Confirmed,
    Cancelled,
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

#[derive(FromRow)]
struct EventRow {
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

impl CalendarEvent {
    /// Changes whenever the event does.
    pub fn etag(&self) -> String {
        let prefix: String = self.uid.chars().take(8).collect();
        format!("{}-{prefix}", change_tag(self.updated_at))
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

    /// Replaces empty values, which mean the same as missing ones, before the event is stored.
    fn normalized(self) -> Self {
        let text = |text: Option<String>| text.filter(|text| !text.is_empty());
        let list = |list: Option<Vec<String>>| list.filter(|list| !list.is_empty());
        Self {
            description: text(self.description),
            location: text(self.location),
            exdate: list(self.exdate),
            categories: list(self.categories),
            color: text(self.color),
            group_id: text(self.group_id),
            ..self
        }
    }
}

/// Repeats every event as often as it takes place between two instants, both included.
fn expand(events: Vec<CalendarEvent>, from: Timestamp, to: Timestamp) -> Vec<CalendarEvent> {
    let repeat = |event: CalendarEvent| {
        let EventContent { dtstart, dtend, rrule, .. } = &event.content;
        let duration = *dtend - *dtstart;
        let starts = match rrule {
            Some(rule) => rule.occurrences(*dtstart, from, to),
            None => vec![*dtstart],
        };
        starts.into_iter().map(move |start| {
            let mut occurrence = event.clone();
            occurrence.content.dtstart = start;
            occurrence.content.dtend = start + duration;
            occurrence
        })
    };
    events.into_iter().flat_map(repeat).collect()
}

fn into_events(rows: Vec<EventRow>) -> Vec<CalendarEvent> {
    rows.into_iter().map(CalendarEvent::from).collect()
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
        .fetch_all(&self.database)
        .await?;
        Ok(expand(into_events(rows), from, to))
    }

    pub async fn events(&self, user_id: &str) -> sqlx::Result<Vec<CalendarEvent>> {
        select_events!("user_id = ? ORDER BY created_at, id", user_id)
            .fetch_all(&self.database)
            .await
            .map(into_events)
    }

    pub async fn event(&self, user_id: &str, uid: &str) -> Result<CalendarEvent> {
        self.find_event(user_id, uid).await?.ok_or(AppError::CalendarEventNotFound)
    }

    async fn find_event(&self, user_id: &str, uid: &str) -> sqlx::Result<Option<CalendarEvent>> {
        select_events!(
            "user_id = ? AND uid IN (?, ?) ORDER BY uid = ? DESC LIMIT 1",
            user_id,
            uid,
            format!("{uid}{UID_SUFFIX}"),
            uid
        )
        .fetch_optional(&self.database)
        .await
        .map(|row| row.map(CalendarEvent::from))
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

    pub async fn create_event(&self, user_id: &str, content: EventContent) -> Result<CalendarEvent> {
        let uid = format!("{}{UID_SUFFIX}", Uuid::new_v4());
        self.insert_event(user_id, uid, content).await
    }

    async fn insert_event(&self, user_id: &str, uid: String, content: EventContent) -> Result<CalendarEvent> {
        let content = content.normalized();
        let now = Timestamp::now();
        let mut transaction = self.database.begin().await?;
        sqlx::query!(
            "
            INSERT INTO calendar_event (id, user_id, uid, summary, description, location, dtstart, dtend, is_all_day, rrule, exdate,
                                        status, transp, priority, categories, color, group_id, dtstamp, created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ",
            Uuid::new_v4().to_string(),
            user_id,
            uid,
            content.summary,
            content.description,
            content.location,
            content.dtstart,
            content.dtend,
            content.is_all_day,
            content.rrule.as_ref().map(Json),
            content.exdate.as_ref().map(Json),
            content.status,
            content.transp,
            content.priority,
            content.categories.as_ref().map(Json),
            content.color,
            content.group_id,
            now,
            now,
            now
        )
        .execute(&mut *transaction)
        .await?;
        mark_changed(&mut transaction, user_id, &change_tag(now)).await?;
        transaction.commit().await?;
        Ok(CalendarEvent {
            uid,
            content,
            sequence: 0,
            created_at: now,
            updated_at: now,
        })
    }

    pub async fn update_event(&self, user_id: &str, current: CalendarEvent, content: EventContent) -> Result<CalendarEvent> {
        let content = content.normalized();
        let now = Timestamp::now();
        let sequence = current.sequence.saturating_add(1);
        let mut transaction = self.database.begin().await?;
        sqlx::query!(
            "
            UPDATE calendar_event
            SET summary = ?, description = ?, location = ?, dtstart = ?, dtend = ?, is_all_day = ?, rrule = ?, exdate = ?, status = ?,
                transp = ?, priority = ?, categories = ?, color = ?, group_id = ?, sequence = ?, dtstamp = ?, updated_at = ?
            WHERE user_id = ? AND uid = ?
            ",
            content.summary,
            content.description,
            content.location,
            content.dtstart,
            content.dtend,
            content.is_all_day,
            content.rrule.as_ref().map(Json),
            content.exdate.as_ref().map(Json),
            content.status,
            content.transp,
            content.priority,
            content.categories.as_ref().map(Json),
            content.color,
            content.group_id,
            sequence,
            now,
            now,
            user_id,
            current.uid
        )
        .execute(&mut *transaction)
        .await?;
        mark_changed(&mut transaction, user_id, &change_tag(now)).await?;
        transaction.commit().await?;
        Ok(CalendarEvent {
            content,
            sequence,
            updated_at: now,
            ..current
        })
    }

    /// Stores an event sent by a calendar application. Returns whether it is new.
    pub async fn put_event(&self, user_id: &str, uid: &str, content: EventContent) -> Result<(CalendarEvent, bool)> {
        match self.find_event(user_id, uid).await? {
            Some(current) => {
                let content = EventContent {
                    group_id: current.content.group_id.clone(),
                    ..content
                };
                Ok((self.update_event(user_id, current, content).await?, false))
            }
            None => Ok((self.insert_event(user_id, uid.to_owned(), content).await?, true)),
        }
    }

    /// Deletes an event and remembers that it existed, so that subscribed clients delete it as well.
    pub async fn delete_event(&self, user_id: &str, uid: &str) -> Result<()> {
        let Some(event) = self.find_event(user_id, uid).await? else {
            return Ok(());
        };
        let tag = change_tag(Timestamp::now());
        let mut transaction = self.database.begin().await?;
        sqlx::query!(
            "INSERT INTO deleted_calendar_event (id, user_id, uid, sync_token) VALUES (?, ?, ?, ?)",
            Uuid::new_v4().to_string(),
            user_id,
            event.uid,
            tag
        )
        .execute(&mut *transaction)
        .await?;
        sqlx::query!("DELETE FROM calendar_event WHERE user_id = ? AND uid = ?", user_id, event.uid)
            .execute(&mut *transaction)
            .await?;
        mark_changed(&mut transaction, user_id, &tag).await?;
        transaction.commit().await?;
        Ok(())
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

    /// Makes sure that events are only put into groups of the same user.
    pub async fn check_group(&self, user_id: &str, group_id: Option<&str>) -> Result<()> {
        let Some(group_id) = group_id.filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        let mut connection = self.database.acquire().await?;
        check_group(&mut connection, user_id, group_id).await
    }
}

async fn check_group(connection: &mut MySqlConnection, user_id: &str, group_id: &str) -> Result<()> {
    sqlx::query_scalar!("SELECT id FROM calendar_group WHERE id = ? AND user_id = ?", group_id, user_id)
        .fetch_optional(connection)
        .await?
        .map(drop)
        .ok_or(AppError::CalendarGroupNotFound)
}
