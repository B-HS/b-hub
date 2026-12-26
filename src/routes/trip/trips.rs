use axum::extract::State;
use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::Value;

use super::{
    request::{Body, Ids, Search, check_user_id},
    visitor::{TripUser, Visitor},
};
use crate::{
    response::Success,
    trip::{
        Among, CardPage, Change, Checked, EditedDay, Fields, INVALID, Invitation, Invited, Level, Likes, Members, NewTrip, Result, Saved,
        SavedDay, ShareRequest, ShareSettings, Sort, Summary, Template, Trip, TripDetail, TripId, read_assignable_role, uuid,
    },
};

type Answer<T> = Result<Success<T>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Favorite {
    id: String,
    is_favorite: bool,
}

pub async fn list(State(trip): State<Trip>, visitor: Visitor) -> Answer<Vec<Summary>> {
    trip.summaries(&visitor.id).await.map(Success)
}

pub async fn favorites(State(trip): State<Trip>, visitor: Visitor) -> Answer<Vec<Summary>> {
    trip.favorites(&visitor.id).await.map(Success)
}

pub async fn show(State(trip): State<Trip>, visitor: Visitor, Ids(id): Ids<String>) -> Answer<TripDetail> {
    trip.detail(&id, &visitor.id).await.map(Success)
}

pub async fn shared(State(trip): State<Trip>, Ids(slug): Ids<String>) -> Answer<TripDetail> {
    trip.shared_detail(&slug).await.map(Success)
}

/// No query is refused. Values that mean nothing stand for the first page and the usual order.
pub async fn explore(State(trip): State<Trip>, search: Search) -> Answer<CardPage> {
    let sort = match search.value("sort").as_deref() {
        Some("popular") => Sort::Popular,
        _ => Sort::Recent,
    };
    trip.explore(Among::All, sort, search.page()).await.map(Success)
}

pub async fn create(State(trip): State<Trip>, user: TripUser, body: Body) -> Answer<TripId> {
    let new: NewTrip = body.read()?;
    trip.create(&user.id, &new).await.map(Success)
}

pub async fn create_from_template(State(trip): State<Trip>, user: TripUser, body: Body) -> Answer<TripId> {
    let template: Template = body.read()?;
    trip.create_from_template(&user.id, &template).await.map(Success)
}

pub async fn template(State(trip): State<Trip>, visitor: Visitor, Ids(id): Ids<String>) -> Answer<Template> {
    trip.authorize_change(&id, &visitor.id, Level::View).await?;
    trip.template(&id).await.map(Success)
}

pub async fn replace_content(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<TripId> {
    trip.authorize_change(&id, &user.id, Level::Edit).await?;
    trip.replace_content(&id, &body.read()?).await?;
    Ok(Success(TripId { id }))
}

pub async fn remove(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>) -> Answer<TripId> {
    trip.authorize_change(&id, &user.id, Level::Own).await?;
    trip.remove(&id).await?;
    Ok(Success(TripId { id }))
}

/// Saves the part of a trip that `read` finds in the body.
pub fn save(
    read: fn(&Value) -> Checked<Change>,
) -> impl Fn(State<Trip>, TripUser, Ids<String>, Body) -> BoxFuture<'static, Answer<Saved>> + Clone + Send + Sync + 'static {
    move |State(trip), user, Ids(id), body| {
        Box::pin(async move {
            trip.authorize_change(&id, &user.id, Level::Edit).await?;
            trip.save(&id, &user.id, &read(&body.json()?)?).await.map(Success)
        })
    }
}

pub async fn save_day(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<SavedDay> {
    trip.authorize_change(&id, &user.id, Level::Edit).await?;
    let day: EditedDay = body.read()?;
    trip.save_day(&id, &day).await.map(Success)
}

pub async fn remove_day(State(trip): State<Trip>, user: TripUser, Ids((id, day_id)): Ids<(String, String)>) -> Answer<TripId> {
    trip.authorize_change(&id, &user.id, Level::Edit).await?;
    let day_id = uuid(&day_id)?;
    trip.remove_day(&id, &day_id).await?;
    Ok(Success(TripId { id: day_id }))
}

pub async fn reorder_days(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<TripId> {
    trip.authorize_change(&id, &user.id, Level::Edit).await?;
    let day_ids = read_order(&body.json()?)?;
    trip.reorder_days(&id, &day_ids).await?;
    Ok(Success(TripId { id }))
}

pub async fn share(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<ShareSettings> {
    trip.authorize_change(&id, &user.id, Level::Own).await?;
    let request: ShareRequest = body.read()?;
    trip.share(&id, &request).await.map(Success)
}

pub async fn likes(State(trip): State<Trip>, visitor: Option<Visitor>, Ids(id): Ids<String>) -> Answer<Likes> {
    let user_id = visitor.map(|visitor| visitor.id);
    trip.likes(&id, user_id.as_deref()).await.map(Success)
}

pub async fn set_like(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<Likes> {
    let id = uuid(&id)?;
    trip.set_like(&id, &user.id, body.flag("liked")?).await.map(Success)
}

pub async fn set_favorite(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<Favorite> {
    trip.authorize_change(&id, &user.id, Level::View).await?;
    let is_favorite = body.flag("isFavorite")?;
    trip.set_favorite(&id, &user.id, is_favorite).await?;
    Ok(Success(Favorite { id, is_favorite }))
}

pub async fn members(State(trip): State<Trip>, visitor: Visitor, Ids(id): Ids<String>) -> Answer<Members> {
    trip.authorize(&id, &visitor.id, Level::Own).await?;
    trip.members(&id).await.map(Success)
}

pub async fn invite(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<Invited> {
    trip.authorize_change(&id, &user.id, Level::Own).await?;
    let invitation: Invitation = body.read()?;
    trip.invite(&id, &user.id, &invitation).await.map(Success)
}

pub async fn change_role(
    State(trip): State<Trip>,
    user: TripUser,
    Ids((id, member_id)): Ids<(String, String)>,
    body: Body,
) -> Answer<TripId> {
    trip.authorize_change(&id, &user.id, Level::Own).await?;
    check_user_id(&member_id)?;
    let role = read_assignable_role(Fields::of(&body.json()?)?)?;
    trip.change_role(&id, &member_id, role).await?;
    Ok(Success(TripId { id }))
}

pub async fn remove_member(State(trip): State<Trip>, user: TripUser, Ids((id, member_id)): Ids<(String, String)>) -> Answer<TripId> {
    trip.authorize_change(&id, &user.id, Level::Own).await?;
    check_user_id(&member_id)?;
    trip.remove_member(&id, &member_id).await?;
    Ok(Success(TripId { id }))
}

pub async fn remove_invite(State(trip): State<Trip>, user: TripUser, Ids((id, invite_id)): Ids<(String, String)>) -> Answer<TripId> {
    trip.authorize_change(&id, &user.id, Level::Own).await?;
    trip.remove_invite(&id, &uuid(&invite_id)?).await?;
    Ok(Success(TripId { id }))
}

fn read_order(value: &Value) -> Checked<Vec<String>> {
    let days = Fields::of(value)?
        .get("dayIds")
        .and_then(Value::as_array)
        .filter(|days| !days.is_empty());
    let days = days.ok_or(INVALID)?.iter();
    days.map(|day| uuid(day.as_str().ok_or(INVALID)?)).collect()
}
