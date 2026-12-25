use chrono::NaiveDate;
use chrono_tz::Tz;
use garde::Validate;
use serde::Deserialize;

use super::{
    Calendar, CalendarEvent, EventContent, GroupChoice, clock_reading,
    event::{EventRow, into_events},
    group::find_group,
    is_storable,
};
use crate::{
    error::{AppError, Result},
    listing::{Listing, Order, Paging, Until, default_limit, first_page},
    response::Page,
    time::Timestamp,
};

/// Applications that need all events of a user ask for many at once.
const MAX_LIMIT: u32 = 500;
/// Repeating events have no end that the database could compare with.
const LAST_END: &str = "IF(rrule IS NULL, dtend, TIMESTAMP '9999-12-31 23:59:59')";

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum EventSort {
    #[default]
    Start,
    Created,
    Updated,
}

impl EventSort {
    fn column(self) -> &'static str {
        match self {
            Self::Start => "dtstart",
            Self::Created => "created_at",
            Self::Updated => "updated_at",
        }
    }
}

/// Which events of a user to list. Unlike the calendar itself, this has no longest period.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct EventSearch {
    #[garde(inner(length(chars, max = 100)))]
    q: Option<String>,
    group_id: Option<GroupChoice>,
    /// Clock readings of the user like the times of events, so requests write days without a timezone.
    #[garde(inner(custom(is_storable)))]
    from: Option<Timestamp>,
    #[garde(inner(custom(is_storable)))]
    to: Option<Until>,
    is_recurring: Option<bool>,
    #[serde(default)]
    sort: EventSort,
    #[serde(default)]
    order: Order,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

/// An event as it is stored, with all of its repetitions.
pub struct FoundEvent {
    pub event: CalendarEvent,
    /// The next day on which it begins.
    pub next_occurrence: Option<NaiveDate>,
}

impl EventContent {
    /// Finds the next day on which the event begins. What lasts all day still counts on that day.
    fn next_day(&self, now: Timestamp, zone: Tz) -> Option<NaiveDate> {
        let day = |time: Timestamp| time.utc().date_naive();
        let is_ahead = |start: &Timestamp| if self.is_all_day { day(*start) >= day(now) } else { *start >= now };
        self.starts(zone).find(is_ahead).map(day)
    }
}

impl Calendar {
    pub async fn search_events(&self, user_id: &str, search: EventSearch) -> Result<Page<FoundEvent>> {
        let (from, to) = (search.from, search.to.map(Timestamp::from));
        if from.zip(to).is_some_and(|(from, to)| from > to) {
            return Err(AppError::CalendarInvalidDateRange);
        }
        let group_id = match &search.group_id {
            Some(GroupChoice::Group(id)) => Some(find_group(&self.database, user_id, id).await?),
            _ => None,
        };
        let zone = self.zone(user_id).await?;

        // Only the rule of an event tells whether it takes place in a period, so then the page is taken from all events that might.
        let paging = Paging::new(search.page, search.limit);
        let has_period = from.is_some() || to.is_some();
        let fetched = if has_period { Paging::new(first_page(), u32::MAX) } else { paging };
        let listing = Listing {
            columns: "*",
            from: "calendar_event",
            order: &search.order.by(search.sort.column(), "id"),
        };
        let (rows, mut total): (Vec<EventRow>, _) = listing
            .fetch(&self.database, fetched, |events| {
                events.equals("user_id", Some(user_id.to_owned()));
                events.contains(&["summary", "description", "location"], search.q.as_deref());
                events.equals("group_id", group_id.clone());
                events.when(search.group_id == Some(GroupChoice::None), "group_id IS NULL");
                events.when(search.is_recurring == Some(true), "rrule IS NOT NULL");
                events.when(search.is_recurring == Some(false), "rrule IS NULL");
                events.between("dtstart", None, to);
                events.between(LAST_END, from, None);
            })
            .await?;
        let mut events = into_events(rows);
        if has_period {
            events
                .retain(|CalendarEvent { content, .. }| content.rrule.is_none() || content.starts_during(from, to, zone).next().is_some());
            total = i64::try_from(events.len()).unwrap_or(i64::MAX);
            let skipped = usize::try_from(paging.offset()).unwrap_or(usize::MAX);
            events = events.into_iter().skip(skipped).take(paging.size as usize).collect();
        }

        let now = clock_reading(Timestamp::now(), zone);
        let describe = |event: CalendarEvent| FoundEvent {
            next_occurrence: event.content.next_day(now, zone),
            event,
        };
        Ok(Page {
            items: events.into_iter().map(describe).collect(),
            page: paging.page,
            limit: paging.size,
            total,
        })
    }
}
