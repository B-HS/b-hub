use std::collections::HashMap;

use axum::{
    Router,
    extract::State,
    routing::{delete, get, post},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlPool, QueryBuilder};
use uuid::Uuid;

use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    extract::{CurrentUser, Id, Permitted, ValidJson, ValidQuery},
    response::Success,
    storage::Storage,
    time::Timestamp,
};

const DEFAULT_SIZE: u32 = 20;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/messages", post(create))
        .route("/messages/{id}", delete(remove))
        .route("/messages/user/{id}", get(list))
        .route("/messages/user/{id}/profile", get(profile))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    id: String,
    user_id: String,
    body: String,
    reply_to_id: Option<String>,
    retweet_of_id: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
    deleted_at: Option<Timestamp>,
    images: Vec<MessageImage>,
    user: Author,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MessageImage {
    id: String,
    url: String,
    mime_type: String,
    width: Option<i32>,
    height: Option<i32>,
}

#[derive(FromRow)]
struct ImageRow {
    message_id: String,
    id: String,
    r2_key: String,
    mime_type: String,
    width: Option<i32>,
    height: Option<i32>,
}

#[derive(Serialize)]
struct Author {
    id: String,
    name: String,
    image: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePage {
    content: Vec<Message>,
    total_elements: i64,
    total_pages: i64,
    prev: Option<u32>,
    next: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    id: String,
    name: String,
    image: Option<String>,
    followers_count: i64,
    following_count: i64,
}

#[derive(Deserialize, Validate)]
pub struct PageQuery {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_size")]
    #[garde(range(min = 1, max = 100))]
    size: u32,
}

fn first_page() -> u32 {
    1
}

fn default_size() -> u32 {
    DEFAULT_SIZE
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewMessage {
    #[garde(length(chars, min = 1, max = 10_000))]
    body: String,
    #[serde(default)]
    image_ids: Vec<Uuid>,
    reply_to_id: Option<String>,
    retweet_of_id: Option<String>,
}

#[derive(Serialize)]
pub struct CreatedMessage {
    id: Uuid,
}

#[derive(Serialize)]
pub struct DeletedMessage {
    success: bool,
    id: String,
}

pub async fn list(
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    Id(user_id): Id<String>,
    ValidQuery(PageQuery { page, size }): ValidQuery<PageQuery>,
) -> Result<Success<MessagePage>> {
    let rows = sqlx::query!(
        r#"
        SELECT messages.id, messages.userId AS user_id, messages.body, messages.replyToId AS reply_to_id,
               messages.retweetOfId AS retweet_of_id, messages.created_at, messages.updated_at, messages.deleted_at,
               user.name AS "user_name?", user.image AS "user_image?"
        FROM messages
        LEFT JOIN user ON user.id = messages.userId
        WHERE messages.userId = ? AND messages.deleted_at IS NULL
        ORDER BY messages.created_at DESC, messages.id DESC
        LIMIT ? OFFSET ?
        "#,
        user_id,
        size,
        u64::from(page - 1) * u64::from(size)
    );
    let total = sqlx::query_scalar!("SELECT COUNT(*) FROM messages WHERE userId = ? AND deleted_at IS NULL", user_id);
    let (rows, total) = tokio::try_join!(rows.fetch_all(&database), total.fetch_one(&database))?;

    let mut images = message_images(&database, &storage, rows.iter().map(|row| row.id.as_str())).await?;
    let content = rows
        .into_iter()
        .map(|row| Message {
            images: images.remove(&row.id).unwrap_or_default(),
            user: Author {
                id: row.user_id.clone(),
                name: row.user_name.unwrap_or_default(),
                image: row.user_image,
            },
            id: row.id,
            user_id: row.user_id,
            body: row.body,
            reply_to_id: row.reply_to_id,
            retweet_of_id: row.retweet_of_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            deleted_at: row.deleted_at,
        })
        .collect();
    let size = i64::from(size);
    let total_pages = (total + size - 1) / size;
    Ok(Success(MessagePage {
        content,
        total_elements: total,
        total_pages,
        prev: (page > 1).then(|| page - 1),
        next: (i64::from(page) < total_pages).then(|| page + 1),
    }))
}

/// Loads the images of all messages at once, grouped by message.
async fn message_images(
    database: &MySqlPool,
    storage: &Storage,
    message_ids: impl ExactSizeIterator<Item = &str>,
) -> sqlx::Result<HashMap<String, Vec<MessageImage>>> {
    let mut images = HashMap::<String, Vec<MessageImage>>::new();
    if message_ids.len() == 0 {
        return Ok(images);
    }
    let mut query = QueryBuilder::new(
        "SELECT message_images.messageId AS message_id, image_assets.id, image_assets.r2_key, image_assets.mime_type, \
                image_assets.width, image_assets.height \
         FROM message_images \
         JOIN image_assets ON image_assets.id = message_images.imageId \
         WHERE message_images.messageId IN (",
    );
    let mut ids = query.separated(", ");
    for id in message_ids {
        ids.push_bind(id);
    }
    query.push(") ORDER BY message_images.`order` IS NULL, message_images.`order`, message_images.imageId");
    let rows: Vec<ImageRow> = query.build_query_as().fetch_all(database).await?;
    for row in rows {
        images.entry(row.message_id).or_default().push(MessageImage {
            url: storage.public_url(&row.r2_key),
            id: row.id,
            mime_type: row.mime_type,
            width: row.width,
            height: row.height,
        });
    }
    Ok(images)
}

pub async fn profile(State(database): State<MySqlPool>, Id(user_id): Id<String>) -> Result<Success<Profile>> {
    sqlx::query_as!(
        Profile,
        r#"
        SELECT id AS "id!", name AS "name!", image,
               (SELECT COUNT(*) FROM follows WHERE follows.followingId = user.id) AS "followers_count!",
               (SELECT COUNT(*) FROM follows WHERE follows.followerId = user.id) AS "following_count!"
        FROM user
        WHERE id = ?
        "#,
        user_id
    )
    .fetch_optional(&database)
    .await?
    .map(Success)
    .ok_or(AppError::NotFound)
}

pub async fn create(
    _: Permitted<resource::Message, action::Write>,
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    ValidJson(new): ValidJson<NewMessage>,
) -> Result<Success<CreatedMessage>> {
    let id = Uuid::new_v4();
    let now = Timestamp::now();
    let mut transaction = database.begin().await?;
    sqlx::query!(
        "INSERT INTO messages (id, userId, body, replyToId, retweetOfId, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        id.to_string(),
        user.id,
        new.body,
        new.reply_to_id,
        new.retweet_of_id,
        now,
        now
    )
    .execute(&mut *transaction)
    .await?;
    if !new.image_ids.is_empty() {
        let mut query = QueryBuilder::new("INSERT INTO message_images (messageId, imageId, `order`, created_at) ");
        query.push_values((0_i32..).zip(new.image_ids), |mut row, (position, image_id)| {
            row.push_bind(id.to_string())
                .push_bind(image_id.to_string())
                .push_bind(position)
                .push_bind(now);
        });
        query.build().execute(&mut *transaction).await?;
    }
    transaction.commit().await?;
    Ok(Success(CreatedMessage { id }))
}

pub async fn remove(
    _: Permitted<resource::Message, action::Delete>,
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
) -> Result<Success<DeletedMessage>> {
    let deleted = sqlx::query!(
        "UPDATE messages SET deleted_at = ? WHERE id = ? AND userId = ?",
        Timestamp::now(),
        id,
        user.id
    )
    .execute(&database)
    .await?;
    if deleted.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Success(DeletedMessage { success: true, id }))
}
