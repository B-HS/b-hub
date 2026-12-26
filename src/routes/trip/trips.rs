use std::borrow::Cow;

use axum::extract::{RawQuery, State};
use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::Value;
use url::form_urlencoded;

use super::{
    request::{Body, Ids},
    visitor::{TripUser, Visitor},
};
use crate::{
    response::Success,
    trip::{
        CardPage, Change, Checked, EditedDay, Fields, INVALID, Invitation, Invited, Level, Likes, Members, NewTrip, Result, Saved,
        SavedDay, ShareRequest, ShareSettings, Sort, Summary, Template, Trip, TripDetail, TripId, read_assignable_role, uuid,
    },
};

/// Users have identifiers of another form than everything else.
const MAX_USER_ID_LENGTH: usize = 36;
/// Beyond this, the site does not take a text for a number.
const MAX_SAFE_PAGE: u64 = (1 << 53) - 1;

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
pub async fn explore(State(trip): State<Trip>, RawQuery(query): RawQuery) -> Answer<CardPage> {
    let query = query.unwrap_or_default();
    let sort = match only_value(&query, "sort").as_deref() {
        Some("popular") => Sort::Popular,
        _ => Sort::Recent,
    };
    trip.explore(sort, read_page(only_value(&query, "page").as_deref()))
        .await
        .map(Success)
}

/// The value of a name in a query. One that is named more than once has none.
fn only_value<'a>(query: &'a str, name: &str) -> Option<Cow<'a, str>> {
    let mut values = form_urlencoded::parse(query.as_bytes()).filter(|(key, _)| key == name);
    let (_, value) = values.next()?;
    values.next().is_none().then_some(value)
}

/// Pages that do not exist are taken for the last one, however large their numbers are.
fn read_page(page: Option<&str>) -> u32 {
    let is_plain = |page: &&str| page.bytes().all(|byte| byte.is_ascii_digit()) && !page.is_empty() && !page.starts_with('0');
    let page = page
        .filter(is_plain)
        .and_then(|page| page.parse().ok())
        .filter(|page| *page <= MAX_SAFE_PAGE);
    page.map_or(1, |page: u64| u32::try_from(page).unwrap_or(u32::MAX))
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

fn check_user_id(id: &str) -> Checked<()> {
    if id.chars().count() <= MAX_USER_ID_LENGTH {
        Ok(())
    } else {
        Err(INVALID)
    }
}

fn read_order(value: &Value) -> Checked<Vec<String>> {
    let days = Fields::of(value)?
        .get("dayIds")
        .and_then(Value::as_array)
        .filter(|days| !days.is_empty());
    let days = days.ok_or(INVALID)?.iter();
    days.map(|day| uuid(day.as_str().ok_or(INVALID)?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pages_like_the_site() {
        for (page, expected) in [
            (None, 1),
            (Some("3"), 3),
            (Some("99999999999"), u32::MAX),
            (Some("99999999999999999999"), 1),
            (Some("0"), 1),
            (Some("-1"), 1),
            (Some("+2"), 1),
            (Some("041"), 1),
            (Some("a"), 1),
            (Some(""), 1),
        ] {
            assert_eq!(read_page(page), expected, "{page:?}");
        }
    }
}
