use axum::{Router, extract::State, routing::get};
use chrono::Utc;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;

use crate::{
    AppState,
    access::{Action, Resource, action, resource},
    error::{Result, is_duplicate},
    extract::{CurrentUser, Permitted, ValidJson},
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/tags", get(list).post(create))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    tag_id: i32,
    tag: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagListItem {
    tag_id: i32,
    tag: String,
    post_count: i64,
}

#[derive(Serialize)]
pub struct TagList {
    tags: Vec<TagListItem>,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct NewTag {
    #[garde(length(chars, min = 1, max = 255))]
    tag: String,
}

/// Lists tags with their number of public posts. Tags without one are visible to administrators only.
pub async fn list(user: Option<CurrentUser>, State(database): State<MySqlPool>) -> Result<Success<TagList>> {
    let includes_unused = user.is_some_and(|user| user.can(Resource::Taxonomy, Action::Read));
    let mut tags = sqlx::query_as!(
        TagListItem,
        r#"
        SELECT tags.tagId AS tag_id, tags.tag, COUNT(posts.postId) AS post_count
        FROM tags
        LEFT JOIN post_tags ON post_tags.tagId = tags.tagId
        LEFT JOIN posts ON posts.postId = post_tags.postId
                       AND posts.isPublished AND NOT posts.isHide AND posts.published_at <= ?
        GROUP BY tags.tagId
        ORDER BY tags.tagId
        "#,
        Utc::now()
    )
    .fetch_all(&database)
    .await?;
    tags.retain(|tag| includes_unused || tag.post_count > 0);
    Ok(Success(TagList { tags }))
}

/// Finds the tag of a name, whatever its case. Accents and the marks of kana make another name.
/// The query says so itself, because the column might not do so yet.
async fn find(database: &MySqlPool, tag: &str) -> sqlx::Result<Option<Tag>> {
    sqlx::query_as!(
        Tag,
        "SELECT tagId AS tag_id, tag FROM tags WHERE tag = ? COLLATE utf8mb4_0900_as_ci ORDER BY tagId LIMIT 1",
        tag
    )
    .fetch_optional(database)
    .await
}

/// Creates a tag unless there is one of that name, which is returned instead.
pub async fn create(
    _: Permitted<resource::Taxonomy, action::Write>,
    State(database): State<MySqlPool>,
    ValidJson(NewTag { tag }): ValidJson<NewTag>,
) -> Result<Success<Tag>> {
    if let Some(existing) = find(&database, &tag).await? {
        return Ok(Success(existing));
    }
    let inserted = match sqlx::query!("INSERT INTO tags (tag) VALUES (?)", tag).execute(&database).await {
        Err(error) if is_duplicate(&error) => {
            let existing = find(&database, &tag).await?.ok_or(error)?;
            return Ok(Success(existing));
        }
        inserted => inserted?,
    };
    let tag_id = i32::try_from(inserted.last_insert_id()).expect("tagId is an INT column");
    Ok(Success(Tag { tag_id, tag }))
}
