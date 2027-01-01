use axum::{
    Router,
    extract::State,
    routing::{get, post},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlPool, QueryBuilder};

use super::super::messages::{MessageImage, message_images};
use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    extract::{Id, ListQuery, Permitted},
    listing::{DEFAULT_RECORDS, Listing, MAX_RECORDS},
    response::{Page, Success},
    storage::Storage,
    time::Timestamp,
};

const MESSAGES: &str = "messages LEFT JOIN user ON user.id = messages.userId";
const MESSAGE_COLUMNS: &str = "messages.id, messages.userId AS user_id, COALESCE(user.name, '') AS user_name, user.email AS user_email, \
                               messages.body, messages.replyToId AS reply_to_id, messages.retweetOfId AS retweet_of_id, \
                               (SELECT COUNT(*) FROM message_images WHERE message_images.messageId = messages.id) AS image_count, \
                               messages.created_at, messages.updated_at, messages.deleted_at";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/messages", get(messages))
        .route("/messages/{id}", get(message).delete(remove_message))
        .route("/messages/{id}/restore", post(restore_message))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Deleted {
    #[default]
    Exclude,
    Include,
    Only,
}

/// What a message refers to. One that is both a reply and a retweet counts as a reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Post,
    Reply,
    Retweet,
}

impl Kind {
    fn condition(self) -> &'static str {
        match self {
            Self::Post => "messages.replyToId IS NULL AND messages.retweetOfId IS NULL",
            Self::Reply => "messages.replyToId IS NOT NULL",
            Self::Retweet => "messages.replyToId IS NULL AND messages.retweetOfId IS NOT NULL",
        }
    }
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct MessageFilter {
    q: Option<String>,
    user_id: Option<String>,
    #[serde(default)]
    deleted: Deleted,
    kind: Option<Kind>,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
struct MessageItem {
    id: String,
    user_id: String,
    user_name: String,
    /// Missing when the user is gone.
    user_email: Option<String>,
    body: String,
    reply_to_id: Option<String>,
    retweet_of_id: Option<String>,
    image_count: i64,
    created_at: Timestamp,
    updated_at: Timestamp,
    deleted_at: Option<Timestamp>,
}

/// The message that another one replies to or repeats.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Original {
    id: String,
    user_id: String,
    user_name: String,
    body: String,
    created_at: Timestamp,
    deleted_at: Option<Timestamp>,
}

#[derive(Serialize)]
struct MessageDetail {
    #[serde(flatten)]
    message: MessageItem,
    /// Missing when the message refers to none, or to one that is gone for good.
    original: Option<Original>,
    images: Vec<MessageImage>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChangedMessage {
    id: String,
    deleted_at: Option<Timestamp>,
}

async fn messages(
    _: Permitted<resource::Message, action::Read>,
    State(database): State<MySqlPool>,
    ListQuery(filter, paging): ListQuery<MessageFilter, MAX_RECORDS, DEFAULT_RECORDS>,
) -> Result<Page<MessageItem>> {
    let listing = Listing {
        columns: MESSAGE_COLUMNS,
        from: MESSAGES,
        order: "messages.created_at DESC, messages.id DESC",
    };
    let messages = listing.page(&database, paging, |conditions| {
        conditions.contains(&["messages.body"], filter.q.as_deref());
        conditions.equals("messages.userId", filter.user_id.clone());
        conditions.when(filter.deleted == Deleted::Exclude, "messages.deleted_at IS NULL");
        conditions.when(filter.deleted == Deleted::Only, "messages.deleted_at IS NOT NULL");
        if let Some(kind) = filter.kind {
            conditions.when(true, kind.condition());
        }
    });
    Ok(messages.await?)
}

async fn message(
    _: Permitted<resource::Message, action::Read>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    Id(id): Id<String>,
) -> Result<Success<MessageDetail>> {
    let mut message = QueryBuilder::new("SELECT ");
    message
        .push(MESSAGE_COLUMNS)
        .push(" FROM ")
        .push(MESSAGES)
        .push(" WHERE messages.id = ")
        .push_bind(&id);
    let original = sqlx::query_as!(
        Original,
        r#"
        SELECT original.id, original.userId AS user_id, COALESCE(user.name, '') AS "user_name!", original.body, original.created_at,
               original.deleted_at
        FROM messages
        JOIN messages AS original ON original.id = COALESCE(messages.replyToId, messages.retweetOfId)
        LEFT JOIN user ON user.id = original.userId
        WHERE messages.id = ?
        "#,
        id
    );
    let (message, original, mut images) = tokio::try_join!(
        message.build_query_as::<MessageItem>().fetch_optional(&database),
        original.fetch_optional(&database),
        message_images(&database, &storage, std::iter::once(id.as_str()))
    )?;
    let message = message.ok_or(AppError::NotFound)?;
    Ok(Success(MessageDetail {
        images: images.remove(&message.id).unwrap_or_default(),
        message,
        original,
    }))
}

/// Deletes a message of anybody. It can be restored until it is purged.
async fn remove_message(
    _: Permitted<resource::Message, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
) -> Result<Success<ChangedMessage>> {
    let now = Timestamp::now().whole_second();
    let deleted = sqlx::query!("UPDATE messages SET deleted_at = ? WHERE id = ? AND deleted_at IS NULL", now, id)
        .execute(&database)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Success(ChangedMessage { id, deleted_at: Some(now) }))
}

async fn restore_message(
    _: Permitted<resource::Message, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
) -> Result<Success<ChangedMessage>> {
    let restored = sqlx::query!("UPDATE messages SET deleted_at = NULL WHERE id = ?", id)
        .execute(&database)
        .await?;
    if restored.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Success(ChangedMessage { id, deleted_at: None }))
}
