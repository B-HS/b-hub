use axum::{Router, extract::State, routing::get};
use chrono::TimeDelta;
use serde::Serialize;
use sqlx::MySqlPool;

use super::images::delete_image;
use crate::{
    AppState,
    error::{AppError, Result},
    extract::Scheduler,
    response::Success,
    storage::Storage,
    time::Timestamp,
};

/// How long deleted messages can be restored.
const RETENTION: TimeDelta = TimeDelta::days(30);

pub fn router() -> Router<AppState> {
    Router::new().route("/purge-messages", get(purge_messages).post(purge_messages))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Purged {
    messages_deleted: u64,
    images_deleted: u64,
}

/// Deletes messages for good some time after they were deleted, together with the images that nothing else shows.
///
/// Images go last, because deleting their rows would also detach them from messages. When the storage fails, the row stays and
/// the image is listed among the unused ones.
async fn purge_messages(_: Scheduler, State(database): State<MySqlPool>, State(storage): State<Storage>) -> Result<Success<Purged>> {
    let deleted_before = Timestamp::now() - RETENTION;
    let images = sqlx::query_scalar!(
        "
        SELECT DISTINCT message_images.imageId
        FROM message_images
        JOIN messages ON messages.id = message_images.messageId
        WHERE messages.deleted_at < ?
        ",
        deleted_before
    )
    .fetch_all(&database)
    .await?;
    let messages_deleted = sqlx::query!("DELETE FROM messages WHERE deleted_at < ?", deleted_before)
        .execute(&database)
        .await?
        .rows_affected();

    let mut images_deleted = 0;
    for id in images {
        match delete_image(&database, &storage, &id, false).await {
            Ok(()) => images_deleted += 1,
            Err(AppError::BlogImageInUse | AppError::NotFound) => {}
            Err(error) => tracing::warn!(
                reason = error.report().description,
                id,
                "an image without a message could not be deleted"
            ),
        }
    }
    Ok(Success(Purged {
        messages_deleted,
        images_deleted,
    }))
}
