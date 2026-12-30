use axum::extract::State;
use serde::Serialize;

use super::{
    request::{Body, Ids, Search, item_id},
    visitor::{TripUser, Visitor},
};
use crate::{
    extract::ForwardedFor,
    javascript::text::trim,
    response::Success,
    time::Timestamp,
    trip::{
        Board, Comment, CommentId, CommentPlace, CommentText, Fields, Home, Likes, ListedBoard, NewComment, NewPost, PAGE_SIZE, Paged,
        PostContent, PostDetail, PostFilter, PostItem, PostPlace, Result, Sitemap, Trip,
    },
};

const MAX_SEARCH_LENGTH: usize = 80;

type Answer<T> = Result<Success<T>>;

#[derive(Serialize)]
pub struct Viewed {
    id: String,
}

fn id_of(visitor: Option<&Visitor>) -> Option<&str> {
    visitor.map(|visitor| visitor.id.as_str())
}

/// The day of the visitors decides what begins this week, and they are in Korea.
pub async fn home(State(trip): State<Trip>, visitor: Option<Visitor>) -> Answer<Home> {
    let today = Timestamp::now().in_seoul().date_naive();
    trip.home(id_of(visitor.as_ref()), today).await.map(Success)
}

pub async fn sitemap(State(trip): State<Trip>) -> Answer<Sitemap> {
    trip.sitemap().await.map(Success)
}

pub async fn boards(State(trip): State<Trip>, visitor: Option<Visitor>, search: Search) -> Answer<Vec<ListedBoard>> {
    let count = search.value("preview").and_then(|count| count.parse().ok());
    let count = count.map(|count: u32| count.min(PAGE_SIZE));
    trip.listed_boards(count, id_of(visitor.as_ref())).await.map(Success)
}

pub async fn board(State(trip): State<Trip>, Ids(key): Ids<String>) -> Answer<Board> {
    trip.board(&key).await.map(Success)
}

/// Lists the posts of a board. A search that is too long finds everything, as if there was none.
pub async fn posts(State(trip): State<Trip>, visitor: Option<Visitor>, search: Search) -> Answer<Paged<PostItem>> {
    let board = trip.board(&search.value("board").unwrap_or_default()).await?;
    let title = search.value("q").unwrap_or_default();
    let title = Some(trim(&title)).filter(|title| title.chars().count() <= MAX_SEARCH_LENGTH);
    let filter = PostFilter::of_board(&board.id).with_title(title.unwrap_or_default());
    trip.post_page(filter, id_of(visitor.as_ref()), search.page()).await.map(Success)
}

pub async fn create_post(State(trip): State<Trip>, user: TripUser, body: Body) -> Answer<PostPlace> {
    let new: NewPost = body.read_long().await?;
    trip.create_post(&user.id, &new).await.map(Success)
}

pub async fn post(State(trip): State<Trip>, visitor: Option<Visitor>, Ids(id): Ids<String>) -> Answer<PostDetail> {
    trip.post(&id, id_of(visitor.as_ref())).await.map(Success)
}

pub async fn view_post(State(trip): State<Trip>, visitor: Option<Visitor>, Ids(id): Ids<String>, client: ForwardedFor) -> Answer<Viewed> {
    trip.count_view(&id, id_of(visitor.as_ref()), client.address()).await?;
    Ok(Success(Viewed { id }))
}

pub async fn update_post(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<PostPlace> {
    let post = trip.authorize_post(&item_id(&id)?, &user.id, false).await?;
    let content: PostContent = body.read_long().await?;
    trip.update_post(&post, &user.id, &content).await?;
    Ok(Success(post))
}

pub async fn delete_post(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>) -> Answer<PostPlace> {
    let post = trip.authorize_post(&item_id(&id)?, &user.id, user.is_admin).await?;
    trip.delete_post(&post, &user.id).await?;
    Ok(Success(post))
}

pub async fn post_likes(State(trip): State<Trip>, visitor: Option<Visitor>, Ids(id): Ids<String>) -> Answer<Likes> {
    trip.post_likes(&id, id_of(visitor.as_ref())).await.map(Success)
}

pub async fn set_post_like(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<Likes> {
    let id = item_id(&id)?;
    trip.set_post_like(&id, &user.id, body.flag("liked")?).await.map(Success)
}

pub async fn comments(State(trip): State<Trip>, visitor: Option<Visitor>, Ids(id): Ids<String>) -> Answer<Vec<Comment>> {
    trip.comments(&id, id_of(visitor.as_ref())).await.map(Success)
}

pub async fn create_comment(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<CommentId> {
    let id = item_id(&id)?;
    let new: NewComment = body.read()?;
    trip.create_comment(&id, &user.id, &new).await.map(Success)
}

pub async fn update_comment(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<CommentPlace> {
    let (id, text): (_, CommentText) = (item_id(&id)?, body.read()?);
    trip.update_comment(&id, &user.id, &text).await.map(Success)
}

pub async fn delete_comment(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>) -> Answer<CommentPlace> {
    trip.delete_comment(&item_id(&id)?, &user.id, user.is_admin).await.map(Success)
}

pub async fn accept_comment(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<CommentId> {
    let id = item_id(&id)?;
    let comment_id = item_id(&Fields::of(&body.json()?)?.uuid("commentId")?)?;
    trip.accept_comment(&id, &comment_id, &user.id).await.map(Success)
}
