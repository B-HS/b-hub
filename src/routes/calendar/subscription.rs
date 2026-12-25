use axum::extract::State;
use serde::Serialize;

use crate::{
    PublicUrl,
    calendar::{Calendar, NewSubscription, Subscription},
    error::Result,
    extract::{CurrentUser, JsonBytes},
    public_url::CaldavUrl,
    response::Success,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionAddresses {
    token: String,
    ics_token: String,
    name: Option<String>,
    caldav_url: String,
    ics_url: String,
}

#[derive(Serialize)]
pub struct Token {
    token: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IcsToken {
    ics_token: String,
}

impl SubscriptionAddresses {
    fn new(subscription: Subscription, public_url: &PublicUrl, caldav_url: &CaldavUrl) -> Self {
        Self {
            caldav_url: caldav_url.calendar(&subscription.token),
            ics_url: public_url.to(&format!("/api/calendar/{}", subscription.ics_token)),
            token: subscription.token,
            ics_token: subscription.ics_token,
            name: subscription.name,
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

pub async fn replace_token(CurrentUser(user): CurrentUser, State(calendar): State<Calendar>) -> Result<Success<Token>> {
    let token = calendar.replace_token(&user.id).await?;
    Ok(Success(Token { token }))
}

pub async fn replace_ics_token(CurrentUser(user): CurrentUser, State(calendar): State<Calendar>) -> Result<Success<IcsToken>> {
    let ics_token = calendar.replace_ics_token(&user.id).await?;
    Ok(Success(IcsToken { ics_token }))
}
