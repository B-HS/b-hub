use std::sync::Arc;

use axum::{
    Router,
    extract::State,
    routing::{delete, get, post},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;
use uuid::Uuid;

use crate::{
    AppState, UploadServer,
    access::{action, resource},
    blog::{UploadToken, UploadTokens, image_key},
    error::{AppError, Result},
    extract::{CurrentUser, Id, Permitted, ValidJson},
    response::Success,
    storage::Storage,
    time::Timestamp,
};

const MIME_TYPE: &str = "image/webp";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/images", get(list))
        .route("/images/prepare", post(prepare))
        .route("/images/complete", post(complete))
        .route("/images/{id}", delete(remove))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    id: String,
    r2_key: String,
    url: String,
    mime_type: String,
    size_bytes: i32,
    width: Option<i32>,
    height: Option<i32>,
    created_at: Timestamp,
}

#[derive(Serialize)]
pub struct ImageList {
    images: Vec<Image>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    #[serde(flatten)]
    token: UploadToken,
    upload_url: String,
}

/// What the upload server stored, reported by the browser that uploaded it.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct CompletedUpload {
    asset_id: Uuid,
    s3_key: String,
    upload_token: String,
    #[garde(range(min = 1))]
    size_bytes: i32,
    #[garde(inner(range(min = 0)))]
    width: Option<i32>,
    #[garde(inner(range(min = 0)))]
    height: Option<i32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredImage {
    id: Uuid,
    url: String,
    mime_type: &'static str,
    size_bytes: i32,
    width: Option<i32>,
    height: Option<i32>,
}

#[derive(Serialize)]
pub struct DeletedImage {
    id: String,
}

/// Lists the images that can be used in posts, which are those that no message contains.
pub async fn list(
    _: Permitted<resource::Image, action::Read>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
) -> Result<Success<ImageList>> {
    let rows = sqlx::query!(
        "
        SELECT id, r2_key, mime_type, size_bytes, width, height, created_at
        FROM image_assets
        WHERE NOT EXISTS (SELECT 1 FROM message_images WHERE message_images.imageId = image_assets.id)
        ORDER BY created_at DESC
        "
    )
    .fetch_all(&database)
    .await?;
    let images = rows
        .into_iter()
        .map(|row| Image {
            url: storage.public_url(&row.r2_key),
            id: row.id,
            r2_key: row.r2_key,
            mime_type: row.mime_type,
            size_bytes: row.size_bytes,
            width: row.width,
            height: row.height,
            created_at: row.created_at,
        })
        .collect();
    Ok(Success(ImageList { images }))
}

pub async fn prepare(
    _: Permitted<resource::Image, action::Write>,
    CurrentUser(user): CurrentUser,
    State(upload_server): State<Arc<UploadServer>>,
) -> Result<Success<Upload>> {
    let token = UploadTokens::new(upload_server.secret.as_deref())?.issue(&user.id);
    Ok(Success(Upload {
        token,
        upload_url: upload_server.url.clone(),
    }))
}

/// Records an uploaded image. The token proves that an administrator started the upload.
pub async fn complete(
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    State(upload_server): State<Arc<UploadServer>>,
    ValidJson(upload): ValidJson<CompletedUpload>,
) -> Result<Success<StoredImage>> {
    let uploaded_by = UploadTokens::new(upload_server.secret.as_deref())?.verify(&upload.upload_token, upload.asset_id)?;
    let key = image_key(upload.asset_id);
    if upload.s3_key != key {
        return Err(AppError::Unauthorized);
    }
    let known = |length: Option<i32>| length.filter(|length| *length > 0);
    let (width, height) = (known(upload.width), known(upload.height));
    let now = Timestamp::now();
    sqlx::query!(
        "
        INSERT INTO image_assets (id, r2_key, bucket, mime_type, size_bytes, width, height, uploaded_by, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ",
        upload.asset_id.to_string(),
        key,
        storage.bucket_name().unwrap_or_default(),
        MIME_TYPE,
        upload.size_bytes,
        width,
        height,
        uploaded_by,
        now,
        now
    )
    .execute(&database)
    .await?;
    Ok(Success(StoredImage {
        id: upload.asset_id,
        url: storage.public_url(&key),
        mime_type: MIME_TYPE,
        size_bytes: upload.size_bytes,
        width,
        height,
    }))
}

pub async fn remove(
    _: Permitted<resource::Image, action::Delete>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    Id(id): Id<String>,
) -> Result<Success<DeletedImage>> {
    let key = sqlx::query_scalar!("SELECT r2_key FROM image_assets WHERE id = ?", id)
        .fetch_optional(&database)
        .await?
        .ok_or(AppError::NotFound)?;
    if key != format!("{id}.webp") && key != format!("blog/{id}.webp") {
        return Err(AppError::Forbidden);
    }
    storage.delete(&key).await?;
    sqlx::query!("DELETE FROM image_assets WHERE id = ?", id).execute(&database).await?;
    Ok(Success(DeletedImage { id }))
}
