//! Everything that changes the events of a user.

use chrono::{NaiveDate, NaiveTime};
use chrono_tz::Tz;
use sqlx::{MySql, MySqlConnection, Transaction, types::Json};
use uuid::Uuid;

use super::{
    Calendar, CalendarEvent, EventContent, Scope, Selection, change_tag,
    event::{UID_SUFFIX, find_event},
    group::find_group,
    mark_changed,
};
use crate::{
    error::{AppError, Result},
    memo::follow_events,
    time::Timestamp,
};

/// Changes to the calendar of one user that take effect together. Others that change the same calendar wait for them to be done,
/// so nothing that was read here is outdated when it is stored.
pub(super) struct Change<'a> {
    calendar: Calendar,
    transaction: Transaction<'static, MySql>,
    user_id: &'a str,
    zone: Tz,
    now: Timestamp,
    concerns_clients: bool,
    moves: Vec<Move>,
}

/// Where repetitions of an event are now, for whatever is connected to them.
#[derive(Clone, Debug)]
pub struct Move {
    pub from: String,
    pub to: String,
    pub moved: Moved,
    /// How many days later they are than before.
    pub days: i64,
    /// Whether nothing is left where they were.
    pub is_rest_gone: bool,
}

/// Which of the repetitions, by the days on which they began.
#[derive(Clone, Copy, Debug)]
pub enum Moved {
    All,
    One(NaiveDate),
    Following(NaiveDate),
}

fn days_between(from: Timestamp, to: Timestamp) -> i64 {
    (to.utc().date_naive() - from.utc().date_naive()).num_days()
}

fn new_uid() -> String {
    format!("{}{UID_SUFFIX}", Uuid::new_v4())
}

impl Change<'_> {
    pub fn connection(&mut self) -> &mut MySqlConnection {
        &mut self.transaction
    }

    /// Makes subscribed clients look for changes, even when no event is different.
    pub fn notify_clients(&mut self) {
        self.concerns_clients = true;
    }

    /// Stores the changes, and tells subscribed clients about those that concern them.
    pub async fn finish(mut self) -> sqlx::Result<()> {
        if self.concerns_clients {
            mark_changed(&mut self.transaction, self.user_id, &change_tag(self.now)).await?;
        }
        self.transaction.commit().await?;
        // The change is done, and whatever is connected to the event cannot undo it.
        if let Err(error) = follow_events(&self.calendar.database, self.user_id, &self.moves).await {
            tracing::error!(%error, "connections did not follow an event");
        }
        // Nobody may be listening.
        let _ = self.calendar.changes.send(self.user_id.into());
        Ok(())
    }

    pub async fn find_group(&mut self, id: &str) -> Result<String> {
        find_group(&mut *self.transaction, self.user_id, id).await
    }

    async fn find(&mut self, uid: &str) -> sqlx::Result<Option<CalendarEvent>> {
        find_event(&mut *self.transaction, self.user_id, uid).await
    }

    async fn event(&mut self, uid: &str) -> Result<CalendarEvent> {
        self.find(uid).await?.ok_or(AppError::CalendarEventNotFound)
    }

    /// Makes sure that an event is only put into a group of the same user.
    async fn check_group(&mut self, current: Option<&EventContent>, new: &EventContent) -> Result<()> {
        let group_id = new.group_id.as_ref().filter(|id| !id.is_empty());
        match group_id.filter(|_| current.is_none_or(|current| current.group_id != new.group_id)) {
            Some(id) => self.find_group(id).await.map(drop),
            None => Ok(()),
        }
    }

    async fn insert(&mut self, uid: String, content: EventContent) -> sqlx::Result<CalendarEvent> {
        let content = content.normalized();
        sqlx::query!(
            "
            INSERT INTO calendar_event (id, user_id, uid, summary, description, location, dtstart, dtend, is_all_day, rrule, exdate,
                                        status, transp, priority, categories, color, group_id, dtstamp, created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ",
            Uuid::new_v4().to_string(),
            self.user_id,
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
            self.now,
            self.now,
            self.now
        )
        .execute(&mut *self.transaction)
        .await?;
        self.concerns_clients = true;
        Ok(CalendarEvent {
            uid,
            content,
            sequence: 0,
            created_at: self.now,
            updated_at: self.now,
        })
    }

    async fn update(&mut self, current: CalendarEvent, content: EventContent) -> sqlx::Result<CalendarEvent> {
        let content = content.normalized();
        let sequence = current.sequence.saturating_add(1);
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
            self.now,
            self.now,
            self.user_id,
            current.uid
        )
        .execute(&mut *self.transaction)
        .await?;
        self.concerns_clients = true;
        Ok(CalendarEvent {
            content,
            sequence,
            updated_at: self.now,
            ..current
        })
    }

    /// Changes an event as a whole, whatever its rule was. Its repetitions may take place on the same days afterwards.
    async fn replace(&mut self, current: CalendarEvent, content: EventContent) -> sqlx::Result<CalendarEvent> {
        if !content.keeps_days_of(&current.content, self.zone) {
            self.note_shift(&current, &content);
        }
        self.update(current, content).await
    }

    /// Notes that all repetitions are as many days later as the first one.
    fn note_shift(&mut self, current: &CalendarEvent, content: &EventContent) {
        let days = days_between(current.content.dtstart, content.dtstart);
        if days != 0 {
            self.moves.push(Move {
                from: current.uid.clone(),
                to: current.uid.clone(),
                moved: Moved::All,
                days,
                is_rest_gone: false,
            });
        }
    }

    /// Removes an event and remembers that it existed, so that subscribed clients remove it as well.
    async fn remove(&mut self, uid: &str) -> sqlx::Result<()> {
        sqlx::query!(
            "INSERT INTO deleted_calendar_event (id, user_id, uid, sync_token) VALUES (?, ?, ?, ?)",
            Uuid::new_v4().to_string(),
            self.user_id,
            uid,
            change_tag(self.now)
        )
        .execute(&mut *self.transaction)
        .await?;
        sqlx::query!("DELETE FROM calendar_event WHERE user_id = ? AND uid = ?", self.user_id, uid)
            .execute(&mut *self.transaction)
            .await?;
        self.concerns_clients = true;
        Ok(())
    }

    /// Stores what is left of an event, or removes it when that is nothing.
    async fn keep(&mut self, current: CalendarEvent, rest: Option<EventContent>) -> sqlx::Result<()> {
        match rest {
            Some(content) => self.update(current, content).await.map(drop),
            None => self.remove(&current.uid).await,
        }
    }

    /// Puts the events of a group into another one, or into none.
    pub async fn move_events(&mut self, from: &str, to: Option<&str>) -> sqlx::Result<()> {
        let moved = sqlx::query!(
            "UPDATE calendar_event SET group_id = ?, updated_at = ? WHERE user_id = ? AND group_id = ?",
            to,
            self.now,
            self.user_id,
            from
        )
        .execute(&mut *self.transaction)
        .await?;
        self.concerns_clients |= moved.rows_affected() > 0;
        Ok(())
    }
}

impl Calendar {
    /// Locks the row of the user, because every calendar has exactly one of those. Locks on the events themselves could be taken in
    /// different orders and then block each other.
    pub(super) async fn begin_change<'a>(&self, user_id: &'a str) -> sqlx::Result<Change<'a>> {
        let mut transaction = self.database.begin().await?;
        let timezone = sqlx::query_scalar!("SELECT timezone FROM user WHERE id = ? FOR UPDATE", user_id)
            .fetch_one(&mut *transaction)
            .await?;
        Ok(Change {
            calendar: self.clone(),
            transaction,
            user_id,
            zone: timezone.parse().unwrap_or(Tz::UTC),
            now: Timestamp::now(),
            concerns_clients: false,
            moves: Vec::new(),
        })
    }

    pub async fn create_event(&self, user_id: &str, content: EventContent) -> Result<CalendarEvent> {
        let mut calendar = self.begin_change(user_id).await?;
        calendar.check_group(None, &content).await?;
        let event = calendar.insert(new_uid(), content).await?;
        calendar.finish().await?;
        Ok(event)
    }

    pub async fn update_event(
        &self,
        user_id: &str,
        uid: &str,
        change: impl FnOnce(EventContent) -> Result<EventContent>,
    ) -> Result<CalendarEvent> {
        let mut calendar = self.begin_change(user_id).await?;
        let current = calendar.event(uid).await?;
        let content = change(current.content.clone())?;
        calendar.check_group(Some(&current.content), &content).await?;
        let event = calendar.replace(current, content).await?;
        calendar.finish().await?;
        Ok(event)
    }

    /// Changes only some repetitions of an event. Unless those are all of them, they become an event of their own, which is returned.
    pub async fn update_occurrences(
        &self,
        user_id: &str,
        uid: &str,
        selection: Selection,
        change: impl FnOnce(EventContent) -> Result<EventContent>,
    ) -> Result<CalendarEvent> {
        let mut calendar = self.begin_change(user_id).await?;
        let current = calendar.event(uid).await?;
        let selected = current.content.select(selection, calendar.zone)?;
        let content = selected.change(change)?;
        calendar.check_group(Some(&current.content), &content).await?;
        let event = if selected.is_whole_event() {
            calendar.note_shift(&current, &content);
            calendar.update(current, content).await?
        } else {
            let rest = selected.rest();
            let (from, is_rest_gone) = (current.uid.clone(), rest.is_none());
            calendar.keep(current, rest).await?;
            let days = days_between(selection.date.and_time(NaiveTime::MIN).and_utc().into(), content.dtstart);
            let event = calendar.insert(new_uid(), content).await?;
            calendar.moves.push(Move {
                from,
                to: event.uid.clone(),
                moved: match selection.scope {
                    Scope::Following => Moved::Following(selection.date),
                    Scope::One | Scope::All => Moved::One(selection.date),
                },
                days,
                is_rest_gone,
            });
            event
        };
        calendar.finish().await?;
        Ok(event)
    }

    /// Stores an event sent by a calendar application. Returns whether it is new.
    pub async fn put_event(&self, user_id: &str, uid: &str, content: EventContent) -> Result<(CalendarEvent, bool)> {
        let mut calendar = self.begin_change(user_id).await?;
        let current = calendar.find(uid).await?;
        let is_new = current.is_none();
        let event = match current {
            Some(current) => {
                // Calendar applications know neither of these.
                let content = EventContent {
                    color: current.content.color.clone(),
                    group_id: current.content.group_id.clone(),
                    ..content
                };
                calendar.replace(current, content).await?
            }
            None => calendar.insert(uid.to_owned(), content).await?,
        };
        calendar.finish().await?;
        Ok((event, is_new))
    }

    /// Deletes an event. Succeeds as well when it is already gone.
    pub async fn delete_event(&self, user_id: &str, uid: &str) -> Result<()> {
        let mut calendar = self.begin_change(user_id).await?;
        if let Some(event) = calendar.find(uid).await? {
            calendar.remove(&event.uid).await?;
        }
        calendar.finish().await?;
        Ok(())
    }

    /// Deletes only some repetitions of an event. Succeeds as well when the event is already gone.
    pub async fn delete_occurrences(&self, user_id: &str, uid: &str, selection: Selection) -> Result<()> {
        let mut calendar = self.begin_change(user_id).await?;
        if let Some(event) = calendar.find(uid).await? {
            let rest = event.content.select(selection, calendar.zone)?.rest();
            calendar.keep(event, rest).await?;
        }
        calendar.finish().await?;
        Ok(())
    }
}
