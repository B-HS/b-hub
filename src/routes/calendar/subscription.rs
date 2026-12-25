use axum::extract::State;
use serde::Serialize;

use crate::{
    PublicUrl,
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

impl SubscriptionAddresses {
    fn new(subscription: Subscription, public_url: &PublicUrl, caldav_url: &CaldavUrl) -> Self {
        Self {
            caldav_url: caldav_url.calendar(&subscription.token),
            ics_url: public_url.to(&format!("/api/calendar/{}", subscription.ics_token)),
            token: subscription.token,
            ics_token: subscription.ics_token,
            name: subscription.name,
            is_active: subscription.is_active,
            last_accessed_at: subscription.last_accessed_at,
            created_at: subscription.created_at,
        }
    }
}

pub async fn show(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    State(public_url): State<PublicUrl>,
    State(caldav_url): State<CaldavUrl>,
) -> Result<Success<SubscriptionAddresses>> {
    let subscription = calendar.subscription(&user.id).await?;
    Ok(Success(SubscriptionAddresses::new(subscription, &public_url, &caldav_url)))
}

/// Clients may leave out the body, in which case the calendar gets a default name.
pub async fn create(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    State(public_url): State<PublicUrl>,
    State(caldav_url): State<CaldavUrl>,
    JsonBytes(body): JsonBytes,
) -> Result<Success<SubscriptionAddresses>> {
    let new: NewSubscription = serde_json::from_slice(&body).unwrap_or_default();
    let subscription = calendar.subscribe(&user.id, new).await?;
    Ok(Success(SubscriptionAddresses::new(subscription, &public_url, &caldav_url)))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    State(public_url): State<PublicUrl>,
    State(caldav_url): State<CaldavUrl>,
    ValidJson(changes): ValidJson<SubscriptionChanges>,
) -> Result<Success<SubscriptionAddresses>> {
    let subscription = calendar.change_subscription(&user.id, changes).await?;
    Ok(Success(SubscriptionAddresses::new(subscription, &public_url, &caldav_url)))
}

pub async fn replace_token(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    State(public_url): State<PublicUrl>,
    State(caldav_url): State<CaldavUrl>,
) -> Result<Success<SubscriptionAddresses>> {
    let subscription = calendar.replace_token(&user.id).await?;
    Ok(Success(SubscriptionAddresses::new(subscription, &public_url, &caldav_url)))
}

pub async fn replace_ics_token(
    CurrentUser(user): CurrentUser,
    State(calendar): State<Calendar>,
    State(public_url): State<PublicUrl>,
    State(caldav_url): State<CaldavUrl>,
) -> Result<Success<SubscriptionAddresses>> {
    let subscription = calendar.replace_ics_token(&user.id).await?;
    Ok(Success(SubscriptionAddresses::new(subscription, &public_url, &caldav_url)))
}
