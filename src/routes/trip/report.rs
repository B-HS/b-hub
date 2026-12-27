use axum::extract::State;
use serde::Serialize;

use super::{
    request::{Body, Ids, Search, check_user_id, item_id},
    visitor::{TripAdmin, TripUser},
};
use crate::{
    response::Success,
    trip::{AppliedReport, HandledReport, NewReport, Paged, RemovedPost, Report, ReportId, ReportState, Result, Trip, TripId},
};

type Answer<T> = Result<Success<T>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Judged {
    user_id: String,
}

pub async fn submit(State(trip): State<Trip>, user: TripUser, body: Body) -> Answer<ReportId> {
    let new: NewReport = body.read()?;
    trip.submit_report(&user.id, &new).await.map(Success)
}

pub async fn list(State(trip): State<Trip>, _: TripAdmin, search: Search) -> Answer<Paged<Report>> {
    let is_handled = search.value("status").as_deref() == Some("handled");
    let state = if is_handled { ReportState::Handled } else { ReportState::Open };
    trip.reports(state, search.page()).await.map(Success)
}

pub async fn hide(State(trip): State<Trip>, admin: TripAdmin, Ids(id): Ids<String>) -> Answer<AppliedReport> {
    trip.hide_target(&item_id(&id)?, &admin.id).await.map(Success)
}

pub async fn dismiss(State(trip): State<Trip>, admin: TripAdmin, Ids(id): Ids<String>) -> Answer<HandledReport> {
    trip.dismiss_report(&item_id(&id)?, &admin.id).await.map(Success)
}

pub async fn ban_reported(State(trip): State<Trip>, admin: TripAdmin, Ids(id): Ids<String>) -> Answer<HandledReport> {
    trip.ban_reported(&item_id(&id)?, &admin.id).await.map(Success)
}

pub async fn reopen(State(trip): State<Trip>, _: TripAdmin, Ids(id): Ids<String>) -> Answer<AppliedReport> {
    trip.reopen_report(&item_id(&id)?).await.map(Success)
}

pub async fn removed_posts(State(trip): State<Trip>, _: TripAdmin, search: Search) -> Answer<Paged<RemovedPost>> {
    trip.removed_posts(search.page()).await.map(Success)
}

pub async fn restore_post(State(trip): State<Trip>, _: TripAdmin, Ids(id): Ids<String>) -> Answer<TripId> {
    let id = item_id(&id)?;
    trip.restore_post(&id).await?;
    Ok(Success(TripId { id }))
}

pub async fn ban(State(trip): State<Trip>, admin: TripAdmin, Ids(user_id): Ids<String>) -> Answer<Judged> {
    check_user_id(&user_id)?;
    trip.ban_user(&user_id, &admin.id).await?;
    Ok(Success(Judged { user_id }))
}

pub async fn unban(State(trip): State<Trip>, _: TripAdmin, Ids(user_id): Ids<String>) -> Answer<Judged> {
    check_user_id(&user_id)?;
    trip.unban_user(&user_id).await?;
    Ok(Success(Judged { user_id }))
}
