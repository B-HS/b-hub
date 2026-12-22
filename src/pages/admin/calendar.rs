use axum::{
    Router,
    extract::{Path, State},
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    pages::{
        admin::identity::{short_id, user_link},
        format::{masked, mono, or_dash, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, finish},
        widgets::{Field, NO_DATA, Tone, badge, cell, column, filter_bar, pagination, switch, table},
    },
    time::Timestamp,
};

const EVENTS: &str = "/admin/calendar/events";
const GROUPS: &str = "/admin/calendar/groups";
const SUBSCRIPTIONS: &str = "/admin/calendar/subscriptions";
const DELETED: &str = "/admin/calendar/deleted";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/calendar/events", get(events))
        .route("/calendar/groups", get(groups))
        .route("/calendar/subscriptions", get(subscriptions))
        .route("/calendar/subscriptions/{id}/revoke", post(revoke))
        .route("/calendar/deleted", get(deleted_events))
}

/// Links to the owner of something, whose account may be gone.
fn owner(id: &str, email: Option<&String>) -> Html {
    user_link(id, email.map_or(id, String::as_str))
}

#[derive(FromRow)]
struct GroupRow {
    id: String,
    user_id: String,
    user_email: Option<String>,
    name: String,
    color: String,
    sort_order: i32,
    is_visible: bool,
    created_at: Timestamp,
}

async fn groups(AdminPage(page, ..): AdminPage<resource::Calendar, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let paging = page.filters.paging(20, 100);
    let listing = Listing {
        columns: "calendar_group.id, calendar_group.user_id, user.email AS user_email, calendar_group.name, calendar_group.color, \
                  calendar_group.sort_order, calendar_group.is_visible, calendar_group.created_at",
        from: "calendar_group LEFT JOIN user ON user.id = calendar_group.user_id",
        order: "calendar_group.created_at DESC",
    };
    let (groups, total): (Vec<GroupRow>, _) = listing.fetch(&database, paging, |_| {}).await?;
    let content = html! {
        (table(
            &[
                column("ID"),
                column("User"),
                column("Name"),
                column("Color"),
                column("Order").class("num"),
                column("Visible"),
                column("Created").class("nowrap"),
            ],
            groups.iter().map(|group| [
                mono(short_id(&group.id)),
                owner(&group.user_id, group.user_email.as_ref()),
                cell(&group.name),
                color(&group.color),
                cell(group.sort_order),
                if group.is_visible { badge(Tone::Success, "visible") } else { badge(Tone::Muted, "hidden") },
                cell(time(group.created_at)),
            ]),
            NO_DATA,
        ))
        (pagination(GROUPS, &page.filters, &[], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Calendar Groups",
            subtitle: "달력 그룹",
            path: GROUPS,
            ..Heading::default()
        },
        &content,
    ))
}

/// Shows a color with its name.
pub fn color(color: &str) -> Html {
    let is_hex = color
        .strip_prefix('#')
        .is_some_and(|digits| (3..=8).contains(&digits.len()) && digits.bytes().all(|digit| digit.is_ascii_hexdigit()));
    html! {
        span.inline-hstack {
            @if is_hex { span.color-dot style={ "background:" (color) } {} }
            (mono(color))
        }
    }
}

#[derive(FromRow)]
struct EventRow {
    user_id: String,
    user_email: Option<String>,
    summary: String,
    starts_at: Timestamp,
    ends_at: Timestamp,
    is_all_day: bool,
    status: Option<String>,
    group_name: Option<String>,
}

async fn events(AdminPage(page, ..): AdminPage<resource::Calendar, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "calendar_event.user_id, user.email AS user_email, calendar_event.summary, calendar_event.dtstart AS starts_at, \
                  calendar_event.dtend AS ends_at, calendar_event.is_all_day, calendar_event.status, calendar_group.name AS group_name",
        from: "calendar_event LEFT JOIN user ON user.id = calendar_event.user_id \
               LEFT JOIN calendar_group ON calendar_group.id = calendar_event.group_id",
        order: "calendar_event.dtstart DESC",
    };
    let (events, total): (Vec<EventRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["calendar_event.summary"], filters.text("q"));
            conditions.equals("calendar_event.user_id", filters.text("userId").map(str::to_owned));
            conditions.between("calendar_event.dtstart", filters.since("from"), filters.until("to"));
        })
        .await?;
    let content = html! {
        (filter_bar(EVENTS, filters, &[
            Field::Text { name: "q", label: "Summary 검색", hint: "" },
            Field::Text { name: "userId", label: "User ID", hint: "" },
            Field::Date { name: "from", label: "From" },
            Field::Date { name: "to", label: "To" },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("User"),
                column("Summary").class("truncate"),
                column("Start").class("nowrap"),
                column("End").class("nowrap"),
                column("All day"),
                column("Group"),
                column("Status"),
            ],
            events.iter().map(|event| [
                owner(&event.user_id, event.user_email.as_ref()),
                cell(&event.summary),
                cell(time(event.starts_at)),
                cell(time(event.ends_at)),
                cell(if event.is_all_day { "yes" } else { "-" }),
                or_dash(event.group_name.as_ref()),
                event_status(event.status.as_deref()),
            ]),
            NO_DATA,
        ))
        (pagination(EVENTS, filters, &["q", "userId", "from", "to"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Calendar Events",
            subtitle: "달력 이벤트",
            path: EVENTS,
            ..Heading::default()
        },
        &content,
    ))
}

fn event_status(status: Option<&str>) -> Html {
    let tone = match status {
        Some("CANCELLED") => Tone::Destructive,
        Some("TENTATIVE") => Tone::Outline,
        _ => Tone::Secondary,
    };
    badge(tone, or_dash(status))
}

#[derive(FromRow)]
struct SubscriptionRow {
    id: String,
    user_id: String,
    user_email: Option<String>,
    token: String,
    name: Option<String>,
    is_active: bool,
    last_accessed_at: Option<Timestamp>,
    ctag: String,
    created_at: Timestamp,
}

async fn subscriptions(
    AdminPage(page, ..): AdminPage<resource::Calendar, action::Read>,
    State(database): State<MySqlPool>,
) -> Result<Response> {
    let paging = page.filters.paging(20, 100);
    let listing = Listing {
        columns: "calendar_subscription.id, calendar_subscription.user_id, user.email AS user_email, calendar_subscription.token, \
                  calendar_subscription.name, calendar_subscription.is_active, calendar_subscription.last_accessed_at, \
                  calendar_subscription.ctag, calendar_subscription.created_at",
        from: "calendar_subscription LEFT JOIN user ON user.id = calendar_subscription.user_id",
        order: "calendar_subscription.created_at DESC",
    };
    let (subscriptions, total): (Vec<SubscriptionRow>, _) = listing.fetch(&database, paging, |_| {}).await?;
    let content = html! {
        (table(
            &[
                column("User"),
                column("Name"),
                column("Token"),
                column("Active"),
                column("Last access").class("nowrap"),
                column("CTag"),
                column("Created").class("nowrap"),
                column(""),
            ],
            subscriptions.iter().map(|subscription| [
                owner(&subscription.user_id, subscription.user_email.as_ref()),
                or_dash(subscription.name.as_ref()),
                mono(masked(&subscription.token)),
                switch(subscription.is_active, "active", "revoked"),
                cell(time(subscription.last_accessed_at)),
                mono(&subscription.ctag),
                cell(time(subscription.created_at)),
                if subscription.is_active {
                    page.action(&Action {
                        path: format!("{SUBSCRIPTIONS}/{}/revoke", subscription.id),
                        label: "취소",
                        is_destructive: true,
                        return_to: Some(SUBSCRIPTIONS),
                        ..Action::default()
                    })
                } else {
                    html! { span.mono.text-muted { "—" } }
                },
            ]),
            NO_DATA,
        ))
        (pagination(SUBSCRIPTIONS, &page.filters, &[], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Calendar Subscriptions",
            subtitle: "달력 외부 구독 토큰",
            path: SUBSCRIPTIONS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn revoke(
    _: AdminPage<resource::Calendar, action::Write>,
    State(database): State<MySqlPool>,
    Path(id): Path<String>,
    _: Form,
) -> Result<Response> {
    sqlx::query!(
        "UPDATE calendar_subscription SET is_active = FALSE, updated_at = ? WHERE id = ?",
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(finish(SUBSCRIPTIONS, Ok(())))
}

#[derive(FromRow)]
struct DeletedEventRow {
    user_id: String,
    user_email: Option<String>,
    uid: String,
    sync_token: String,
    deleted_at: Timestamp,
}

async fn deleted_events(
    AdminPage(page, ..): AdminPage<resource::Calendar, action::Read>,
    State(database): State<MySqlPool>,
) -> Result<Response> {
    let paging = page.filters.paging(30, 200);
    let listing = Listing {
        columns: "deleted_calendar_event.user_id, user.email AS user_email, deleted_calendar_event.uid, \
                  deleted_calendar_event.sync_token, deleted_calendar_event.deleted_at",
        from: "deleted_calendar_event LEFT JOIN user ON user.id = deleted_calendar_event.user_id",
        order: "deleted_calendar_event.deleted_at DESC",
    };
    let (events, total): (Vec<DeletedEventRow>, _) = listing.fetch(&database, paging, |_| {}).await?;
    let content = html! {
        (table(
            &[column("User"), column("UID").class("truncate"), column("Sync token"), column("Deleted").class("nowrap")],
            events.iter().map(|event| [
                owner(&event.user_id, event.user_email.as_ref()),
                mono(&event.uid),
                mono(short_id(&event.sync_token)),
                cell(time(event.deleted_at)),
            ]),
            NO_DATA,
        ))
        (pagination(DELETED, &page.filters, &[], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Calendar Tombstones",
            subtitle: "삭제된 이벤트 추적 (sync token용)",
            path: DELETED,
            ..Heading::default()
        },
        &content,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_shows_colors_that_are_safe() {
        assert!(color("#3b82f6").into_string().contains("style=\"background:#3b82f6\""));
        for unsafe_color in ["red", "#12", "#fff;position:fixed", "url(x)"] {
            assert!(!color(unsafe_color).into_string().contains("style"), "{unsafe_color}");
        }
    }
}
