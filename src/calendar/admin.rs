//! What administrators see of the calendars of all users. Notes, places and secret addresses are left out.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{Calendar, EventStatus, Schedule, is_storable};
use crate::{
    error::{AppError, Result},
    listing::{Listing, MAX_LIMIT, Order, Paging, Until, default_limit, first_page},
    response::Page,
    time::Timestamp,
    token,
};

/// Records of deleted events are read in bulk.
const MAX_RECORDS: u32 = 200;
const DEFAULT_RECORDS: u32 = 30;

const fn default_records() -> u32 {
    DEFAULT_RECORDS
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct EventFilter {
    q: Option<String>,
    user_id: Option<String>,
    group_id: Option<String>,
    status: Option<EventStatus>,
    /// Clock readings of the owner like the times of events, so requests write days without a timezone.
    #[garde(inner(custom(is_storable)))]
    from: Option<Timestamp>,
    #[garde(inner(custom(is_storable)))]
    to: Option<Until>,
    #[serde(default)]
    order: Order,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct GroupFilter {
    q: Option<String>,
    user_id: Option<String>,
    #[serde(default)]
    order: Order,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct SubscriptionFilter {
    q: Option<String>,
    user_id: Option<String>,
    is_active: Option<bool>,
    #[serde(default)]
    order: Order,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct DeletedEventFilter {
    q: Option<String>,
    user_id: Option<String>,
    /// Instants, unlike those of events.
    #[garde(inner(custom(is_storable)))]
    from: Option<Timestamp>,
    #[garde(inner(custom(is_storable)))]
    to: Option<Until>,
    #[serde(default)]
    order: Order,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_records")]
    #[garde(range(min = 1, max = MAX_RECORDS))]
    limit: u32,
}

#[derive(FromRow)]
struct EventRow {
    uid: String,
    user_id: String,
    user_email: Option<String>,
    timezone: Option<String>,
    title: String,
    starts_at: Timestamp,
    ends_at: Timestamp,
    is_all_day: bool,
    status: Option<EventStatus>,
    is_recurring: bool,
    group_id: Option<String>,
    group_name: Option<String>,
    group_color: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

/// An event with its times as the clocks of its owner show them.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventOverview {
    uid: String,
    user_id: String,
    user_email: Option<String>,
    timezone: Option<String>,
    title: String,
    #[serde(flatten)]
    schedule: Schedule,
    is_all_day: bool,
    status: Option<String>,
    is_recurring: bool,
    group_id: Option<String>,
    group_name: Option<String>,
    group_color: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupOverview {
    id: String,
    user_id: String,
    user_email: Option<String>,
    name: String,
    color: String,
    sort_order: i32,
    is_visible: bool,
    event_count: i64,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionOverview {
    id: String,
    user_id: String,
    user_email: Option<String>,
    name: Option<String>,
    is_active: bool,
    last_accessed_at: Option<Timestamp>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

/// Explains why an event disappeared from the applications that show the calendar.
#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedEvent {
    uid: String,
    user_id: String,
    user_email: Option<String>,
    deleted_at: Timestamp,
}

impl From<EventRow> for EventOverview {
    fn from(row: EventRow) -> Self {
        Self {
            uid: row.uid,
            user_id: row.user_id,
            user_email: row.user_email,
            timezone: row.timezone,
            title: row.title,
            schedule: Schedule::new(row.starts_at, row.ends_at, row.is_all_day),
            is_all_day: row.is_all_day,
            status: row.status.map(EventStatus::in_lowercase),
            is_recurring: row.is_recurring,
            group_id: row.group_id,
            group_name: row.group_name,
            group_color: row.group_color,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

impl Calendar {
    pub async fn events_of_everybody(&self, filter: EventFilter) -> sqlx::Result<Page<EventOverview>> {
        let listing = Listing {
            columns: "calendar_event.uid, calendar_event.user_id, user.email AS user_email, user.timezone, calendar_event.summary AS title, \
                      calendar_event.dtstart AS starts_at, calendar_event.dtend AS ends_at, calendar_event.is_all_day, \
                      calendar_event.status, calendar_event.rrule IS NOT NULL AS is_recurring, calendar_event.group_id, \
                      calendar_group.name AS group_name, calendar_group.color AS group_color, calendar_event.created_at, \
                      calendar_event.updated_at",
            from: "calendar_event LEFT JOIN user ON user.id = calendar_event.user_id \
                   LEFT JOIN calendar_group ON calendar_group.id = calendar_event.group_id",
            order: &filter.order.by("calendar_event.dtstart", "calendar_event.id"),
        };
        let page: Page<EventRow> = listing
            .page(&self.database, Paging::new(filter.page, filter.limit), |events| {
                events.contains(&["calendar_event.summary"], filter.q.as_deref());
                events.equals("calendar_event.user_id", filter.user_id.clone());
                events.equals("calendar_event.group_id", filter.group_id.clone());
                events.equals("calendar_event.status", filter.status);
                events.between("calendar_event.dtstart", filter.from, filter.to.map(Timestamp::from));
            })
            .await?;
        Ok(Page {
            items: page.items.into_iter().map(EventOverview::from).collect(),
            page: page.page,
            limit: page.limit,
            total: page.total,
        })
    }

    pub async fn groups_of_everybody(&self, filter: GroupFilter) -> sqlx::Result<Page<GroupOverview>> {
        let listing = Listing {
            columns: "calendar_group.id, calendar_group.user_id, user.email AS user_email, calendar_group.name, calendar_group.color, \
                      calendar_group.sort_order, calendar_group.is_visible, calendar_group.created_at, calendar_group.updated_at, \
                      (SELECT COUNT(*) FROM calendar_event WHERE calendar_event.group_id = calendar_group.id) AS event_count",
            from: "calendar_group LEFT JOIN user ON user.id = calendar_group.user_id",
            order: &filter.order.by("calendar_group.created_at", "calendar_group.id"),
        };
        listing
            .page(&self.database, Paging::new(filter.page, filter.limit), |groups| {
                groups.contains(&["calendar_group.name"], filter.q.as_deref());
                groups.equals("calendar_group.user_id", filter.user_id.clone());
            })
            .await
    }

    pub async fn subscriptions_of_everybody(&self, filter: SubscriptionFilter) -> sqlx::Result<Page<SubscriptionOverview>> {
        let listing = Listing {
            columns: "calendar_subscription.id, calendar_subscription.user_id, user.email AS user_email, calendar_subscription.name, \
                      calendar_subscription.is_active, calendar_subscription.last_accessed_at, calendar_subscription.created_at, \
                      calendar_subscription.updated_at",
            from: "calendar_subscription LEFT JOIN user ON user.id = calendar_subscription.user_id",
            order: &filter.order.by("calendar_subscription.created_at", "calendar_subscription.id"),
        };
        listing
            .page(&self.database, Paging::new(filter.page, filter.limit), |subscriptions| {
                // Most subscriptions have the same name.
                subscriptions.contains(&["calendar_subscription.name", "user.email"], filter.q.as_deref());
                subscriptions.equals("calendar_subscription.user_id", filter.user_id.clone());
                subscriptions.equals("calendar_subscription.is_active", filter.is_active);
            })
            .await
    }

    pub async fn deleted_events(&self, filter: DeletedEventFilter) -> sqlx::Result<Page<DeletedEvent>> {
        let listing = Listing {
            columns: "deleted_calendar_event.uid, deleted_calendar_event.user_id, user.email AS user_email, \
                      deleted_calendar_event.deleted_at",
            from: "deleted_calendar_event LEFT JOIN user ON user.id = deleted_calendar_event.user_id",
            order: &filter.order.by("deleted_calendar_event.deleted_at", "deleted_calendar_event.id"),
        };
        listing
            .page(&self.database, Paging::new(filter.page, filter.limit), |events| {
                events.contains(&["deleted_calendar_event.uid"], filter.q.as_deref());
                events.equals("deleted_calendar_event.user_id", filter.user_id.clone());
                events.between("deleted_calendar_event.deleted_at", filter.from, filter.to.map(Timestamp::from));
            })
            .await
    }

    /// Turns the addresses of a calendar off or on again. Turning them on creates new ones, because the old ones may be the reason
    /// why they were turned off. Those of a calendar that is on already keep working.
    pub async fn turn_subscription(&self, id: &str, is_active: bool) -> Result<()> {
        let now = Timestamp::now();
        let updated = if is_active {
            sqlx::query!(
                "
                UPDATE calendar_subscription
                SET token = IF(is_active, token, ?), ics_token = IF(is_active, ics_token, ?), is_active = TRUE, updated_at = ?
                WHERE id = ?
                ",
                token::generate(),
                token::generate(),
                now,
                id
            )
            .execute(&self.database)
            .await?
        } else {
            sqlx::query!(
                "UPDATE calendar_subscription SET is_active = FALSE, updated_at = ? WHERE id = ?",
                now,
                id
            )
            .execute(&self.database)
            .await?
        };
        if updated.rows_affected() == 0 {
            return Err(AppError::CalendarSubscriptionNotFound);
        }
        Ok(())
    }
}
