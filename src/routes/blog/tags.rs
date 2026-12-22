use axum::extract::State;
use chrono::Utc;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;

use crate::{
    access::{Action, Resource, action, resource},
    error::Result,
    extract::{CurrentUser, Permitted, ValidJson},
    response::Success,
};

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

pub async fn create(
    _: Permitted<resource::Taxonomy, action::Write>,
    State(database): State<MySqlPool>,
    ValidJson(NewTag { tag }): ValidJson<NewTag>,
) -> Result<Success<Tag>> {
    let inserted = sqlx::query!("INSERT INTO tags (tag) VALUES (?)", tag).execute(&database).await?;
    let tag_id = i32::try_from(inserted.last_insert_id()).expect("tagId is an INT column");
    Ok(Success(Tag { tag_id, tag }))
}
