mod admin;
mod change;
pub mod dav;
mod event;
mod group;
mod ics;
mod occurrence;
mod recurrence;
mod search;
mod subscription;

use std::{ops::RangeInclusive, sync::Arc};

use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;
use sqlx::{MySqlConnection, MySqlPool};
use tokio::sync::broadcast;

use crate::{background::Background, extract::Reason, time::Timestamp};

pub use admin::{
    DeletedEvent, DeletedEventFilter, EventFilter, EventOverview, GroupFilter, GroupOverview, SubscriptionFilter, SubscriptionOverview,
};
pub use change::{Move, Moved};
pub use event::{CalendarEvent, EventContent, EventStatus, Schedule, Transparency};
pub use group::{CreatedGroup, Group, GroupChanges, GroupChoice, GroupOrder, NewGroup};
pub use ics::{ParsedEvent, free_busy_calendar, parse_time, write_calendar, zone_component};
pub use occurrence::{Scope, Selection};
pub use recurrence::Recurrence;
pub use search::{EventSearch, FoundEvent};
pub use subscription::{NewSubscription, Subscription, SubscriptionChanges};

const BASE36_DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
const BASE36: u32 = 36;
/// Whoever is slower than this many changes only gets to know that there were some.
const MAX_WAITING: usize = 64;
/// What the columns for dates can hold. Requests may name any other year as well.
const YEARS: RangeInclusive<i32> = 0..=9999;
const FIRST_TIME: DateTime<Utc> = NaiveDate::from_ymd_opt(*YEARS.start(), 1, 1)
    .expect("every year begins")
    .and_time(NaiveTime::MIN)
    .and_utc();
const LAST_TIME: DateTime<Utc> = NaiveDate::from_ymd_opt(*YEARS.end(), 12, 31)
    .expect("every year ends")
    .and_hms_opt(23, 59, 59)
    .expect("every day has this time")
    .and_utc();

/// Stores the calendars of users.
///
/// Times are kept as clock readings in the timezone of the user, written as if they were UTC.
#[derive(Clone)]
pub struct Calendar {
    database: MySqlPool,
    background: Background,
    /// Tells whose calendar is different now.
    changes: broadcast::Sender<Arc<str>>,
}

impl Calendar {
    /// Everybody whose calendar changes from now on.
    pub fn changes(&self) -> broadcast::Receiver<Arc<str>> {
        self.changes.subscribe()
    }

    pub fn new(database: MySqlPool, background: Background) -> Self {
        let changes = broadcast::Sender::new(MAX_WAITING);
        Self {
            database,
            background,
            changes,
        }
    }
}

/// A rule for dates that go to the database.
pub fn is_storable_date(date: &NaiveDate, (): &()) -> garde::Result {
    if YEARS.contains(&date.year()) {
        Ok(())
    } else {
        Err(Reason::OutOfRange.into())
    }
}

/// The same rule for times.
fn is_storable<T: Copy + Into<Timestamp>>(time: &T, (): &()) -> garde::Result {
    let time: Timestamp = (*time).into();
    is_storable_date(&time.utc().date_naive(), &())
}

/// The closest time that can be stored, for the ends of rules. No event can take place beyond it either.
fn closest_storable(time: Timestamp) -> Timestamp {
    time.clamp(FIRST_TIME.into(), LAST_TIME.into())
}

/// What the clocks of a timezone show at an instant.
fn clock_reading(instant: Timestamp, zone: Tz) -> Timestamp {
    instant.utc().with_timezone(&zone).naive_local().and_utc().into()
}

/// Writes an instant in the compact form that calendar clients use to detect changes.
fn change_tag(at: Timestamp) -> String {
    let mut rest = at.millis().unsigned_abs();
    let mut digits = Vec::new();
    loop {
        let digit = usize::try_from(rest % u64::from(BASE36)).expect("the remainder is small");
        digits.push(char::from(BASE36_DIGITS[digit]));
        rest /= u64::from(BASE36);
        if rest == 0 {
            return digits.into_iter().rev().collect();
        }
    }
}

fn parse_change_tag(tag: &str) -> Option<Timestamp> {
    Timestamp::from_millis(i64::from_str_radix(tag, BASE36).ok()?)
}

/// Tells subscribed clients that the calendar has changed.
async fn mark_changed(connection: &mut MySqlConnection, user_id: &str, tag: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE calendar_subscription SET ctag = ?, updated_at = ? WHERE user_id = ?",
        tag,
        Timestamp::now(),
        user_id
    )
    .execute(connection)
    .await
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_closest_time_that_can_be_stored() {
        let at = |text: &str| text.parse::<Timestamp>().unwrap();
        for (time, closest) in [
            ("9999-12-31T23:59:59Z", "9999-12-31T23:59:59Z"),
            ("2026-05-04T09:00:00Z", "2026-05-04T09:00:00Z"),
            ("0000-01-01", "0000-01-01"),
        ] {
            assert_eq!(closest_storable(at(time)), at(closest), "{time}");
        }
        for (year, closest) in [(10_000, "9999-12-31T23:59:59Z"), (-1, "0000-01-01")] {
            let beyond = NaiveDate::from_ymd_opt(year, 1, 1).unwrap().and_time(NaiveTime::MIN).and_utc();
            assert_eq!(closest_storable(beyond.into()), at(closest), "{year}");
        }
    }

    #[test]
    fn change_tags_keep_the_instant() {
        let at = Timestamp::from_millis(1_767_323_045_123).unwrap();
        assert_eq!(change_tag(at), "mjwaid4z");
        assert_eq!(parse_change_tag("mjwaid4z"), Some(at));
        assert_eq!(parse_change_tag("0"), Timestamp::from_millis(0));
        assert_eq!(parse_change_tag("not a tag"), None);
    }
}
