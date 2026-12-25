use std::{collections::HashMap, ops::RangeInclusive, str::FromStr};

use axum::{
    Router,
    extract::State,
    routing::{delete, get},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::Datelike;
use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::Error as _};
use sqlx::{FromRow, MySqlPool, QueryBuilder, types::Json};
use strum::IntoEnumIterator;
use uuid::Uuid;

use crate::{
    AppState,
    access::{Action, Resource, Role, action, resource},
    error::{AppError, Result, is_duplicate},
    extract::{CurrentUser, Id, Permitted, Reason, ValidJson, ValidQuery},
    listing::{MAX_LIMIT, default_limit},
    response::Success,
    storage::Storage,
    time::Timestamp,
};

const DEFAULT_SIZE: u32 = 20;
/// The years that the database can compare. It fails with any other.
const STORABLE_YEARS: RangeInclusive<i32> = 0..=9999;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/messages", get(timeline).post(create))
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

struct MessageRow {
    id: String,
    user_id: String,
    body: String,
    reply_to_id: Option<String>,
    retweet_of_id: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
    deleted_at: Option<Timestamp>,
    user_name: Option<String>,
    user_image: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageImage {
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

/// A part of the messages of everybody who writes for the blog, beginning with the latest.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    content: Vec<Message>,
    next_cursor: Option<Cursor>,
    total_elements: i64,
}

/// The message after which a part of the timeline continues. Several may have been written in the same second.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Cursor {
    created_at: Timestamp,
    id: String,
}

#[derive(Debug, thiserror::Error)]
#[error("the cursor cannot be read")]
struct InvalidCursor;

impl FromStr for Cursor {
    type Err = InvalidCursor;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let json = BASE64_URL_SAFE_NO_PAD.decode(text).map_err(|_| InvalidCursor)?;
        let (created_at, id): (Timestamp, _) = serde_json::from_slice(&json).map_err(|_| InvalidCursor)?;
        if !STORABLE_YEARS.contains(&created_at.utc().year()) {
            return Err(InvalidCursor);
        }
        Ok(Self { created_at, id })
    }
}

impl<'de> Deserialize<'de> for Cursor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

impl Serialize for Cursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let json = serde_json::to_vec(&(self.created_at, &self.id)).map_err(S::Error::custom)?;
        serializer.serialize_str(&BASE64_URL_SAFE_NO_PAD.encode(json))
    }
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

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct TimelineQuery {
    cursor: Option<Cursor>,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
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
    /// Chosen by clients that may send the same message again, for example when they did not get an answer.
    id: Option<Uuid>,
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
    let rows = sqlx::query_as!(
        MessageRow,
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

    let content = with_images(&database, &storage, rows).await?;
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

/// Lists the messages of everybody whose role lets them write any. Others have some from the time when everybody could.
///
/// Roles are compared under a fixed collation, because databases cannot decide between two that differ.
pub async fn timeline(
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    ValidQuery(TimelineQuery { cursor, limit }): ValidQuery<TimelineQuery>,
) -> Result<Success<Timeline>> {
    let writers: Vec<&str> = Role::iter()
        .filter(|role| role.allows(Resource::Message, Action::Write))
        .map(Role::name)
        .collect();
    let (created_before, id_before) = cursor.map(|cursor| (cursor.created_at, cursor.id)).unzip();
    // One more than asked for tells whether there are any left.
    let rows = sqlx::query_as!(
        MessageRow,
        r#"
        SELECT messages.id, messages.userId AS user_id, messages.body, messages.replyToId AS reply_to_id,
               messages.retweetOfId AS retweet_of_id, messages.created_at, messages.updated_at, messages.deleted_at,
               user.name AS "user_name?", user.image AS "user_image?"
        FROM messages
        JOIN user ON user.id = messages.userId
        WHERE messages.deleted_at IS NULL
          AND EXISTS (SELECT 1 FROM JSON_TABLE(?, '$[*]' COLUMNS (name VARCHAR(20) PATH '$')) AS writer
                      WHERE FIND_IN_SET(writer.name COLLATE utf8mb4_bin, user.role))
          AND (? IS NULL OR (messages.created_at, messages.id) < (?, ?))
        ORDER BY messages.created_at DESC, messages.id DESC
        LIMIT ?
        "#,
        Json(&writers) as _,
        created_before,
        created_before,
        id_before,
        limit + 1
    );
    let total = sqlx::query_scalar!(
        "
        SELECT COUNT(*)
        FROM messages
        JOIN user ON user.id = messages.userId
        WHERE messages.deleted_at IS NULL
          AND EXISTS (SELECT 1 FROM JSON_TABLE(?, '$[*]' COLUMNS (name VARCHAR(20) PATH '$')) AS writer
                      WHERE FIND_IN_SET(writer.name COLLATE utf8mb4_bin, user.role))
        ",
        Json(&writers) as _
    );
    let (mut rows, total_elements) = tokio::try_join!(rows.fetch_all(&database), total.fetch_one(&database))?;

    let shown = usize::try_from(limit).expect("the limit is small");
    let has_more = rows.len() > shown;
    rows.truncate(shown);
    let next_cursor = rows.last().filter(|_| has_more).map(|last| Cursor {
        created_at: last.created_at,
        id: last.id.clone(),
    });
    Ok(Success(Timeline {
        content: with_images(&database, &storage, rows).await?,
        next_cursor,
        total_elements,
    }))
}

async fn with_images(database: &MySqlPool, storage: &Storage, rows: Vec<MessageRow>) -> sqlx::Result<Vec<Message>> {
    let mut images = message_images(database, storage, rows.iter().map(|row| row.id.as_str())).await?;
    let messages = rows.into_iter().map(|row| Message {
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
    });
    Ok(messages.collect())
}

/// Loads the images of all messages at once, grouped by message.
pub async fn message_images(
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

/// Stores a message. The same one may arrive again, even at the same time, and is only stored once.
pub async fn create(
    _: Permitted<resource::Message, action::Write>,
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    ValidJson(new): ValidJson<NewMessage>,
) -> Result<Success<CreatedMessage>> {
    let id = new.id.unwrap_or_else(Uuid::new_v4);
    let now = Timestamp::now();
    let mut transaction = database.begin().await?;
    let inserted = sqlx::query!(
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
    .await;
    if let Err(error) = inserted {
        if !is_duplicate(&error) {
            return Err(error.into());
        }
        transaction.rollback().await?;
        return find_own(&database, id, &user.id).await;
    }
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

/// Answers for a message that is there already. It stays as it is, also when it was deleted in the meantime.
async fn find_own(database: &MySqlPool, id: Uuid, user_id: &str) -> Result<Success<CreatedMessage>> {
    let author = sqlx::query_scalar!("SELECT userId FROM messages WHERE id = ?", id.to_string())
        .fetch_optional(database)
        .await?;
    if author.as_deref() == Some(user_id) {
        Ok(Success(CreatedMessage { id }))
    } else {
        Err(AppError::invalid_field("id", Reason::InvalidValue))
    }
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn continues_where_a_cursor_points_to() {
        let cursor = Cursor {
            created_at: "2026-03-01T00:00:00Z".parse().unwrap(),
            id: "a|b\"가".to_owned(),
        };
        let written = serde_json::to_value(&cursor).unwrap();
        assert_eq!(serde_json::from_value::<Cursor>(written).unwrap(), cursor);
    }

    #[test]
    fn refuses_cursors_that_it_did_not_write() {
        for json in [
            "",
            "[]",
            r#"["2026-03-01T00:00:00Z"]"#,
            r#"["yesterday","a"]"#,
            r#"["+10000-01-01T00:00:00","a"]"#,
            r#"["-0001-12-31","a"]"#,
            r#"[253402300800000,"a"]"#,
            r#"{"id":"a"}"#,
            "{bad",
        ] {
            let cursor = json!(BASE64_URL_SAFE_NO_PAD.encode(json));
            assert!(serde_json::from_value::<Cursor>(cursor).is_err(), "{json}");
        }
        for text in ["a", "not base64!", "WyI="] {
            assert!(text.parse::<Cursor>().is_err(), "{text}");
        }
    }
}
