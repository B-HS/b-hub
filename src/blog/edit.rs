use chrono::{DateTime, TimeDelta, Utc};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    Blog,
    post::{PostStatus, format_revision},
};
use crate::{
    error::{AppError, InvalidField, Result, is_duplicate},
    extract::{Patch, Reason},
    time::Timestamp,
};

const EARLIEST_PUBLICATION: DateTime<Utc> = DateTime::from_timestamp(946_684_800, 0).expect("2000-01-01 is a valid date");
const MAX_SCHEDULE_AHEAD: TimeDelta = TimeDelta::days(366);
const FIRST_DRAFT_REVISION: i32 = 1;
/// The name that requests have for the time at which a post becomes public.
const PUBLICATION_TIME: &str = "publishedAt";

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewPost {
    #[serde(default)]
    #[garde(length(chars, max = 255))]
    title: String,
    #[serde(default)]
    #[garde(length(chars, max = 300_000))]
    description: String,
    category_id: Option<i32>,
    #[serde(default)]
    #[garde(length(max = 50), inner(range(min = 1)))]
    tag_ids: Vec<i32>,
    #[serde(default)]
    is_notice: bool,
    #[serde(default)]
    is_hide: bool,
    #[serde(default = "yes")]
    is_comment: bool,
    #[serde(default)]
    is_published: bool,
    published_at: Option<Timestamp>,
    /// Editors choose one for each new post, so that sending it again does not create another.
    create_key: Option<Uuid>,
}

fn yes() -> bool {
    true
}

/// Changes to individual fields of a post. Everything left out stays as it is.
#[derive(Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PostChanges {
    #[garde(inner(length(chars, min = 1, max = 255)))]
    title: Option<String>,
    #[garde(inner(length(chars, min = 1, max = 300_000)))]
    description: Option<String>,
    #[garde(inner(range(min = 1)))]
    category_id: Option<i32>,
    #[garde(inner(length(max = 50), inner(range(min = 1))))]
    tag_ids: Option<Vec<i32>>,
    is_published: Option<bool>,
    is_hide: Option<bool>,
    is_notice: Option<bool>,
    is_comment: Option<bool>,
    /// `null` publishes a scheduled post right away.
    #[serde(default)]
    published_at: Patch<Timestamp>,
    revision: Option<String>,
}

/// A property of a post that is either on or off.
#[derive(Clone, Copy, Debug)]
pub enum PostFlag {
    Published,
    Hidden,
    Notice,
    Comments,
}

impl NewPost {
    /// A post that nobody but its writers sees. The same key does not make another one.
    pub fn draft(key: Uuid, title: String, description: String) -> Self {
        Self {
            title,
            description,
            category_id: None,
            tag_ids: Vec::new(),
            is_notice: false,
            is_hide: false,
            is_comment: true,
            is_published: false,
            published_at: None,
            create_key: Some(key),
        }
    }
}

impl WrittenPost {
    /// Which post it is, and the revision that comes next.
    pub fn into_parts(self) -> (i32, String) {
        (self.post_id, self.revision)
    }
}

impl BasedOn {
    pub fn new(revision: String, force: bool) -> Self {
        Self { revision, force }
    }
}

impl StoredDraft {
    pub fn revision(&self) -> &str {
        &self.revision
    }
}

impl PostChanges {
    fn toggling(flag: PostFlag, post: &LockedPost) -> Self {
        let mut changes = Self::default();
        match flag {
            PostFlag::Published => changes.is_published = Some(!post.is_published),
            PostFlag::Hidden => changes.is_hide = Some(!post.is_hide),
            PostFlag::Notice => changes.is_notice = Some(!post.is_notice),
            PostFlag::Comments => changes.is_comment = Some(!post.is_comment),
        }
        changes
    }

    pub fn hide(is_hide: bool) -> Self {
        Self {
            is_hide: Some(is_hide),
            ..Self::default()
        }
    }
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PostContent {
    #[garde(length(chars, max = 255))]
    title: String,
    #[garde(length(chars, max = 300_000))]
    description: String,
    #[garde(inner(range(min = 1)))]
    category_id: Option<i32>,
    #[garde(length(max = 50), inner(range(min = 1)))]
    tag_ids: Vec<i32>,
    is_notice: bool,
    is_hide: bool,
    is_comment: bool,
}

/// Comes with the complete content of the editor, which is only stored when nobody else changed the post since `revision`.
#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct BasedOn {
    revision: String,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Publication {
    #[garde(dive)]
    content: PostContent,
    published_at: Option<Timestamp>,
}

#[derive(Deserialize, Validate)]
pub struct EditedContent {
    #[garde(dive)]
    content: PostContent,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WrittenPost {
    post_id: i32,
    status: PostStatus,
    published_at: Option<Timestamp>,
    revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum DraftTarget {
    /// The post is not public, so it was changed itself.
    Post,
    /// The post is public, so the changes are kept aside until they are published.
    Draft,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredDraft {
    post_id: i32,
    target: DraftTarget,
    revision: String,
    saved_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardedDraft {
    post_id: i32,
    discarded: bool,
    revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnpublishedPost {
    post_id: i32,
    status: PostStatus,
    revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedPost {
    post_id: i32,
}

/// A post that is locked until the end of the transaction.
struct LockedPost {
    id: i32,
    title: String,
    description: String,
    category_id: Option<i32>,
    is_published: bool,
    is_hide: bool,
    is_notice: bool,
    is_comment: bool,
    published_at: Option<Timestamp>,
    updated_at: Timestamp,
    revision: i32,
    draft: Option<LockedDraft>,
}

struct LockedDraft {
    title: String,
    description: String,
    category_id: Option<i32>,
    tag_ids: Option<Vec<i32>>,
    revision: i32,
}

impl LockedPost {
    async fn load(connection: &mut MySqlConnection, id: i32) -> Result<Self> {
        let row = sqlx::query!(
            r#"
            SELECT posts.title, posts.description, posts.categoryId AS category_id, posts.isPublished AS "is_published: bool",
                   posts.isHide AS "is_hide: bool", posts.isNotice AS "is_notice: bool", posts.isComment AS "is_comment: bool",
                   posts.published_at, posts.updated_at, posts.revision, post_drafts.title AS "draft_title?",
                   post_drafts.description AS "draft_description?", post_drafts.category_id AS "draft_category_id?",
                   post_drafts.tag_ids AS "draft_tag_ids?: Json<Vec<i32>>", post_drafts.revision AS "draft_revision?"
            FROM posts
            LEFT JOIN post_drafts ON post_drafts.post_id = posts.postId
            WHERE posts.postId = ?
            FOR UPDATE OF posts
            "#,
            id
        )
        .fetch_optional(connection)
        .await?
        .ok_or(AppError::BlogPostNotFound)?;
        let draft = row
            .draft_title
            .zip(row.draft_description)
            .zip(row.draft_revision)
            .map(|((title, description), revision)| LockedDraft {
                title,
                description,
                category_id: row.draft_category_id,
                tag_ids: row.draft_tag_ids.map(|tag_ids| tag_ids.0),
                revision,
            });
        Ok(Self {
            id,
            title: row.title,
            description: row.description,
            category_id: row.category_id,
            is_published: row.is_published,
            is_hide: row.is_hide,
            is_notice: row.is_notice,
            is_comment: row.is_comment,
            published_at: row.published_at,
            updated_at: row.updated_at,
            revision: row.revision,
            draft,
        })
    }

    fn status(&self, now: Timestamp) -> PostStatus {
        PostStatus::at(now, self.is_published, self.published_at)
    }

    fn format_revision(&self) -> String {
        format_revision(self.revision, self.draft.as_ref().map(|draft| draft.revision))
    }

    fn check_revision(&self, based_on: &BasedOn) -> Result<()> {
        if based_on.force || based_on.revision == self.format_revision() {
            Ok(())
        } else {
            Err(AppError::BlogPostConflict)
        }
    }

    fn check_publishable(&self, parent: &str) -> Result<()> {
        check_publishable(parent, &self.title, &self.description, self.category_id)
    }

    fn set_content(&mut self, content: PostContent) {
        self.title = content.title;
        self.description = content.description;
        self.category_id = content.category_id;
        self.is_notice = content.is_notice;
        self.is_hide = content.is_hide;
        self.is_comment = content.is_comment;
    }

    /// Makes the post public at the requested time. Without one, posts that are already public keep theirs.
    fn publish(&mut self, requested: Option<Timestamp>, now: Timestamp) -> Result<()> {
        let is_public_already = self.status(now) == PostStatus::Published;
        self.published_at = match requested {
            Some(requested) if is_public_already && requested > now => {
                return Err(AppError::invalid_field(PUBLICATION_TIME, Reason::InvalidValue));
            }
            Some(requested) => Some(check_publication_time(requested, now)?),
            None => self.published_at.filter(|published_at| *published_at <= now).or(Some(now)),
        };
        self.is_published = true;
        Ok(())
    }

    /// Hides the post again. It keeps the time at which it was public first.
    fn unpublish(&mut self, now: Timestamp) {
        self.is_published = false;
        self.published_at = self.published_at.filter(|published_at| *published_at <= now);
    }

    async fn store(&mut self, connection: &mut MySqlConnection) -> Result<()> {
        self.revision += 1;
        sqlx::query!(
            "
            UPDATE posts
            SET title = ?, description = ?, categoryId = ?, isPublished = ?, isHide = ?, isNotice = ?, isComment = ?,
                published_at = ?, updated_at = ?, revision = ?
            WHERE postId = ?
            ",
            self.title,
            self.description,
            self.category_id,
            self.is_published,
            self.is_hide,
            self.is_notice,
            self.is_comment,
            self.published_at,
            self.updated_at,
            self.revision,
            self.id
        )
        .execute(connection)
        .await?;
        Ok(())
    }

    async fn delete_draft(&mut self, connection: &mut MySqlConnection) -> Result<()> {
        if self.draft.take().is_some() {
            sqlx::query!("DELETE FROM post_drafts WHERE post_id = ?", self.id)
                .execute(connection)
                .await?;
        }
        Ok(())
    }

    /// Replaces the whole post. Its draft is obsolete afterwards.
    async fn overwrite(&mut self, connection: &mut MySqlConnection, tag_ids: &[i32]) -> Result<()> {
        check_category(connection, self.category_id).await?;
        self.store(connection).await?;
        replace_tags(connection, self.id, tag_ids).await?;
        self.delete_draft(connection).await
    }

    async fn store_draft(&self, connection: &mut MySqlConnection, content: PostContent, now: Timestamp) -> Result<String> {
        check_category(connection, content.category_id).await?;
        let tag_ids = Json(existing_tags(connection, content.tag_ids).await?);
        let revision = self.draft.as_ref().map_or(FIRST_DRAFT_REVISION, |draft| draft.revision + 1);
        sqlx::query!(
            "
            INSERT INTO post_drafts (post_id, title, description, category_id, tag_ids, is_notice, is_hide, is_comment,
                                     revision, base_revision, saved_at, created_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) AS saved
            ON DUPLICATE KEY UPDATE title = saved.title, description = saved.description, category_id = saved.category_id,
                                    tag_ids = saved.tag_ids, is_notice = saved.is_notice, is_hide = saved.is_hide,
                                    is_comment = saved.is_comment, revision = saved.revision, saved_at = saved.saved_at
            ",
            self.id,
            content.title,
            content.description,
            content.category_id,
            tag_ids,
            content.is_notice,
            content.is_hide,
            content.is_comment,
            revision,
            self.revision,
            now,
            now
        )
        .execute(connection)
        .await?;
        Ok(format_revision(self.revision, Some(revision)))
    }
}

/// Public posts need a title, a text and a category. The request has them in `parent`, or else at the top.
fn check_publishable(parent: &str, title: &str, description: &str, category_id: Option<i32>) -> Result<()> {
    let missing: Vec<_> = [
        ("title", title.trim().is_empty()),
        ("description", description.trim().is_empty()),
        ("categoryId", category_id.is_none()),
    ]
    .into_iter()
    .filter(|(_, is_missing)| *is_missing)
    .map(|(name, _)| InvalidField::new(format!("{parent}{name}"), Reason::Required))
    .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(AppError::invalid_fields(missing))
    }
}

fn check_publication_time(requested: Timestamp, now: Timestamp) -> Result<Timestamp> {
    if requested.utc() < EARLIEST_PUBLICATION || requested > now + MAX_SCHEDULE_AHEAD {
        return Err(AppError::invalid_field(PUBLICATION_TIME, Reason::OutOfRange));
    }
    Ok(requested.whole_second())
}

async fn check_category(connection: &mut MySqlConnection, category_id: Option<i32>) -> Result<()> {
    let Some(category_id) = category_id else {
        return Ok(());
    };
    sqlx::query_scalar!("SELECT categoryId FROM categories WHERE categoryId = ?", category_id)
        .fetch_optional(connection)
        .await?
        .map(drop)
        .ok_or(AppError::BlogCategoryNotFound)
}

/// Keeps the tags that exist, each of them once.
async fn existing_tags(connection: &mut MySqlConnection, tag_ids: Vec<i32>) -> Result<Vec<i32>> {
    if tag_ids.is_empty() {
        return Ok(tag_ids);
    }
    let rows = sqlx::query_scalar!(
        r#"
        SELECT tags.tagId
        FROM JSON_TABLE(?, '$[*]' COLUMNS (position FOR ORDINALITY, tag_id INT PATH '$')) AS wanted
        JOIN tags ON tags.tagId = wanted.tag_id
        GROUP BY tags.tagId
        ORDER BY MIN(wanted.position)
        "#,
        serde_json::to_string(&tag_ids)?
    )
    .fetch_all(connection)
    .await?;
    Ok(rows)
}

async fn replace_tags(connection: &mut MySqlConnection, post_id: i32, tag_ids: &[i32]) -> Result<()> {
    let tag_ids = serde_json::to_string(tag_ids)?;
    sqlx::query!(
        "DELETE FROM post_tags WHERE postId = ? AND tagId NOT IN
             (SELECT tag_id FROM JSON_TABLE(?, '$[*]' COLUMNS (tag_id INT PATH '$')) AS wanted)",
        post_id,
        tag_ids
    )
    .execute(&mut *connection)
    .await?;
    add_tags(connection, post_id, &tag_ids).await
}

/// Adds the tags of a JSON list that exist and are not there yet.
async fn add_tags(connection: &mut MySqlConnection, post_id: i32, tag_ids: &str) -> Result<()> {
    sqlx::query!(
        "
        INSERT INTO post_tags (postId, tagId)
        SELECT DISTINCT ?, tags.tagId
        FROM JSON_TABLE(?, '$[*]' COLUMNS (tag_id INT PATH '$')) AS wanted
        JOIN tags ON tags.tagId = wanted.tag_id
        LEFT JOIN post_tags AS present ON present.postId = ? AND present.tagId = tags.tagId
        WHERE present.tagId IS NULL
        ",
        post_id,
        tag_ids,
        post_id
    )
    .execute(connection)
    .await?;
    Ok(())
}

impl Blog {
    /// Creates a post. If there is already one with the same key, that one is returned as it is now.
    pub async fn create_post(&self, post: NewPost) -> Result<WrittenPost> {
        let create_key = post.create_key.map(|key| key.to_string());
        if let Some(existing) = self.find_created(create_key.as_deref()).await? {
            return Ok(existing);
        }

        let now = Timestamp::now().whole_second();
        let published_at = if post.is_published {
            check_publishable("", &post.title, &post.description, post.category_id)?;
            let requested = post
                .published_at
                .map(|requested| check_publication_time(requested, now))
                .transpose()?;
            Some(requested.unwrap_or(now))
        } else {
            None
        };

        let mut transaction = self.database.begin().await?;
        check_category(&mut transaction, post.category_id).await?;
        let inserted = sqlx::query!(
            "
            INSERT INTO posts (title, description, categoryId, isNotice, isHide, isComment, isPublished, published_at, created_at,
                               updated_at, create_key)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ",
            post.title,
            post.description,
            post.category_id,
            post.is_notice,
            post.is_hide,
            post.is_comment,
            post.is_published,
            published_at,
            now,
            now,
            create_key
        )
        .execute(&mut *transaction)
        .await;
        let inserted = match inserted {
            Err(error) if is_duplicate(&error) => {
                transaction.rollback().await?;
                return Ok(self.find_created(create_key.as_deref()).await?.ok_or(error)?);
            }
            inserted => inserted?,
        };
        let post_id = i32::try_from(inserted.last_insert_id()).expect("postId is an INT column");
        if !post.tag_ids.is_empty() {
            add_tags(&mut transaction, post_id, &serde_json::to_string(&post.tag_ids)?).await?;
        }
        transaction.commit().await?;

        Ok(WrittenPost {
            post_id,
            status: PostStatus::at(now, post.is_published, published_at),
            published_at,
            revision: format_revision(0, None),
        })
    }

    async fn find_created(&self, create_key: Option<&str>) -> sqlx::Result<Option<WrittenPost>> {
        let Some(create_key) = create_key else {
            return Ok(None);
        };
        let row = sqlx::query!(
            r#"
            SELECT posts.postId AS post_id, posts.isPublished AS "is_published: bool", posts.published_at, posts.revision,
                   post_drafts.revision AS "draft_revision?"
            FROM posts
            LEFT JOIN post_drafts ON post_drafts.post_id = posts.postId
            WHERE posts.create_key = ?
            "#,
            create_key
        )
        .fetch_optional(&self.database)
        .await?;
        Ok(row.map(|row| WrittenPost {
            post_id: row.post_id,
            status: PostStatus::at(Timestamp::now(), row.is_published, row.published_at),
            published_at: row.published_at,
            revision: format_revision(row.revision, row.draft_revision),
        }))
    }

    pub async fn update_post(&self, id: i32, changes: PostChanges) -> Result<WrittenPost> {
        self.change_post(id, |_| changes).await
    }

    /// Turns a property of a post on or off, whatever it is now.
    pub async fn toggle_post(&self, id: i32, flag: PostFlag) -> Result<WrittenPost> {
        self.change_post(id, |post| PostChanges::toggling(flag, post)).await
    }

    async fn change_post(&self, id: i32, decide: impl FnOnce(&LockedPost) -> PostChanges) -> Result<WrittenPost> {
        let now = Timestamp::now().whole_second();
        let mut transaction = self.database.begin().await?;
        let mut post = LockedPost::load(&mut transaction, id).await?;
        let changes = decide(&post);
        if changes.revision.is_some_and(|revision| revision != post.format_revision()) {
            return Err(AppError::BlogPostConflict);
        }

        let was_published = post.is_published;
        let is_published = changes.is_published.unwrap_or(was_published);
        let is_withdrawn = was_published && !is_published;
        let draft = post.draft.as_ref().filter(|_| is_withdrawn);

        let title = changes.title.or_else(|| Some(draft?.title.clone()));
        let description = changes.description.or_else(|| Some(draft?.description.clone()));
        let category_id = changes.category_id.map(Some).or_else(|| Some(draft?.category_id));
        let tag_ids = changes.tag_ids.or_else(|| draft?.tag_ids.clone());
        let has_new_content = title.is_some() || description.is_some() || category_id.is_some() || tag_ids.is_some();
        if let Some(Some(category_id)) = category_id {
            check_category(&mut transaction, Some(category_id)).await?;
        }

        post.title = title.unwrap_or(post.title);
        post.description = description.unwrap_or(post.description);
        post.category_id = category_id.unwrap_or(post.category_id);
        post.is_notice = changes.is_notice.unwrap_or(post.is_notice);
        post.is_hide = changes.is_hide.unwrap_or(post.is_hide);
        post.is_comment = changes.is_comment.unwrap_or(post.is_comment);
        if has_new_content {
            post.updated_at = now;
        }
        if is_published && (has_new_content || !was_published) {
            post.check_publishable("")?;
        }
        match changes.published_at {
            _ if !is_published => post.unpublish(now),
            Patch::Keep if was_published => {}
            Patch::Keep | Patch::Clear => post.publish(None, now)?,
            Patch::Set(requested) => post.publish(Some(requested), now)?,
        }

        post.store(&mut transaction).await?;
        if let Some(tag_ids) = tag_ids {
            replace_tags(&mut transaction, id, &tag_ids).await?;
        }
        if is_withdrawn {
            post.delete_draft(&mut transaction).await?;
        }
        transaction.commit().await?;

        Ok(WrittenPost {
            post_id: id,
            status: post.status(now),
            published_at: post.published_at,
            revision: post.format_revision(),
        })
    }

    pub async fn save_draft(&self, id: i32, content: PostContent, based_on: &BasedOn) -> Result<StoredDraft> {
        let now = Timestamp::now().whole_second();
        let mut transaction = self.database.begin().await?;
        let mut post = LockedPost::load(&mut transaction, id).await?;
        post.check_revision(based_on)?;

        let status = post.status(now);
        let (target, revision) = if status == PostStatus::Published {
            (DraftTarget::Draft, post.store_draft(&mut transaction, content, now).await?)
        } else {
            if status == PostStatus::Scheduled {
                check_publishable("", &content.title, &content.description, content.category_id)?;
            }
            let tag_ids = content.tag_ids.clone();
            post.set_content(content);
            post.updated_at = now;
            post.overwrite(&mut transaction, &tag_ids).await?;
            (DraftTarget::Post, post.format_revision())
        };
        transaction.commit().await?;

        Ok(StoredDraft {
            post_id: id,
            target,
            revision,
            saved_at: now,
        })
    }

    /// Writes another text into a post, and leaves everything else as it is. Visitors see nothing of it: it is kept aside when the post is
    /// public, and refused when the post is going to be without anybody looking at it again.
    pub async fn rewrite_draft(&self, id: i32, title: String, description: String, based_on: &BasedOn) -> Result<StoredDraft> {
        let now = Timestamp::now().whole_second();
        let mut transaction = self.database.begin().await?;
        let mut post = LockedPost::load(&mut transaction, id).await?;
        post.check_revision(based_on)?;
        let (target, revision) = match post.status(now) {
            PostStatus::Scheduled => return Err(AppError::BlogPostConflict),
            PostStatus::Published => {
                let draft = post.draft.as_ref();
                let flags = sqlx::query!(
                    r#"SELECT is_notice AS "is_notice: bool", is_hide AS "is_hide: bool", is_comment AS "is_comment: bool"
                       FROM post_drafts WHERE post_id = ?"#,
                    id
                );
                let flags = flags.fetch_optional(&mut *transaction).await?;
                let tag_ids = match draft.and_then(|draft| draft.tag_ids.clone()) {
                    Some(tag_ids) => tag_ids,
                    None => {
                        sqlx::query_scalar!("SELECT tagId FROM post_tags WHERE postId = ? ORDER BY tagId", id)
                            .fetch_all(&mut *transaction)
                            .await?
                    }
                };
                let content = PostContent {
                    title,
                    description,
                    category_id: draft.map_or(post.category_id, |draft| draft.category_id),
                    tag_ids,
                    is_notice: flags.as_ref().map_or(post.is_notice, |flags| flags.is_notice),
                    is_hide: flags.as_ref().map_or(post.is_hide, |flags| flags.is_hide),
                    is_comment: flags.as_ref().map_or(post.is_comment, |flags| flags.is_comment),
                };
                (DraftTarget::Draft, post.store_draft(&mut transaction, content, now).await?)
            }
            PostStatus::Draft => {
                (post.title, post.description, post.updated_at) = (title, description, now);
                post.store(&mut transaction).await?;
                (DraftTarget::Post, post.format_revision())
            }
        };
        transaction.commit().await?;
        Ok(StoredDraft {
            post_id: id,
            target,
            revision,
            saved_at: now,
        })
    }

    pub async fn discard_draft(&self, id: i32) -> Result<DiscardedDraft> {
        let mut transaction = self.database.begin().await?;
        let mut post = LockedPost::load(&mut transaction, id).await?;
        let discarded = post.draft.is_some();
        if discarded {
            post.delete_draft(&mut transaction).await?;
            post.store(&mut transaction).await?;
        }
        transaction.commit().await?;
        Ok(DiscardedDraft {
            post_id: id,
            discarded,
            revision: post.format_revision(),
        })
    }

    pub async fn publish_post(&self, id: i32, publication: Publication, based_on: &BasedOn) -> Result<WrittenPost> {
        let now = Timestamp::now().whole_second();
        let mut transaction = self.database.begin().await?;
        let mut post = LockedPost::load(&mut transaction, id).await?;
        post.check_revision(based_on)?;

        let tag_ids = publication.content.tag_ids.clone();
        post.set_content(publication.content);
        post.check_publishable("content.")?;
        post.publish(publication.published_at, now)?;
        post.updated_at = now;
        post.overwrite(&mut transaction, &tag_ids).await?;
        transaction.commit().await?;

        Ok(WrittenPost {
            post_id: id,
            status: post.status(now),
            published_at: post.published_at,
            revision: post.format_revision(),
        })
    }

    pub async fn unpublish_post(&self, id: i32, EditedContent { content }: EditedContent, based_on: &BasedOn) -> Result<UnpublishedPost> {
        let now = Timestamp::now().whole_second();
        let mut transaction = self.database.begin().await?;
        let mut post = LockedPost::load(&mut transaction, id).await?;
        post.check_revision(based_on)?;

        let tag_ids = content.tag_ids.clone();
        post.set_content(content);
        post.unpublish(now);
        post.updated_at = now;
        post.overwrite(&mut transaction, &tag_ids).await?;
        transaction.commit().await?;

        Ok(UnpublishedPost {
            post_id: id,
            status: post.status(now),
            revision: post.format_revision(),
        })
    }

    /// Deletes a post with its comments. Its tags and draft go with it.
    pub async fn delete_post(&self, id: i32) -> Result<DeletedPost> {
        let mut transaction = self.database.begin().await?;
        sqlx::query!("DELETE FROM comments WHERE postId = ?", id)
            .execute(&mut *transaction)
            .await?;
        let deleted = sqlx::query!("DELETE FROM posts WHERE postId = ?", id)
            .execute(&mut *transaction)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::BlogPostNotFound);
        }
        transaction.commit().await?;
        Ok(DeletedPost { post_id: id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(is_published: bool, published_at: Option<Timestamp>) -> LockedPost {
        LockedPost {
            id: 1,
            title: "제목".to_owned(),
            description: "본문".to_owned(),
            category_id: Some(1),
            is_published,
            is_hide: false,
            is_notice: false,
            is_comment: true,
            published_at,
            updated_at: Timestamp::now(),
            revision: 3,
            draft: None,
        }
    }

    fn fields(result: Result<()>) -> Vec<(String, Reason)> {
        match result {
            Err(AppError::ValidationError(invalid)) => invalid.fields.into_iter().map(|field| (field.path, field.reason)).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn keeps_the_first_publication_time() {
        let now = Timestamp::now().whole_second();
        let before = now - TimeDelta::days(1);
        let later = now + TimeDelta::days(1);

        let mut public = post(true, Some(before));
        public.publish(None, now).unwrap();
        assert_eq!(public.published_at, Some(before));
        public.unpublish(now);
        assert_eq!((public.is_published, public.published_at), (false, Some(before)));

        let mut scheduled = post(true, Some(later));
        scheduled.publish(None, now).unwrap();
        assert_eq!(scheduled.published_at, Some(now));

        let mut scheduled = post(true, Some(later));
        scheduled.unpublish(now);
        assert_eq!(scheduled.published_at, None);
    }

    #[test]
    fn refuses_impossible_publication_times() {
        let now = Timestamp::now().whole_second();
        let refuse = |mut post: LockedPost, requested| fields(post.publish(requested, now));
        let expected = |reason| vec![("publishedAt".to_owned(), reason)];
        assert_eq!(
            refuse(post(true, Some(now)), Some(now + TimeDelta::days(1))),
            expected(Reason::InvalidValue)
        );
        for requested in [
            now + TimeDelta::days(366) + TimeDelta::seconds(1),
            "1999-12-31T23:59:59Z".parse().unwrap(),
        ] {
            assert_eq!(refuse(post(false, None), Some(requested)), expected(Reason::OutOfRange));
        }
        for requested in [now + TimeDelta::days(366), "2000-01-01T00:00:00Z".parse().unwrap()] {
            assert_eq!(refuse(post(false, None), Some(requested)), []);
        }
    }

    #[test]
    fn needs_everything_to_publish() {
        assert!(check_publishable("", "제목", "본문", Some(1)).is_ok());
        for (parent, title, description, category_id, missing) in [
            ("", " ", "본문", Some(1), &["title"][..]),
            ("", "제목", "\n", Some(1), &["description"]),
            ("", "제목", "본문", None, &["categoryId"]),
            (
                "content.",
                "",
                "",
                None,
                &["content.title", "content.description", "content.categoryId"],
            ),
        ] {
            let found = fields(check_publishable(parent, title, description, category_id));
            let expected: Vec<_> = missing.iter().map(|path| ((*path).to_owned(), Reason::Required)).collect();
            assert_eq!(found, expected);
        }
    }

    #[test]
    fn takes_new_posts_with_and_without_a_key() {
        let key = |body: &str| serde_json::from_str::<NewPost>(body).map(|post| post.create_key.map(|key| key.to_string()));
        assert_eq!(key("{}").unwrap(), None);
        assert_eq!(key(r#"{"createKey":null}"#).unwrap(), None);
        assert_eq!(
            key(r#"{"createKey":"0F8FAD5B-D9CB-469F-A165-70867728950E"}"#).unwrap().as_deref(),
            Some("0f8fad5b-d9cb-469f-a165-70867728950e")
        );
        for body in [r#"{"createKey":""}"#, r#"{"createKey":"first"}"#, r#"{"createKey":1}"#] {
            assert!(key(body).is_err(), "{body}");
        }
    }

    #[test]
    fn detects_changes_made_elsewhere() {
        let based_on = |revision: &str, force| BasedOn {
            revision: revision.to_owned(),
            force,
        };
        let post = post(true, None);
        assert!(post.check_revision(&based_on("3.0", false)).is_ok());
        assert!(post.check_revision(&based_on("2.0", false)).is_err());
        assert!(post.check_revision(&based_on("2.0", true)).is_ok());
    }
}
