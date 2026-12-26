use axum::{Router, extract::State, routing::get};
use chrono::TimeDelta;
use futures_util::FutureExt;
use serde::Serialize;
use serde_json::Value;
use sqlx::MySqlPool;

use super::images::delete_image;
use crate::{
    AppState,
    domain::Domain,
    error::{AppError, Result},
    extract::PreviousScheduler,
    jobs::{Job, to_result},
    response::Success,
    routes::jobs::run_for_previous_address,
    storage::Storage,
    time::Timestamp,
};

/// How long deleted messages can be restored.
const RETENTION: TimeDelta = TimeDelta::days(30);

pub const JOBS: [Job; 1] = [PURGE_MESSAGES];

const PURGE_MESSAGES: Job = Job {
    domain: Domain::Blog,
    name: "purge-messages",
    // Nobody has decided yet to run it regularly.
    overdue_after: None,
    run: |state| async move { to_result(purge(&state.app_databases.jobs, &state.storage).await?) }.boxed(),
    preview: |state| async move { to_result(preview(&state.app_databases.jobs).await?) }.boxed(),
};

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
async fn purge(database: &MySqlPool, storage: &Storage) -> Result<Purged> {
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
    .fetch_all(database)
    .await?;
    let messages_deleted = sqlx::query!("DELETE FROM messages WHERE deleted_at < ?", deleted_before)
        .execute(database)
        .await?
        .rows_affected();

    let mut images_deleted = 0;
    for id in images {
        match delete_image(database, storage, &id, false).await {
            Ok(()) => images_deleted += 1,
            Err(AppError::BlogImageInUse | AppError::NotFound) => {}
            Err(error) => tracing::warn!(
                reason = error.report().description,
                id,
                "an image without a message could not be deleted"
            ),
        }
    }
    Ok(Purged {
        messages_deleted,
        images_deleted,
    })
}

/// Counts every image of the messages, although those that something else shows would stay.
async fn preview(database: &MySqlPool) -> Result<Purged> {
    let deleted_before = Timestamp::now() - RETENTION;
    let messages = sqlx::query_scalar!("SELECT COUNT(*) FROM messages WHERE deleted_at < ?", deleted_before)
        .fetch_one(database)
        .await?;
    let images = sqlx::query_scalar!(
        "
        SELECT COUNT(DISTINCT message_images.imageId)
        FROM message_images
        JOIN messages ON messages.id = message_images.messageId
        WHERE messages.deleted_at < ?
        ",
        deleted_before
    )
    .fetch_one(database)
    .await?;
    Ok(Purged {
        messages_deleted: messages.unsigned_abs(),
        images_deleted: images.unsigned_abs(),
    })
}

async fn purge_messages(_: PreviousScheduler, State(state): State<AppState>) -> Result<Success<Value>> {
    run_for_previous_address(&PURGE_MESSAGES, &state, &[]).await
}
