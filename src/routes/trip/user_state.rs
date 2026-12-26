use axum::extract::State;
use serde::Serialize;

use super::{
    request::{Body, Ids},
    visitor::{TripUser, Visitor},
};
use crate::{
    response::Success,
    trip::{Fields, Level, Result, Trip, TripId, UserState, uuid},
};

const MAX_MEMO_LENGTH: usize = 4000;

type Answer<T> = Result<Success<T>>;

#[derive(Serialize)]
pub struct Check {
    id: String,
    checked: bool,
}

#[derive(Serialize)]
pub struct Memo {
    id: String,
    content: String,
}

pub async fn show(State(trip): State<Trip>, visitor: Visitor, Ids(id): Ids<String>) -> Answer<UserState> {
    trip.authorize(&id, &visitor.id, Level::View).await?;
    trip.user_state(&id, &visitor.id).await.map(Success)
}

pub async fn check_schedule_item(
    State(trip): State<Trip>,
    user: TripUser,
    Ids((id, item_id)): Ids<(String, String)>,
    body: Body,
) -> Answer<Check> {
    trip.authorize_change(&id, &user.id, Level::View).await?;
    let (item_id, checked) = (uuid(&item_id)?, body.flag("checked")?);
    trip.check_schedule_item(&id, &item_id, &user.id, checked).await?;
    Ok(Success(Check { id: item_id, checked }))
}

pub async fn check_booking(
    State(trip): State<Trip>,
    user: TripUser,
    Ids((id, booking_id)): Ids<(String, String)>,
    body: Body,
) -> Answer<Check> {
    trip.authorize_change(&id, &user.id, Level::View).await?;
    let (booking_id, checked) = (uuid(&booking_id)?, body.flag("checked")?);
    trip.check_booking(&id, &booking_id, &user.id, checked).await?;
    Ok(Success(Check { id: booking_id, checked }))
}

pub async fn reset_day_checks(State(trip): State<Trip>, user: TripUser, Ids((id, day_id)): Ids<(String, String)>) -> Answer<TripId> {
    trip.authorize_change(&id, &user.id, Level::View).await?;
    let day_id = uuid(&day_id)?;
    trip.reset_day_checks(&id, &day_id, &user.id).await?;
    Ok(Success(TripId { id: day_id }))
}

pub async fn save_memo(State(trip): State<Trip>, user: TripUser, Ids((id, day_id)): Ids<(String, String)>, body: Body) -> Answer<Memo> {
    trip.authorize_change(&id, &user.id, Level::View).await?;
    let day_id = uuid(&day_id)?;
    let content = Fields::of(&body.json()?)?.raw_text("content", 0..=MAX_MEMO_LENGTH)?;
    trip.save_memo(&id, &day_id, &user.id, &content).await?;
    Ok(Success(Memo { id: day_id, content }))
}
