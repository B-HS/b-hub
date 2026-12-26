use axum::extract::State;
use serde::Serialize;

use super::{request::Body, visitor::Visitor};
use crate::{
    response::Success,
    trip::{Result, Trip, Welcomed},
};

type Answer<T> = Result<Success<T>>;

#[derive(Serialize)]
pub struct AcceptedInvites {
    accepted: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingInvites {
    is_waiting: bool,
}

/// Lets somebody in who has agreed to the terms, together with the invitations that they came for.
pub async fn welcome(State(trip): State<Trip>, visitor: Visitor, body: Body) -> Answer<Welcomed> {
    let welcomed = trip.welcome_user(&visitor.id, &body.read()?).await?;
    // The list of trips asks for them again.
    if let Err(error) = trip.accept_invites(&visitor.id).await {
        tracing::warn!(?error, "the invitations of a new user could not be accepted");
    }
    Ok(Success(welcomed))
}

pub async fn accept_invites(State(trip): State<Trip>, visitor: Visitor) -> Answer<AcceptedInvites> {
    let accepted = trip.accept_invites(&visitor.id).await?;
    Ok(Success(AcceptedInvites { accepted }))
}

pub async fn waiting_invites(State(trip): State<Trip>, visitor: Visitor) -> Answer<WaitingInvites> {
    let is_waiting = trip.has_waiting_invite(&visitor.id).await?;
    Ok(Success(WaitingInvites { is_waiting }))
}
