pub mod dav;
mod event;
mod group;
mod ics;
mod recurrence;
mod subscription;

use sqlx::{MySqlConnection, MySqlPool};

use crate::{background::Background, time::Timestamp};

pub use event::{CalendarEvent, EventContent, EventStatus, Transparency};
pub use group::{CreatedGroup, Group, GroupChanges, NewGroup};
pub use ics::{ParsedEvent, free_busy_calendar, parse_time, write_calendar, zone_component};
pub use recurrence::Recurrence;
pub use subscription::{NewSubscription, Subscription};

const BASE36_DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
const BASE36: u32 = 36;

/// Stores the calendars of users.
///
/// Times are kept as clock readings in the timezone of the user, written as if they were UTC.
#[derive(Clone)]
pub struct Calendar {
    database: MySqlPool,
    background: Background,
}

impl Calendar {
    pub fn new(database: MySqlPool, background: Background) -> Self {
        Self { database, background }
    }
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
    fn change_tags_keep_the_instant() {
        let at = Timestamp::from_millis(1_767_323_045_123).unwrap();
        assert_eq!(change_tag(at), "mjwaid4z");
        assert_eq!(parse_change_tag("mjwaid4z"), Some(at));
        assert_eq!(parse_change_tag("0"), Timestamp::from_millis(0));
        assert_eq!(parse_change_tag("not a tag"), None);
    }
}
