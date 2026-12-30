use axum::extract::{FromRequestParts, State};
use serde::Serialize;

use crate::{
    AppState, PublicUrl,
    calendar::{Calendar, NewSubscription, Subscription, SubscriptionChanges},
    error::Result,
    extract::{CurrentUser, JsonBytes, ValidJson},
    public_url::CaldavUrl,
    response::Success,
    time::Timestamp,
};

/// The secret addresses of a calendar, which only its owner sees.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionAddresses {
    token: String,
    ics_token: String,
    name: Option<String>,
    caldav_url: String,
    ics_url: String,
    is_active: bool,
    last_accessed_at: Option<Timestamp>,
    created_at: Timestamp,
}

/// Where the calendars are.
#[derive(FromRequestParts)]
#[from_request(state(AppState))]
pub struct Servers {
    #[from_request(via(State))]
    public_url: PublicUrl,
    #[from_request(via(State))]
    caldav_url: CaldavUrl,
}

impl Servers {
    fn show(&self, subscription: Subscription) -> Success<SubscriptionAddresses> {
        Success(SubscriptionAddresses {
            caldav_url: self.caldav_url.calendar(&subscription.token),
            ics_url: self.public_url.to(&format!("/api/calendar/{}", subscription.ics_token)),
            token: subscription.token,
            ics_token: subscription.ics_token,
            name: subscription.name,
            is_active: subscription.is_active,
            last_accessed_at: subscription.last_accessed_at,
            created_at: subscription.created_at,
        })
    }
}

pub async fn show(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    servers: Servers,
) -> Result<Success<SubscriptionAddresses>> {
    let subscription = calendar.subscription(&user.id).await?;
    Ok(servers.show(subscription))
}

/// Clients may leave out the body, in which case the calendar gets a default name.
pub async fn create(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    servers: Servers,
    JsonBytes(body): JsonBytes,
) -> Result<Success<SubscriptionAddresses>> {
    let new: NewSubscription = serde_json::from_slice(&body).unwrap_or_default();
    let subscription = calendar.subscribe(&user.id, new).await?;
    Ok(servers.show(subscription))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    servers: Servers,
    ValidJson(changes): ValidJson<SubscriptionChanges>,
) -> Result<Success<SubscriptionAddresses>> {
    let subscription = calendar.change_subscription(&user.id, changes).await?;
    Ok(servers.show(subscription))
}

pub async fn replace_token(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    servers: Servers,
) -> Result<Success<SubscriptionAddresses>> {
    let subscription = calendar.replace_token(&user.id).await?;
    Ok(servers.show(subscription))
}

pub async fn replace_ics_token(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    servers: Servers,
) -> Result<Success<SubscriptionAddresses>> {
    let subscription = calendar.replace_ics_token(&user.id).await?;
    Ok(servers.show(subscription))
}
