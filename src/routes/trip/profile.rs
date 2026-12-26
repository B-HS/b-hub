use axum::extract::State;
use serde::Serialize;

use super::{
    request::{Body, Ids, Search, check_user_id},
    visitor::{TripUser, Visitor},
};
use crate::{
    response::Success,
    trip::{
        Among, Author, CardPage, Fields, Paged, PostFilter, PostItem, ProfileSettings, ProfileUpdate, PublicProfile, Result, Sort, Trip,
        read_username,
    },
};

type Answer<T> = Result<Success<T>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    blocker_id: String,
    blocked_id: String,
}

pub async fn show(State(trip): State<Trip>, visitor: Option<Visitor>, Ids(username): Ids<String>) -> Answer<PublicProfile> {
    let is_admin = visitor.as_ref().is_some_and(|visitor| visitor.is_admin);
    let viewer_id = visitor.map(|visitor| visitor.id);
    let profile = trip.public_profile(&username, viewer_id.as_deref(), is_admin).await?;
    Ok(Success(profile))
}

pub async fn posts(
    State(trip): State<Trip>,
    visitor: Option<Visitor>,
    Ids(username): Ids<String>,
    search: Search,
) -> Answer<Paged<PostItem>> {
    let author_id = trip.find_by_username(&username).await?;
    let viewer_id = visitor.map(|visitor| visitor.id);
    let posts = trip
        .post_page(PostFilter::by(&author_id), viewer_id.as_deref(), search.page())
        .await?;
    Ok(Success(posts))
}

pub async fn trips(State(trip): State<Trip>, Ids(username): Ids<String>, search: Search) -> Answer<CardPage> {
    let owner_id = trip.find_by_username(&username).await?;
    let trips = trip.explore(Among::OwnedBy(&owner_id), Sort::Recent, search.page()).await?;
    Ok(Success(trips))
}

pub async fn liked_trips(State(trip): State<Trip>, Ids(username): Ids<String>, search: Search) -> Answer<CardPage> {
    let user_id = trip.find_by_username(&username).await?;
    let trips = trip.explore(Among::LikedBy(&user_id), Sort::Recent, search.page()).await?;
    Ok(Success(trips))
}

pub async fn settings(State(trip): State<Trip>, user: TripUser) -> Answer<ProfileSettings> {
    trip.profile_settings(&user.id).await.map(Success)
}

pub async fn update(State(trip): State<Trip>, user: TripUser, body: Body) -> Answer<ProfileSettings> {
    let update: ProfileUpdate = body.read()?;
    trip.update_profile(&user.id, &update).await.map(Success)
}

pub async fn change_username(State(trip): State<Trip>, user: TripUser, body: Body) -> Answer<ProfileSettings> {
    let username = read_username(Fields::of(&body.json()?)?)?;
    trip.change_username(&user.id, &username).await.map(Success)
}

pub async fn blocks(State(trip): State<Trip>, visitor: Visitor) -> Answer<Vec<Author>> {
    trip.blocked_users(&visitor.id).await.map(Success)
}

pub async fn block(State(trip): State<Trip>, user: TripUser, Ids(blocked_id): Ids<String>) -> Answer<Block> {
    check_user_id(&blocked_id)?;
    trip.block(&user.id, &blocked_id).await?;
    Ok(Success(Block {
        blocker_id: user.id,
        blocked_id,
    }))
}

pub async fn unblock(State(trip): State<Trip>, user: TripUser, Ids(blocked_id): Ids<String>) -> Answer<Block> {
    check_user_id(&blocked_id)?;
    trip.unblock(&user.id, &blocked_id).await?;
    Ok(Success(Block {
        blocker_id: user.id,
        blocked_id,
    }))
}
