use axum::{
    extract::{Multipart, State, multipart::MultipartError},
    http::StatusCode,
};

use super::{DELETED, Deleted};
use crate::{
    ai::{Ai, StoredAttachment, UploadedImage},
    error::{AppError, Result},
    extract::{CurrentUser, Id},
    response::Success,
};

async fn read_image(mut multipart: Multipart) -> Result<Option<UploadedImage>, MultipartError> {
    while let Some(field) = multipart.next_field().await? {
        if field.name() == Some("file") {
            return Ok(Some(UploadedImage {
                name: field.file_name().unwrap_or_default().to_owned(),
                mime_type: field.content_type().unwrap_or_default().to_owned(),
                content: field.bytes().await?,
            }));
        }
    }
    Ok(None)
}

pub async fn upload(CurrentUser(user): CurrentUser, State(ai): State<Ai>, multipart: Multipart) -> Result<Success<StoredAttachment>> {
    let image = read_image(multipart)
        .await
        .map_err(|error| {
            if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
                AppError::AiAttachmentTooLarge
            } else {
                AppError::ValidationError(error.body_text())
            }
        })?
        .ok_or_else(|| AppError::ValidationError("a file is required".to_owned()))?;
    ai.store_attachment(&user.id, image).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(ai): State<Ai>, Id(id): Id) -> Result<Success<Deleted>> {
    ai.delete_attachment(&user.id, id).await?;
    Ok(Success(DELETED))
}
