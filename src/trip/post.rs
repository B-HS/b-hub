use std::ops::RangeInclusive;

use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, MySql, QueryBuilder, query, query_as, query_scalar};
use uuid::Uuid;

use super::{
    Result, Trip, TripError,
    board::BoardKind,
    error::retry,
    input::{Checked, Fields, Input, Issue, is_plain_name},
    mark::Likes,
    page::{PAGE_SIZE, Paged, Place},
    profile::Author,
    record::comparable,
};
use crate::{
    error::AppError,
    javascript::{json, text},
    like,
    rich_text::{self, MarkKind, NodeKind, RichTextError, Rules},
    time::Timestamp,
};

const MAX_BOARD_KEY_LENGTH: usize = 40;
const MAX_TITLE_LENGTH: usize = 120;
const MAX_EXCERPT_LENGTH: usize = 300;
const RATINGS: RangeInclusive<i32> = 1..=5;

pub const TEXT_RULES: Rules = Rules {
    nodes: &[
        NodeKind::Heading,
        NodeKind::Blockquote,
        NodeKind::BulletList,
        NodeKind::OrderedList,
        NodeKind::ListItem,
        NodeKind::CodeBlock,
        NodeKind::Image,
        NodeKind::Youtube,
        NodeKind::HardBreak,
    ],
    marks: &[MarkKind::Link, MarkKind::Bold, MarkKind::Italic, MarkKind::Strike],
    is_image_source: rich_text::is_http_url,
    max_bytes: 600_000,
    max_images: None,
    max_image_description: None,
};

const COLUMNS: &str = "post.id, post.title, post.excerpt, post.trip_id, post.rating, post.view_count, post.like_count, post.comment_count,
    post.accepted_comment_id IS NOT NULL AS has_accepted_comment, post.created_at, board.`key` AS board_key, board.kind AS board_kind,
    author.user_id AS author_id, author.name AS author_name, author.username AS author_username, author.image AS author_image";
const POSTS: &str = " FROM trip_post AS post
    JOIN trip_board AS board ON board.id = post.board_id
    JOIN trip_profile AS author ON author.user_id = post.author_id";
const LINKED_TRIP: &str = " LEFT JOIN trip_trip AS trip ON trip.id = post.trip_id";
/// Begins the condition for the posts that somebody may read. Those who are not signed in have blocked nobody.
const ARE_VISIBLE: &str =
    " WHERE post.deleted_at IS NULL AND post.author_id NOT IN (SELECT blocked_id FROM trip_user_block WHERE blocker_id = ";

/// A post in a list.
#[derive(Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct PostItem {
    id: String,
    title: String,
    excerpt: String,
    trip_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rating: Option<i8>,
    view_count: i32,
    like_count: i32,
    comment_count: i32,
    board_key: String,
    board_kind: BoardKind,
    #[sqlx(flatten)]
    author: Author,
    has_accepted_comment: bool,
    created_at: Timestamp,
}

/// A post that an administrator has deleted.
#[derive(Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct RemovedPost {
    id: String,
    title: String,
    excerpt: String,
    board_key: String,
    #[sqlx(flatten)]
    author: Author,
    removed_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostDetail {
    #[serde(flatten)]
    item: PostItem,
    /// The text as it is stored. The site leaves out what it does not allow anymore when it shows the text.
    body: Value,
    updated_at: Timestamp,
    board: PostBoard,
    trip: Option<LinkedTrip>,
}

#[derive(Debug, Serialize)]
struct PostBoard {
    key: String,
    name: String,
    kind: BoardKind,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LinkedTrip {
    id: String,
    title: String,
    /// Missing as well when the trip is not public anymore.
    share_slug: Option<String>,
    is_public: bool,
}

#[derive(FromRow)]
struct DetailRow {
    #[sqlx(flatten)]
    item: PostItem,
    #[sqlx(json)]
    body: Value,
    updated_at: Timestamp,
    board_name: String,
    linked_id: Option<String>,
    linked_title: Option<String>,
    linked_slug: Option<String>,
    linked_is_public: Option<bool>,
}

/// Which of the posts that a visitor may read a list shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct PostFilter<'a> {
    board_id: Option<&'a str>,
    kind: Option<BoardKind>,
    author_id: Option<&'a str>,
    /// Something that the title contains.
    title: &'a str,
}

/// What somebody writes in a post.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostContent {
    title: String,
    body: Value,
    trip_id: Option<String>,
    /// How many stars a review gives. It is left out of posts on other boards.
    #[serde(skip_serializing_if = "Option::is_none")]
    rating: Option<i32>,
    #[serde(skip)]
    excerpt: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPost {
    board_key: String,
    #[serde(flatten)]
    content: PostContent,
}

/// Says where a post is that has changed.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostPlace {
    id: String,
    board_key: String,
}

/// What a visitor who may read a post has to do with it.
pub struct VisiblePost {
    pub id: String,
    pub author_id: String,
    like_count: i32,
    is_liked: bool,
}

pub fn post_not_found() -> TripError {
    TripError::not_found("error.postNotFound")
}

impl<'a> PostFilter<'a> {
    pub fn of_board(board_id: &'a str) -> Self {
        Self {
            board_id: Some(board_id),
            ..Self::default()
        }
    }

    pub fn of_kind(kind: BoardKind) -> Self {
        Self {
            kind: Some(kind),
            ..Self::default()
        }
    }

    pub fn by(author_id: &'a str) -> Self {
        Self {
            author_id: Some(author_id),
            ..Self::default()
        }
    }

    pub fn with_title(self, title: &'a str) -> Self {
        Self { title, ..self }
    }

    /// Selects something of the posts that the filter leaves over.
    fn select(self, columns: &str, viewer_id: Option<&str>) -> QueryBuilder<MySql> {
        let mut query = select_visible(columns, "", viewer_id);
        if let Some(board_id) = self.board_id {
            query.push(" AND post.board_id = ").push_bind(board_id.to_owned());
        }
        if let Some(kind) = self.kind {
            query.push(" AND board.kind = ").push_bind(kind);
        }
        if let Some(author_id) = self.author_id {
            query.push(" AND post.author_id = ").push_bind(author_id.to_owned());
        }
        if !self.title.is_empty() {
            query.push(" AND post.title LIKE ").push_bind(like::containing(self.title));
        }
        query
    }
}

fn select_visible(columns: &str, joined: &str, viewer_id: Option<&str>) -> QueryBuilder<MySql> {
    let mut query = QueryBuilder::new("SELECT ");
    query.push(columns).push(POSTS).push(joined).push(ARE_VISIBLE);
    query.push_bind(viewer_id.map(str::to_owned)).push(")");
    query
}

impl Input for PostContent {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let title = fields.text_or(
            "title",
            1..=MAX_TITLE_LENGTH,
            Issue("validation.titleRequired"),
            Issue("validation.titleTooLong"),
        )?;
        let body = rich_text::parse(fields.get("body").unwrap_or(&Value::Null), &TEXT_RULES).map_err(|error| match error {
            RichTextError::Empty => Issue("validation.bodyRequired"),
            _ => Issue("validation.richTextInvalid"),
        })?;
        Ok(Self {
            title,
            trip_id: fields.optional_uuid("tripId")?.as_deref().map(comparable),
            rating: fields.optional_integer("rating", RATINGS)?,
            excerpt: excerpt(&body),
            body,
        })
    }
}

impl Input for NewPost {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let board_key = fields.text_or(
            "boardKey",
            1..=MAX_BOARD_KEY_LENGTH,
            Issue("validation.boardRequired"),
            Issue("validation.boardKeyTooLong"),
        )?;
        if !is_plain_name(&board_key) {
            return Err(Issue("validation.boardKeyPattern"));
        }
        Ok(Self {
            board_key,
            content: PostContent::read(value)?,
        })
    }
}

/// The beginning of a text without its form.
pub fn excerpt(body: &Value) -> String {
    text::excerpt(&plain_text(body), MAX_EXCERPT_LENGTH)
}

/// The letters of a node and of everything in it. Paragraphs become lines.
fn plain_text(node: &Value) -> String {
    let kind = |node: &Value| node["type"].as_str().and_then(|kind| kind.parse().ok());
    match kind(node) {
        Some(NodeKind::Text) => return node["text"].as_str().unwrap_or_default().to_owned(),
        Some(NodeKind::HardBreak) => return "\n".to_owned(),
        _ => {}
    }
    let children = node["content"].as_array().map_or(&[][..], Vec::as_slice);
    let texts = children.iter().map(plain_text);
    if children
        .iter()
        .any(|child| matches!(kind(child), Some(NodeKind::Text | NodeKind::HardBreak)))
    {
        texts.collect()
    } else {
        texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
    }
}

impl Trip {
    /// Lists the latest posts that a visitor may read.
    pub async fn latest_posts(&self, limit: u32, filter: PostFilter<'_>, viewer_id: Option<&str>) -> Result<Vec<PostItem>> {
        self.list_posts(filter, viewer_id, limit, 0).await
    }

    pub async fn post_page(&self, filter: PostFilter<'_>, viewer_id: Option<&str>, page: u32) -> Result<Paged<PostItem>> {
        let mut counting = filter.select("COUNT(*)", viewer_id);
        let total = counting.build_query_scalar().fetch_one(self.database()).await?;
        let place = Place::new(page, total);
        let posts = self.list_posts(filter, viewer_id, PAGE_SIZE, place.offset()).await?;
        Ok(place.show(posts))
    }

    async fn list_posts(&self, filter: PostFilter<'_>, viewer_id: Option<&str>, limit: u32, offset: u64) -> Result<Vec<PostItem>> {
        let mut query = filter.select(COLUMNS, viewer_id);
        query.push(" ORDER BY post.created_at DESC, post.id LIMIT ").push_bind(limit);
        query.push(" OFFSET ").push_bind(offset);
        Ok(query.build_query_as().fetch_all(self.database()).await?)
    }

    pub async fn post(&self, post_id: &str, viewer_id: Option<&str>) -> Result<PostDetail> {
        let columns = format!(
            "{COLUMNS}, post.body, post.updated_at, board.name AS board_name, trip.id AS linked_id, trip.title AS linked_title,
             trip.share_slug AS linked_slug, trip.is_public AS linked_is_public"
        );
        let mut query = select_visible(&columns, LINKED_TRIP, viewer_id);
        query.push(" AND post.id = ").push_bind(post_id);
        let row: Option<DetailRow> = query.build_query_as().fetch_optional(self.database()).await?;
        let row = row.ok_or_else(post_not_found)?;
        let is_public = row.linked_is_public.unwrap_or_default();
        let trip = row.linked_id.zip(row.linked_title).map(|(id, title)| LinkedTrip {
            id,
            title,
            share_slug: row.linked_slug.filter(|_| is_public),
            is_public,
        });
        Ok(PostDetail {
            board: PostBoard {
                key: row.item.board_key.clone(),
                name: row.board_name,
                kind: row.item.board_kind,
            },
            item: row.item,
            body: row.body,
            updated_at: row.updated_at,
            trip,
        })
    }

    /// Finds a post that a visitor may read. One that was deleted or comes from somebody they blocked is as good as missing.
    pub async fn visible_post(&self, post_id: &str, viewer_id: Option<&str>) -> Result<VisiblePost> {
        let post = query!(
            r#"SELECT post.id, post.author_id, post.like_count,
                      EXISTS (SELECT 1 FROM trip_post_like WHERE post_id = post.id AND user_id = ?) AS "is_liked!: bool"
               FROM trip_post AS post WHERE post.id = ? AND post.deleted_at IS NULL
                 AND post.author_id NOT IN (SELECT blocked_id FROM trip_user_block WHERE blocker_id = ?)"#,
            viewer_id,
            post_id,
            viewer_id
        );
        let post = post.fetch_optional(self.database()).await?.ok_or_else(post_not_found)?;
        Ok(VisiblePost {
            id: post.id,
            author_id: post.author_id,
            like_count: post.like_count,
            is_liked: post.is_liked,
        })
    }

    /// Counts that somebody has opened a post, unless they wrote it or have just been there. Visitors are told apart by their address.
    pub async fn count_view(&self, post_id: &str, viewer_id: Option<&str>, address: &str) -> Result<()> {
        let post = self.visible_post(post_id, viewer_id).await?;
        if viewer_id != Some(post.author_id.as_str()) && self.visits.is_new(&post.id, viewer_id.unwrap_or(address)) {
            query!("UPDATE trip_post SET view_count = view_count + 1 WHERE id = ?", post.id)
                .execute(self.database())
                .await?;
        }
        Ok(())
    }

    pub async fn create_post(&self, author_id: &str, new: &NewPost) -> Result<PostPlace> {
        let NewPost { board_key, content } = new;
        self.authorize_link(content, author_id).await?;
        let board = self.board(board_key).await?;
        let (id, now) = (Uuid::new_v4().to_string(), Timestamp::now());
        query!(
            "INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt, trip_id, rating, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            board.id,
            author_id,
            content.title,
            json::to_string(&content.body),
            content.excerpt,
            content.trip_id,
            content.rating.filter(|_| board.kind == BoardKind::Review),
            now,
            now
        )
        .execute(self.database())
        .await?;
        Ok(PostPlace {
            id,
            board_key: board_key.clone(),
        })
    }

    /// Finds a post for somebody who wants to change it. Only its author may write in it, but administrators may delete it.
    pub async fn authorize_post(&self, post_id: &str, user_id: &str, is_admin: bool) -> Result<PostPlace> {
        let post = query!(
            "SELECT post.id, post.author_id, board.`key` AS board_key FROM trip_post AS post JOIN trip_board AS board ON board.id = post.board_id
             WHERE post.id = ? AND post.deleted_at IS NULL",
            post_id
        );
        let post = post.fetch_optional(self.database()).await?.ok_or_else(post_not_found)?;
        if post.author_id == user_id || is_admin {
            Ok(PostPlace {
                id: post.id,
                board_key: post.board_key,
            })
        } else {
            Err(AppError::Forbidden.into())
        }
    }

    pub async fn update_post(&self, post: &PostPlace, user_id: &str, content: &PostContent) -> Result<()> {
        self.authorize_link(content, user_id).await?;
        query!(
            "UPDATE trip_post SET title = ?, body = ?, excerpt = ?, trip_id = ?, updated_at = ?,
                 rating = IF((SELECT kind FROM trip_board WHERE id = trip_post.board_id) = ?, ?, NULL)
             WHERE id = ?",
            content.title,
            json::to_string(&content.body),
            content.excerpt,
            content.trip_id,
            Timestamp::now(),
            BoardKind::Review,
            content.rating,
            post.id
        )
        .execute(self.database())
        .await?;
        Ok(())
    }

    /// Makes sure that a post only leads to a trip of its author or to one that everybody may see.
    async fn authorize_link(&self, content: &PostContent, user_id: &str) -> Result<()> {
        let Some(trip_id) = &content.trip_id else {
            return Ok(());
        };
        let trip = query!(
            r#"SELECT owner_id, is_public AS "is_public: bool" FROM trip_trip WHERE id = ?"#,
            trip_id
        )
        .fetch_optional(self.database())
        .await?
        .ok_or_else(TripError::trip_not_found)?;
        if trip.is_public || trip.owner_id == user_id {
            Ok(())
        } else {
            Err(AppError::Forbidden.into())
        }
    }

    pub async fn delete_post(&self, post: &PostPlace, user_id: &str) -> Result<()> {
        let deleted = query!(
            "UPDATE trip_post SET deleted_at = ?, deleted_by = ? WHERE id = ? AND deleted_at IS NULL",
            Timestamp::now(),
            user_id,
            post.id
        );
        match deleted.execute(self.database()).await?.rows_affected() {
            0 => Err(post_not_found()),
            _ => Ok(()),
        }
    }

    /// Lists the posts that administrators have deleted themselves, from the latest. What an author deleted is nobody else's business, and
    /// what a report has hidden is found with the report.
    pub async fn removed_posts(&self, page: u32) -> Result<Paged<RemovedPost>> {
        let total = query_scalar!("SELECT COUNT(*) FROM trip_post WHERE deleted_at IS NOT NULL AND deleted_by <> author_id");
        let place = Place::new(page, total.fetch_one(self.database()).await?);
        let posts = query_as(
            "SELECT post.id, post.title, post.excerpt, post.deleted_at AS removed_at, board.`key` AS board_key,
                    author.user_id AS author_id, author.name AS author_name, author.username AS author_username, author.image AS author_image
             FROM trip_post AS post JOIN trip_board AS board ON board.id = post.board_id
             JOIN trip_profile AS author ON author.user_id = post.author_id
             WHERE post.deleted_at IS NOT NULL AND post.deleted_by <> post.author_id ORDER BY post.deleted_at DESC, post.id LIMIT ? OFFSET ?",
        );
        let posts = posts.bind(PAGE_SIZE).bind(place.offset()).fetch_all(self.database()).await?;
        Ok(place.show(posts))
    }

    /// Brings a deleted post back, whoever deleted it.
    pub async fn restore_post(&self, post_id: &str) -> Result<()> {
        let restored = query!(
            "UPDATE trip_post SET deleted_at = NULL, deleted_by = NULL WHERE id = ? AND deleted_at IS NOT NULL",
            post_id
        );
        match restored.execute(self.database()).await?.rows_affected() {
            0 => Err(post_not_found()),
            _ => Ok(()),
        }
    }

    pub async fn post_likes(&self, post_id: &str, viewer_id: Option<&str>) -> Result<Likes> {
        let post = self.visible_post(post_id, viewer_id).await?;
        Ok(Likes {
            count: post.like_count,
            liked: post.is_liked,
        })
    }

    pub async fn set_post_like(&self, post_id: &str, user_id: &str, liked: bool) -> Result<Likes> {
        let post = self.visible_post(post_id, Some(user_id)).await?;
        let count = retry(async || {
            let mut transaction = self.database().begin().await?;
            query!("SELECT id FROM trip_post WHERE id = ? AND deleted_at IS NULL FOR UPDATE", post.id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or_else(post_not_found)?;
            if liked {
                query!(
                    "INSERT INTO trip_post_like (post_id, user_id, created_at) VALUES (?, ?, ?)
                     ON DUPLICATE KEY UPDATE post_id = trip_post_like.post_id",
                    post.id,
                    user_id,
                    Timestamp::now()
                )
                .execute(&mut *transaction)
                .await?;
            } else {
                query!("DELETE FROM trip_post_like WHERE post_id = ? AND user_id = ?", post.id, user_id)
                    .execute(&mut *transaction)
                    .await?;
            }
            let count = query_scalar!(r#"SELECT COUNT(*) AS "count: i32" FROM trip_post_like WHERE post_id = ?"#, post.id)
                .fetch_one(&mut *transaction)
                .await?;
            query!("UPDATE trip_post SET like_count = ? WHERE id = ?", count, post.id)
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await?;
            Ok(count)
        })
        .await?;
        Ok(Likes { count, liked })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::assert_agreed;

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("trip.postTitleLength", MAX_TITLE_LENGTH);
        assert_agreed("trip.postRating", [RATINGS.start(), RATINGS.end()]);
    }
}
