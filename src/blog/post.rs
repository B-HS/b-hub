use std::collections::HashMap;

use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::{FromRow, MySql, QueryBuilder, types::Json};
use url::Url;

use super::{Blog, text};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Excerpts of the feed are taken from the beginning of a post, so the rest is not loaded.
const FEED_LIMIT: u32 = 5000;
const DEFAULT_LIMIT: u32 = 20;
const MAX_FILTER_TAGS: usize = 10;
const NO_DRAFT_REVISION: i32 = 0;

macro_rules! select_posts {
    ($has_draft:literal) => {
        concat!(
            "SELECT posts.postId AS post_id, posts.categoryId AS category_id, categories.category AS category_name, \
             posts.title, posts.description, posts.updated_at, posts.created_at, posts.published_at, posts.views, posts.revision, \
             posts.isPublished AS is_published, posts.isHide AS is_hide, posts.isNotice AS is_notice, posts.isComment AS is_comment, \
             (SELECT COALESCE(JSON_ARRAYAGG(JSON_OBJECT('tagId', tags.tagId, 'tag', tags.tag)), JSON_ARRAY()) \
              FROM post_tags JOIN tags ON tags.tagId = post_tags.tagId WHERE post_tags.postId = posts.postId) AS tags, \
             (SELECT COUNT(*) FROM comments WHERE comments.postId = posts.postId) AS comment_count, ",
            $has_draft,
            " AS has_draft FROM posts LEFT JOIN categories ON categories.categoryId = posts.categoryId"
        )
    };
}

const SELECT_POSTS: &str = select_posts!("FALSE");
const SELECT_POSTS_WITH_DRAFTS: &str = select_posts!("EXISTS (SELECT 1 FROM post_drafts WHERE post_drafts.post_id = posts.postId)");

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
}

fn first_page() -> u32 {
    1
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

fn comma_separated<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<i32>, D::Error> {
    String::deserialize(deserializer)?
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(|id| id.parse().map_err(serde::de::Error::custom))
        .collect()
}

impl PostFilter {
    pub fn keyword(&self) -> Option<&str> {
        self.keyword.as_deref().map(str::trim).filter(|keyword| !keyword.is_empty())
    }

    fn push_conditions(&self, query: &mut QueryBuilder<MySql>, audience: Audience, now: Timestamp) {
        query.push(" WHERE TRUE");
        match (audience, self.status) {
            (Audience::Public, _) => push_status(query, StatusFilter::Published, now),
            (Audience::Admin, Some(status)) => push_status(query, status, now),
            (Audience::Admin, None) => {
                match self.is_published {
                    Some(true) => {
                        query.push(" AND posts.isPublished AND posts.published_at <= ").push_bind(now);
                    }
                    Some(false) => push_status(query, StatusFilter::Draft, now),
                    None => {}
                }
                if let Some(is_hide) = self.is_hide {
                    query.push(" AND posts.isHide = ").push_bind(is_hide);
                }
            }
        }
        if let Some(keyword) = self.keyword() {
            let pattern = format!("%{}%", escape_like(keyword));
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
        if let Some(category_id) = self.category_id {
            query.push(" AND posts.categoryId = ").push_bind(category_id);
        }
        self.push_tags(query);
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

fn escape_like(text: &str) -> String {
    text.replace('\\', r"\\").replace('%', r"\%").replace('_', r"\_")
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
    has_draft: bool,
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
    tag_ids: Vec<i32>,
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
            has_draft: self.has_draft,
        }
    }
}

/// Identifies the stored state of a post and its draft, so that writers notice each other's changes.
pub fn format_revision(post: i32, draft: Option<i32>) -> String {
    format!("{post}.{}", draft.unwrap_or(NO_DRAFT_REVISION))
}

impl Blog {
    pub async fn posts(&self, filter: &PostFilter, audience: Audience) -> Result<(Vec<PostItem>, i64)> {
        let now = Timestamp::now();
        let mut rows = QueryBuilder::new(match audience {
            Audience::Public => SELECT_POSTS,
            Audience::Admin => SELECT_POSTS_WITH_DRAFTS,
        });
        filter.push_conditions(&mut rows, audience, now);
        filter.push_order(&mut rows, audience);
        rows.push(" LIMIT ")
            .push_bind(filter.limit)
            .push(" OFFSET ")
            .push_bind(u64::from(filter.page - 1) * u64::from(filter.limit));

        let mut total = QueryBuilder::new("SELECT COUNT(*) FROM posts");
        filter.push_conditions(&mut total, audience, now);

        let (rows, total) = tokio::try_join!(
            rows.build_query_as::<PostRow>().fetch_all(&self.database),
            total.build_query_scalar().fetch_one(&self.database)
        )?;
        let items = rows.into_iter().map(|row| row.into_item(now, &filter.view)).collect();
        Ok((items, total))
    }

    /// Finds a post and counts the view when everyone may see it.
    pub async fn post(&self, id: i32, audience: Audience) -> Result<PostDetail> {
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
        if public_since.is_some() {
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
            SELECT title, description, category_id, tag_ids AS "tag_ids: Json<Vec<i32>>", is_notice AS "is_notice: bool",
                   is_hide AS "is_hide: bool", is_comment AS "is_comment: bool", revision, base_revision, saved_at
            FROM post_drafts
            WHERE post_id = ?
            "#,
            id
        );
        let (row, draft) = tokio::try_join!(self.post_row(id, Audience::Admin), async {
            Ok(draft.fetch_optional(&self.database).await?)
        })?;
        let row = row.ok_or(AppError::BlogPostNotFound)?;
        let images = self.post_images(&row.description).await?;
        let post_revision = row.revision;
        Ok(PostEditor {
            revision: format_revision(post_revision, draft.as_ref().map(|draft| draft.revision)),
            post: PostWithImages {
                item: row.into_item(Timestamp::now(), &View::Full),
                images,
            },
            draft: draft.map(|draft| PostDraft {
                title: draft.title,
                description: draft.description,
                category_id: draft.category_id,
                tag_ids: draft.tag_ids.map_or(Vec::new(), |tag_ids| tag_ids.0),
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
        let mut query = QueryBuilder::new(match audience {
            Audience::Public => SELECT_POSTS,
            Audience::Admin => SELECT_POSTS_WITH_DRAFTS,
        });
        query.push(" WHERE posts.postId = ").push_bind(id);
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

    #[test]
    fn escapes_wildcards_in_keywords() {
        assert_eq!(escape_like(r"100%_\"), r"100\%\_\\");
    }
}
