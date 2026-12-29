use std::collections::HashMap;

use garde::Validate;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySql, QueryBuilder, types::Json};
use url::Url;

use super::{Blog, text};
use crate::{
    error::{AppError, Result},
    extract::comma_separated,
    like,
    listing::Order,
    time::Timestamp,
};

/// Excerpts of the feed are taken from the beginning of a post, so the rest is not loaded.
const FEED_LIMIT: u32 = 5000;
const DEFAULT_LIMIT: u32 = 20;
const MAX_FILTER_TAGS: usize = 10;
const NO_DRAFT_REVISION: i32 = 0;

const SELECT_POSTS: &str = "SELECT posts.postId AS post_id, posts.categoryId AS category_id, categories.category AS category_name, \
     posts.title, posts.description, posts.updated_at, posts.created_at, posts.published_at, posts.views, posts.revision, \
     posts.isPublished AS is_published, posts.isHide AS is_hide, posts.isNotice AS is_notice, posts.isComment AS is_comment, \
     (SELECT COALESCE(JSON_ARRAYAGG(JSON_OBJECT('tagId', tags.tagId, 'tag', tags.tag)), JSON_ARRAY()) \
      FROM post_tags JOIN tags ON tags.tagId = post_tags.tagId WHERE post_tags.postId = posts.postId) AS tags, \
     (SELECT COUNT(*) FROM comments WHERE comments.postId = posts.postId) AS comment_count";
const DRAFT_REVISION: &str = "(SELECT post_drafts.revision FROM post_drafts WHERE post_drafts.post_id = posts.postId)";
const FROM_POSTS: &str = " FROM posts LEFT JOIN categories ON categories.categoryId = posts.categoryId";

/// Who a post is shown to. Only administrators see drafts, scheduled posts and hidden posts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    Public,
    Admin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PostStatus {
    Draft,
    Scheduled,
    Published,
}

impl PostStatus {
    pub fn at(now: Timestamp, is_published: bool, published_at: Option<Timestamp>) -> Self {
        if !is_published {
            Self::Draft
        } else if published_at.is_some_and(|published_at| published_at <= now) {
            Self::Published
        } else {
            Self::Scheduled
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum StatusFilter {
    All,
    Published,
    Scheduled,
    Draft,
    Hidden,
    Revising,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum View {
    #[default]
    Full,
    Summary,
}

#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TagMatch {
    #[default]
    Any,
    All,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Sort {
    CreatedAt,
    PublishedAt,
    UpdatedAt,
    Views,
}

impl Sort {
    const fn column(self) -> &'static str {
        match self {
            Self::CreatedAt => "posts.created_at",
            Self::PublishedAt => "posts.published_at",
            Self::UpdatedAt => "posts.updated_at",
            Self::Views => "posts.views",
        }
    }
}

/// A part of a filter that is chosen again. What was chosen before does not matter while looking for the other choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Category,
    Tags,
}

/// Which posts to list, and which page of them.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PostFilter {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    pub page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = 100))]
    pub limit: u32,
    #[serde(default)]
    view: View,
    #[garde(inner(length(chars, max = 100)))]
    keyword: Option<String>,
    category_id: Option<i32>,
    tag_id: Option<i32>,
    #[serde(default, deserialize_with = "comma_separated")]
    #[garde(length(max = MAX_FILTER_TAGS))]
    tag_ids: Vec<i32>,
    #[serde(default)]
    tag_match: TagMatch,
    is_published: Option<bool>,
    is_hide: Option<bool>,
    is_notice: Option<bool>,
    status: Option<StatusFilter>,
    /// Without one, the order depends on the status.
    sort: Option<Sort>,
    #[serde(default)]
    order: Order,
}

fn first_page() -> u32 {
    1
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

impl PostFilter {
    pub fn keyword(&self) -> Option<&str> {
        self.keyword.as_deref().map(str::trim).filter(|keyword| !keyword.is_empty())
    }

    /// Whether another tag would take the place of those in the filter, or be added to them.
    pub fn replaced_tags(&self) -> Option<Choice> {
        (self.tag_match == TagMatch::Any).then_some(Choice::Tags)
    }

    /// Begins the conditions of a query with the status alone.
    pub fn push_status(&self, query: &mut QueryBuilder<MySql>, audience: Audience, now: Timestamp) {
        query.push(" WHERE TRUE");
        match (audience, self.status, self.is_published) {
            (Audience::Public, ..) => push_status(query, StatusFilter::Published, now),
            (Audience::Admin, Some(status), _) => push_status(query, status, now),
            (Audience::Admin, None, Some(true)) => {
                query.push(" AND posts.isPublished AND posts.published_at <= ").push_bind(now);
            }
            (Audience::Admin, None, Some(false)) => push_status(query, StatusFilter::Draft, now),
            (Audience::Admin, None, None) => {}
        }
    }

    /// Keeps the posts that the filter asks for, whatever it says about the replaced part.
    pub fn push_conditions(&self, query: &mut QueryBuilder<MySql>, audience: Audience, now: Timestamp, replaced: Option<Choice>) {
        self.push_status(query, audience, now);
        if let Some(is_hide) = self.is_hide
            && audience == Audience::Admin
        {
            query.push(" AND posts.isHide = ").push_bind(is_hide);
        }
        if let Some(keyword) = self.keyword() {
            let pattern = like::containing(keyword);
            query
                .push(" AND (posts.title LIKE ")
                .push_bind(pattern.clone())
                .push(" OR posts.description LIKE ")
                .push_bind(pattern.clone())
                .push(
                    " OR EXISTS (SELECT 1 FROM post_tags JOIN tags ON tags.tagId = post_tags.tagId \
                     WHERE post_tags.postId = posts.postId AND tags.tag COLLATE utf8mb4_0900_ai_ci LIKE ",
                )
                .push_bind(pattern)
                .push("))");
        }
        if let Some(category_id) = self.category_id
            && replaced != Some(Choice::Category)
        {
            query.push(" AND posts.categoryId = ").push_bind(category_id);
        }
        if replaced != Some(Choice::Tags) {
            self.push_tags(query);
        }
        if let Some(is_notice) = self.is_notice {
            query.push(" AND posts.isNotice = ").push_bind(is_notice);
        }
    }

    fn push_tags(&self, query: &mut QueryBuilder<MySql>) {
        let mut tag_ids: Vec<i32> = self.tag_ids.iter().copied().chain(self.tag_id).collect();
        tag_ids.sort_unstable();
        tag_ids.dedup();
        if tag_ids.is_empty() {
            return;
        }
        let required = if self.tag_match == TagMatch::All { tag_ids.len() } else { 1 };
        query.push(" AND (SELECT COUNT(*) FROM post_tags WHERE post_tags.postId = posts.postId AND post_tags.tagId IN (");
        let mut list = query.separated(", ");
        for tag_id in tag_ids {
            list.push_bind(tag_id);
        }
        query
            .push(")) >= ")
            .push_bind(i64::try_from(required).expect("the number of tags is limited"));
    }

    fn push_order(&self, query: &mut QueryBuilder<MySql>, audience: Audience) {
        if let Some(sort) = self.sort {
            query.push(" ORDER BY ").push(self.order.by(sort.column(), "posts.postId"));
            return;
        }
        query.push(match self.status {
            Some(StatusFilter::Draft) if audience == Audience::Admin => " ORDER BY posts.updated_at DESC, posts.postId DESC",
            Some(StatusFilter::Revising) if audience == Audience::Admin => {
                " ORDER BY (SELECT saved_at FROM post_drafts WHERE post_drafts.post_id = posts.postId) DESC, posts.postId DESC"
            }
            _ => " ORDER BY posts.published_at DESC, posts.postId DESC",
        });
    }
}

fn push_status(query: &mut QueryBuilder<MySql>, status: StatusFilter, now: Timestamp) {
    match status {
        StatusFilter::All => {}
        StatusFilter::Published => {
            query
                .push(" AND posts.isPublished = TRUE AND posts.isHide = FALSE AND posts.published_at <= ")
                .push_bind(now);
        }
        StatusFilter::Scheduled => {
            query
                .push(" AND posts.isPublished = TRUE AND posts.isHide = FALSE AND (posts.published_at IS NULL OR posts.published_at > ")
                .push_bind(now)
                .push(")");
        }
        StatusFilter::Draft => {
            query.push(" AND posts.isPublished = FALSE");
        }
        StatusFilter::Hidden => {
            query.push(" AND posts.isPublished = TRUE AND posts.isHide = TRUE");
        }
        StatusFilter::Revising => {
            query.push(" AND EXISTS (SELECT 1 FROM post_drafts WHERE post_drafts.post_id = posts.postId)");
        }
    }
}

/// Begins a query for posts. More columns may follow before [`FROM_POSTS`].
fn select_posts(audience: Audience) -> QueryBuilder<MySql> {
    let mut query = QueryBuilder::new(SELECT_POSTS);
    query.push(", ").push(match audience {
        Audience::Public => "NULL",
        Audience::Admin => DRAFT_REVISION,
    });
    query.push(" AS draft_revision");
    query
}

/// Asks the database where it finds a keyword, because it tells fewer characters apart than a search in the text.
fn push_places(query: &mut QueryBuilder<MySql>, keyword: &str) {
    let pattern = like::containing(keyword);
    query
        .push(", posts.title LIKE ")
        .push_bind(pattern.clone())
        .push(" AS is_in_title, posts.description LIKE ")
        .push_bind(pattern)
        .push(" AS is_in_body");
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostTag {
    tag_id: i32,
    tag: String,
}

/// Sorts the tags of a post, because the database returns them in the order of whichever index it reads.
fn sorted(Json(mut tags): Json<Vec<PostTag>>) -> Vec<PostTag> {
    tags.sort_unstable_by_key(|tag| tag.tag_id);
    tags
}

#[derive(FromRow)]
struct PostRow {
    post_id: i32,
    category_id: Option<i32>,
    category_name: Option<String>,
    title: String,
    description: String,
    updated_at: Timestamp,
    created_at: Timestamp,
    published_at: Option<Timestamp>,
    views: i32,
    revision: i32,
    is_published: bool,
    is_hide: bool,
    is_notice: bool,
    is_comment: bool,
    tags: Json<Vec<PostTag>>,
    comment_count: i64,
    draft_revision: Option<i32>,
    #[sqlx(default)]
    is_in_title: bool,
    #[sqlx(default)]
    is_in_body: bool,
}

/// A post in a list. Summaries leave out the text of the post.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostItem {
    post_id: i32,
    category_id: Option<i32>,
    category_name: Option<String>,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    updated_at: Timestamp,
    created_at: Timestamp,
    published_at: Option<Timestamp>,
    views: i32,
    is_published: bool,
    is_hide: bool,
    is_notice: bool,
    is_comment: bool,
    tags: Vec<PostTag>,
    status: PostStatus,
    excerpt: String,
    reading_minutes: usize,
    comment_count: i64,
    has_draft: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Place {
    Title,
    Body,
    Tag,
}

/// Where a post has the keyword of a search. The excerpt is always taken from the text of the post, around the keyword if it is
/// there.
#[derive(Serialize)]
struct Match {
    #[serde(rename = "in")]
    place: Place,
    excerpt: String,
}

/// A post that a filter found.
#[derive(Serialize)]
pub struct FoundPost {
    #[serde(flatten)]
    item: PostItem,
    /// Only for those who may change the post.
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    #[serde(rename = "match", skip_serializing_if = "Option::is_none")]
    keyword_match: Option<Match>,
}

#[derive(Serialize)]
pub struct PostImage {
    url: String,
    width: i32,
    height: i32,
}

#[derive(Serialize)]
pub struct PostWithImages {
    #[serde(flatten)]
    item: PostItem,
    images: Vec<PostImage>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjacentPost {
    post_id: i32,
    title: String,
    category_id: Option<i32>,
    category_name: Option<String>,
    published_at: Timestamp,
}

/// A post with the public posts published right before and after it.
#[derive(Serialize)]
pub struct PostDetail {
    post: PostWithImages,
    prev: Option<AdjacentPost>,
    next: Option<AdjacentPost>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedPost {
    post_id: i32,
    title: String,
    excerpt: String,
    category_id: Option<i32>,
    category_name: Option<String>,
    tags: Vec<PostTag>,
    updated_at: Timestamp,
    published_at: Timestamp,
}

/// How many posts each status has. A post being revised is counted under its other status as well.
#[derive(Serialize)]
pub struct PostCounts {
    published: i64,
    scheduled: i64,
    draft: i64,
    hidden: i64,
    revising: i64,
}

/// A post as listed for administrators.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostOverview {
    post_id: i32,
    category_id: Option<i32>,
    category_name: Option<String>,
    title: String,
    is_published: bool,
    is_hide: bool,
    created_at: Timestamp,
    published_at: Option<Timestamp>,
    has_draft: bool,
    status: PostStatus,
}

/// Changes to a published post that are not public yet.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostDraft {
    title: String,
    description: String,
    category_id: Option<i32>,
    category_name: Option<String>,
    tag_ids: Vec<i32>,
    /// Those that still exist.
    tags: Vec<PostTag>,
    images: Vec<PostImage>,
    reading_minutes: usize,
    is_notice: bool,
    is_hide: bool,
    is_comment: bool,
    saved_at: Timestamp,
    revision: i32,
    base_revision: i32,
    is_stale: bool,
}

/// Everything the editor needs to continue writing a post.
#[derive(Serialize)]
pub struct PostEditor {
    post: PostWithImages,
    draft: Option<PostDraft>,
    revision: String,
}

impl PostRow {
    fn status(&self, now: Timestamp) -> PostStatus {
        PostStatus::at(now, self.is_published, self.published_at)
    }

    fn is_public(&self, now: Timestamp) -> bool {
        !self.is_hide && self.status(now) == PostStatus::Published
    }

    fn find(&self, keyword: &Regex) -> Match {
        let place = match (self.is_in_title, self.is_in_body) {
            (true, _) => Place::Title,
            (false, true) => Place::Body,
            (false, false) => Place::Tag,
        };
        Match {
            place,
            excerpt: text::excerpt_around(&self.description, keyword).unwrap_or_else(|| text::excerpt(&self.description)),
        }
    }

    fn into_item(self, now: Timestamp, view: &View) -> PostItem {
        PostItem {
            status: self.status(now),
            excerpt: text::excerpt(&self.description),
            reading_minutes: text::reading_minutes(&self.description),
            post_id: self.post_id,
            category_id: self.category_id,
            category_name: self.category_name,
            title: self.title,
            description: (*view == View::Full).then_some(self.description),
            updated_at: self.updated_at,
            created_at: self.created_at,
            published_at: self.published_at,
            views: self.views,
            is_published: self.is_published,
            is_hide: self.is_hide,
            is_notice: self.is_notice,
            is_comment: self.is_comment,
            tags: sorted(self.tags),
            comment_count: self.comment_count,
            has_draft: self.draft_revision.is_some(),
        }
    }
}

/// Identifies the stored state of a post and its draft, so that writers notice each other's changes.
pub fn format_revision(post: i32, draft: Option<i32>) -> String {
    format!("{post}.{}", draft.unwrap_or(NO_DRAFT_REVISION))
}

/// What a post is called, and whether anybody sees it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostLabel {
    #[serde(skip)]
    pub id: i32,
    #[serde(skip)]
    pub title: String,
    status: PostStatus,
    published_at: Option<Timestamp>,
    updated_at: Timestamp,
}

impl Blog {
    /// Finds those of some posts that are still there.
    pub async fn post_labels(&self, ids: &[i32]) -> sqlx::Result<Vec<PostLabel>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let now = Timestamp::now();
        let labels = sqlx::query!(
            r#"SELECT posts.postId AS id, posts.title, posts.isPublished AS "is_published: bool", posts.published_at,
                      posts.updated_at AS "updated_at: Timestamp"
               FROM posts JOIN JSON_TABLE(?, '$[*]' COLUMNS (id int PATH '$')) AS wanted ON wanted.id = posts.postId"#,
            Json(ids)
        )
        .map(|row| PostLabel {
            id: row.id,
            title: row.title,
            status: PostStatus::at(now, row.is_published, row.published_at),
            published_at: row.published_at,
            updated_at: row.updated_at,
        });
        labels.fetch_all(&self.database).await
    }

    pub async fn posts(&self, filter: &PostFilter, audience: Audience) -> Result<(Vec<FoundPost>, i64)> {
        let now = Timestamp::now();
        let mut rows = select_posts(audience);
        if let Some(keyword) = filter.keyword() {
            push_places(&mut rows, keyword);
        }
        rows.push(FROM_POSTS);
        filter.push_conditions(&mut rows, audience, now, None);
        filter.push_order(&mut rows, audience);
        rows.push(" LIMIT ")
            .push_bind(filter.limit)
            .push(" OFFSET ")
            .push_bind(u64::from(filter.page - 1) * u64::from(filter.limit));

        let mut total = QueryBuilder::new("SELECT COUNT(*) FROM posts");
        filter.push_conditions(&mut total, audience, now, None);

        let (rows, total) = tokio::try_join!(
            rows.build_query_as::<PostRow>().fetch_all(&self.database),
            total.build_query_scalar().fetch_one(&self.database)
        )?;
        let keyword = filter.keyword().map(text::finder);
        let posts = rows.into_iter().map(|row| FoundPost {
            revision: (audience == Audience::Admin).then(|| format_revision(row.revision, row.draft_revision)),
            keyword_match: keyword.as_ref().map(|keyword| row.find(keyword)),
            item: row.into_item(now, &filter.view),
        });
        Ok((posts.collect(), total))
    }

    /// Finds the public posts that have the most tags in common with a post, then those of its category, then the latest.
    pub async fn related_posts(&self, id: i32, limit: u32, audience: Audience) -> Result<Vec<PostItem>> {
        let now = Timestamp::now();
        let category_id = sqlx::query_scalar!(
            "SELECT categoryId FROM posts WHERE postId = ? AND (? OR (isPublished AND NOT isHide AND published_at <= ?))",
            id,
            audience == Audience::Admin,
            now
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::BlogPostNotFound)?;

        let mut query = select_posts(Audience::Public);
        query.push(FROM_POSTS).push(" WHERE posts.postId <> ").push_bind(id);
        push_status(&mut query, StatusFilter::Published, now);
        query
            .push(
                " ORDER BY (SELECT COUNT(*) FROM post_tags JOIN post_tags AS wanted ON wanted.tagId = post_tags.tagId \
                 WHERE post_tags.postId = posts.postId AND wanted.postId = ",
            )
            .push_bind(id)
            .push(") DESC, COALESCE(posts.categoryId = ")
            .push_bind(category_id)
            .push(", FALSE) DESC, posts.published_at DESC, posts.postId DESC LIMIT ")
            .push_bind(limit);
        let rows: Vec<PostRow> = query.build_query_as().fetch_all(&self.database).await?;
        Ok(rows.into_iter().map(|row| row.into_item(now, &View::Summary)).collect())
    }

    /// Finds a post. Unless told otherwise, this counts as a view when everyone may see the post.
    pub async fn post(&self, id: i32, audience: Audience, is_view: bool) -> Result<PostDetail> {
        let now = Timestamp::now();
        let row = self.post_row(id, audience).await?.ok_or(AppError::BlogPostNotFound)?;
        let public_since = row.published_at.filter(|_| row.is_public(now));
        if audience == Audience::Public && public_since.is_none() {
            return Err(AppError::BlogPostNotFound);
        }
        let adjacent = async {
            match public_since {
                Some(published_at) => self.adjacent_posts(id, published_at, now).await,
                None => Ok((None, None)),
            }
        };
        let (images, (prev, next)) = tokio::try_join!(self.post_images(&row.description), adjacent)?;
        if is_view && public_since.is_some() {
            self.count_view(id);
        }
        let post = PostWithImages {
            item: row.into_item(now, &View::Full),
            images,
        };
        Ok(PostDetail { post, prev, next })
    }

    pub async fn post_editor(&self, id: i32) -> Result<PostEditor> {
        let draft = sqlx::query!(
            r#"
            SELECT post_drafts.title AS "title!", post_drafts.description AS "description!", post_drafts.category_id,
                   categories.category AS "category_name?", post_drafts.tag_ids AS "tag_ids: Json<Vec<i32>>",
                   (SELECT COALESCE(JSON_ARRAYAGG(JSON_OBJECT('tagId', tags.tagId, 'tag', tags.tag)), JSON_ARRAY())
                    FROM tags
                    WHERE tags.tagId MEMBER OF (post_drafts.tag_ids)) AS "tags!: Json<Vec<PostTag>>",
                   post_drafts.is_notice AS "is_notice!: bool", post_drafts.is_hide AS "is_hide!: bool",
                   post_drafts.is_comment AS "is_comment!: bool", post_drafts.revision AS "revision!",
                   post_drafts.base_revision AS "base_revision!", post_drafts.saved_at AS "saved_at!"
            FROM post_drafts
            LEFT JOIN categories ON categories.categoryId = post_drafts.category_id
            WHERE post_drafts.post_id = ?
            "#,
            id
        );
        let (row, draft) = tokio::try_join!(self.post_row(id, Audience::Admin), async {
            Ok(draft.fetch_optional(&self.database).await?)
        })?;
        let row = row.ok_or(AppError::BlogPostNotFound)?;
        let (images, draft_images) = tokio::try_join!(
            self.post_images(&row.description),
            self.post_images(draft.as_ref().map_or("", |draft| &draft.description))
        )?;
        let post_revision = row.revision;
        Ok(PostEditor {
            revision: format_revision(post_revision, draft.as_ref().map(|draft| draft.revision)),
            post: PostWithImages {
                item: row.into_item(Timestamp::now(), &View::Full),
                images,
            },
            draft: draft.map(|draft| PostDraft {
                title: draft.title,
                reading_minutes: text::reading_minutes(&draft.description),
                description: draft.description,
                category_id: draft.category_id,
                category_name: draft.category_name,
                tag_ids: draft.tag_ids.map_or(Vec::new(), |tag_ids| tag_ids.0),
                tags: sorted(draft.tags),
                images: draft_images,
                is_notice: draft.is_notice,
                is_hide: draft.is_hide,
                is_comment: draft.is_comment,
                saved_at: draft.saved_at,
                revision: draft.revision,
                base_revision: draft.base_revision,
                is_stale: draft.base_revision != post_revision,
            }),
        })
    }

    pub async fn feed(&self, limit: Option<u32>) -> sqlx::Result<Vec<FeedPost>> {
        let rows = sqlx::query!(
            r#"
            SELECT posts.postId AS "post_id!", posts.title AS "title!", posts.categoryId AS category_id,
                   categories.category AS "category_name?", posts.updated_at AS "updated_at!", posts.published_at AS "published_at!", LEFT(posts.description, 4000) AS "beginning!",
                   (SELECT COALESCE(JSON_ARRAYAGG(JSON_OBJECT('tagId', tags.tagId, 'tag', tags.tag)), JSON_ARRAY())
                    FROM post_tags JOIN tags ON tags.tagId = post_tags.tagId
                    WHERE post_tags.postId = posts.postId) AS "tags!: Json<Vec<PostTag>>"
            FROM posts
            LEFT JOIN categories ON categories.categoryId = posts.categoryId
            WHERE posts.isPublished = TRUE AND posts.isHide = FALSE AND posts.published_at <= ?
            ORDER BY posts.published_at DESC, posts.postId DESC
            LIMIT ?
            "#,
            Timestamp::now(),
            limit.unwrap_or(FEED_LIMIT)
        )
        .fetch_all(&self.database)
        .await?;
        let posts = rows.into_iter().map(|row| FeedPost {
            post_id: row.post_id,
            title: row.title,
            excerpt: text::excerpt(&row.beginning),
            category_id: row.category_id,
            category_name: row.category_name,
            tags: sorted(row.tags),
            updated_at: row.updated_at,
            published_at: row.published_at,
        });
        Ok(posts.collect())
    }

    pub async fn count_posts(&self) -> sqlx::Result<PostCounts> {
        let now = Timestamp::now();
        sqlx::query_as!(
            PostCounts,
            "
            SELECT COUNT(CASE WHEN isPublished AND NOT isHide AND published_at <= ? THEN 1 END) AS published,
                   COUNT(CASE WHEN isPublished AND NOT isHide AND (published_at IS NULL OR published_at > ?) THEN 1 END) AS scheduled,
                   COUNT(CASE WHEN NOT isPublished THEN 1 END) AS draft,
                   COUNT(CASE WHEN isPublished AND isHide THEN 1 END) AS hidden,
                   COUNT(post_drafts.post_id) AS revising
            FROM posts
            LEFT JOIN post_drafts ON post_drafts.post_id = posts.postId
            ",
            now,
            now
        )
        .fetch_one(&self.database)
        .await
    }

    pub async fn post_overviews(&self) -> sqlx::Result<Vec<PostOverview>> {
        let now = Timestamp::now();
        let rows = sqlx::query!(
            r#"
            SELECT posts.postId AS post_id, posts.categoryId AS category_id, categories.category AS "category_name?", posts.title,
                   posts.isPublished AS "is_published: bool", posts.isHide AS "is_hide: bool", posts.created_at, posts.published_at,
                   post_drafts.post_id IS NOT NULL AS "has_draft!: bool"
            FROM posts
            LEFT JOIN categories ON categories.categoryId = posts.categoryId
            LEFT JOIN post_drafts ON post_drafts.post_id = posts.postId
            ORDER BY posts.created_at DESC
            "#
        )
        .fetch_all(&self.database)
        .await?;
        let posts = rows.into_iter().map(|row| PostOverview {
            status: PostStatus::at(now, row.is_published, row.published_at),
            post_id: row.post_id,
            category_id: row.category_id,
            category_name: row.category_name,
            title: row.title,
            is_published: row.is_published,
            is_hide: row.is_hide,
            created_at: row.created_at,
            published_at: row.published_at,
            has_draft: row.has_draft,
        });
        Ok(posts.collect())
    }

    async fn post_row(&self, id: i32, audience: Audience) -> Result<Option<PostRow>> {
        let mut query = select_posts(audience);
        query.push(FROM_POSTS).push(" WHERE posts.postId = ").push_bind(id);
        Ok(query.build_query_as().fetch_optional(&self.database).await?)
    }

    async fn adjacent_posts(
        &self,
        id: i32,
        published_at: Timestamp,
        now: Timestamp,
    ) -> Result<(Option<AdjacentPost>, Option<AdjacentPost>)> {
        let rows = sqlx::query!(
            r#"
            (SELECT posts.postId AS "post_id!", posts.title AS "title!", posts.categoryId AS category_id,
                    categories.category AS "category_name?", posts.published_at AS "published_at!", FALSE AS "is_next!: bool"
             FROM posts
             LEFT JOIN categories ON categories.categoryId = posts.categoryId
             WHERE posts.isPublished = TRUE AND posts.isHide = FALSE AND posts.published_at <= ?
               AND (posts.published_at < ? OR posts.postId < ?)
             ORDER BY posts.published_at DESC, posts.postId DESC
             LIMIT 1)
            UNION ALL
            (SELECT posts.postId, posts.title, posts.categoryId, categories.category, posts.published_at, TRUE
             FROM posts
             LEFT JOIN categories ON categories.categoryId = posts.categoryId
             WHERE posts.isPublished = TRUE AND posts.isHide = FALSE AND posts.published_at BETWEEN ? AND ?
               AND (posts.published_at > ? OR posts.postId > ?)
             ORDER BY posts.published_at, posts.postId
             LIMIT 1)
            "#,
            published_at,
            published_at,
            id,
            published_at,
            now,
            published_at,
            id
        )
        .fetch_all(&self.database)
        .await?;

        let mut adjacent = (None, None);
        for row in rows {
            let side = if row.is_next { &mut adjacent.1 } else { &mut adjacent.0 };
            *side = Some(AdjacentPost {
                post_id: row.post_id,
                title: row.title,
                category_id: row.category_id,
                category_name: row.category_name,
                published_at: row.published_at,
            });
        }
        Ok(adjacent)
    }

    /// Finds the size of the images in a text, so that pages can reserve room for them.
    async fn post_images(&self, description: &str) -> Result<Vec<PostImage>> {
        let public_url = self.storage.public_url("");
        let mut images: Vec<(String, String)> = text::image_urls(description)
            .into_iter()
            .filter_map(|url| Some((storage_key(&url, &public_url)?, url)))
            .collect();
        if images.is_empty() {
            return Ok(Vec::new());
        }

        let mut query = QueryBuilder::new(
            "SELECT r2_key, width, height FROM image_assets WHERE width IS NOT NULL AND height IS NOT NULL AND r2_key IN (",
        );
        let mut keys = query.separated(", ");
        for (key, _) in &images {
            keys.push_bind(key);
        }
        query.push(")");
        let sizes: Vec<(String, i32, i32)> = query.build_query_as().fetch_all(&self.database).await?;
        let sizes: HashMap<_, _> = sizes.into_iter().map(|(key, width, height)| (key, (width, height))).collect();

        let sized = images.drain(..).filter_map(|(key, url)| {
            let &(width, height) = sizes.get(&key)?;
            Some(PostImage { url, width, height })
        });
        Ok(sized.collect())
    }

    /// Counts a visit to a public post, unless the visitor has just been there.
    pub async fn visit_post(&self, id: i32, visitor: &str) -> Result<()> {
        sqlx::query_scalar!(
            "SELECT postId FROM posts WHERE postId = ? AND isPublished AND NOT isHide AND published_at <= ?",
            id,
            Timestamp::now()
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::BlogPostNotFound)?;
        if self.visits.entry((id, visitor.to_owned())).or_insert(()).is_fresh() {
            self.count_view(id);
        }
        Ok(())
    }

    fn count_view(&self, id: i32) {
        let database = self.database.clone();
        self.background.write("post view", async move {
            sqlx::query!("UPDATE posts SET views = views + 1 WHERE postId = ?", id)
                .execute(&database)
                .await
                .map(drop)
        });
    }
}

/// The key of a stored object that is addressed by its public address.
fn storage_key(url: &str, public_url: &str) -> Option<String> {
    let (url, public_url) = (Url::parse(url).ok()?, Url::parse(public_url).ok()?);
    if url.host() != public_url.host() || url.port() != public_url.port() {
        return None;
    }
    let key = url.path().strip_prefix(public_url.path())?.trim_start_matches('/');
    (!key.is_empty()).then(|| key.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_tags_in_the_same_order() {
        let tags = |json: &str| {
            let tags = sorted(Json(serde_json::from_str(json).unwrap()));
            tags.iter().map(|tag| tag.tag_id).collect::<Vec<_>>()
        };
        assert_eq!(tags(r#"[{"tagId":3,"tag":"a"},{"tagId":2,"tag":"b"}]"#), [2, 3]);
    }

    #[test]
    fn derives_the_status_from_the_publication() {
        let now = Timestamp::now();
        let later = now + chrono::TimeDelta::seconds(1);
        assert_eq!(PostStatus::at(now, false, Some(now)), PostStatus::Draft);
        assert_eq!(PostStatus::at(now, true, Some(now)), PostStatus::Published);
        assert_eq!(PostStatus::at(now, true, Some(later)), PostStatus::Scheduled);
        assert_eq!(PostStatus::at(now, true, None), PostStatus::Scheduled);
    }

    #[test]
    fn finds_the_key_of_stored_images_only() {
        let public_url = "https://img.example.test/";
        assert_eq!(
            storage_key("https://img.example.test/a/b.webp?x=1", public_url).as_deref(),
            Some("a/b.webp")
        );
        for url in ["https://img.example.test/", "https://other.example.test/a.webp", "/a.webp", ""] {
            assert_eq!(storage_key(url, public_url), None, "{url}");
        }
    }

    fn read(filter: &str) -> PostFilter {
        let address = format!("/posts?{filter}").parse().unwrap();
        axum::extract::Query::try_from_uri(&address).unwrap().0
    }

    fn sql(write: impl Fn(&mut QueryBuilder<MySql>)) -> String {
        let mut query = QueryBuilder::new("");
        write(&mut query);
        query.into_sql().as_str().to_owned()
    }

    #[test]
    fn combines_the_conditions_of_a_filter() {
        const PUBLIC: &str = " WHERE TRUE AND posts.isPublished = TRUE AND posts.isHide = FALSE AND posts.published_at <= ?";
        const CATEGORY: &str = " AND posts.categoryId = ?";
        const TAGS: &str = " AND (SELECT COUNT(*) FROM post_tags WHERE post_tags.postId = posts.postId AND post_tags.tagId IN (?, ?)) >= ?";
        const REST: &str = " AND posts.isNotice = ?";
        let now = Timestamp::now();
        let conditions = |filter: &str, audience, replaced| sql(|query| read(filter).push_conditions(query, audience, now, replaced));

        let filter = "status=draft&isHide=true&categoryId=1&tagIds=1,2&isNotice=true";
        for (replaced, expected) in [
            (None, [CATEGORY, TAGS, REST].concat()),
            (Some(Choice::Category), [TAGS, REST].concat()),
            (Some(Choice::Tags), [CATEGORY, REST].concat()),
        ] {
            assert_eq!(conditions(filter, Audience::Public, replaced), format!("{PUBLIC}{expected}"));
            assert_eq!(
                conditions(filter, Audience::Admin, replaced),
                format!(" WHERE TRUE AND posts.isPublished = FALSE AND posts.isHide = ?{expected}")
            );
        }
        assert_eq!(conditions("", Audience::Admin, None), " WHERE TRUE");
        assert_eq!(
            conditions("isHide=false", Audience::Admin, None),
            " WHERE TRUE AND posts.isHide = ?"
        );
        assert_eq!(
            conditions("isPublished=false&status=all", Audience::Admin, None),
            " WHERE TRUE",
            "the status is the newer of the two"
        );
        assert_eq!(read("").replaced_tags(), Some(Choice::Tags));
        assert_eq!(read("tagMatch=all").replaced_tags(), None);
    }

    #[test]
    fn sorts_only_as_it_is_asked_to() {
        let order = |filter: &str, audience| sql(|query| read(filter).push_order(query, audience));
        for (filter, column) in [
            ("sort=createdAt", "posts.created_at DESC"),
            ("sort=publishedAt&order=asc", "posts.published_at ASC"),
            ("sort=updatedAt&order=desc&status=draft", "posts.updated_at DESC"),
            ("sort=views&order=asc&status=revising", "posts.views ASC"),
        ] {
            let direction = column.split_once(' ').unwrap().1;
            for audience in [Audience::Public, Audience::Admin] {
                assert_eq!(order(filter, audience), format!(" ORDER BY {column}, posts.postId {direction}"));
            }
        }
        for filter in ["", "order=asc"] {
            assert_eq!(
                order(filter, Audience::Admin),
                " ORDER BY posts.published_at DESC, posts.postId DESC"
            );
        }
        assert_eq!(
            order("status=draft", Audience::Admin),
            " ORDER BY posts.updated_at DESC, posts.postId DESC"
        );
    }
}
