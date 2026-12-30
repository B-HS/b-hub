use axum::{
    Router,
    extract::State,
    routing::{get, patch},
};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    access::{action, resource},
    calendar::{
        Calendar, DeletedEvent, DeletedEventFilter, EventFilter, EventOverview, GroupFilter, GroupOverview, SubscriptionFilter,
        SubscriptionOverview,
    },
    error::Result,
    extract::{Id, ListQuery, Permitted, ValidJson},
    listing::{DEFAULT_RECORDS, MAX_RECORDS},
    response::{Page, Success},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/events", get(events))
        .route("/groups", get(groups))
        .route("/subscriptions", get(subscriptions))
        .route("/subscriptions/{id}", patch(change_subscription))
        .route("/deleted-events", get(deleted_events))
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct SubscriptionSwitch {
    is_active: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SwitchedSubscription {
    id: String,
    is_active: bool,
}

async fn events(
    _: Permitted<resource::Calendar, action::Read>,
    State(calendar): State<Calendar>,
    ListQuery(filter, paging): ListQuery<EventFilter>,
) -> Result<Page<EventOverview>> {
    Ok(calendar.events_of_everybody(filter, paging).await?)
}

async fn groups(
    _: Permitted<resource::Calendar, action::Read>,
    State(calendar): State<Calendar>,
    ListQuery(filter, paging): ListQuery<GroupFilter>,
) -> Result<Page<GroupOverview>> {
    Ok(calendar.groups_of_everybody(filter, paging).await?)
}

async fn subscriptions(
    _: Permitted<resource::Calendar, action::Read>,
    State(calendar): State<Calendar>,
    ListQuery(filter, paging): ListQuery<SubscriptionFilter>,
) -> Result<Page<SubscriptionOverview>> {
    Ok(calendar.subscriptions_of_everybody(filter, paging).await?)
}

async fn change_subscription(
    _: Permitted<resource::Calendar, action::Write>,
    State(calendar): State<Calendar>,
    Id(id): Id<String>,
    ValidJson(SubscriptionSwitch { is_active }): ValidJson<SubscriptionSwitch>,
) -> Result<Success<SwitchedSubscription>> {
    calendar.turn_subscription(&id, is_active).await?;
    Ok(Success(SwitchedSubscription { id, is_active }))
}

async fn deleted_events(
    _: Permitted<resource::Calendar, action::Read>,
    State(calendar): State<Calendar>,
    ListQuery(filter, paging): ListQuery<DeletedEventFilter, MAX_RECORDS, DEFAULT_RECORDS>,
) -> Result<Page<DeletedEvent>> {
    Ok(calendar.deleted_events(filter, paging).await?)
}
