use axum::{
    extract::{Multipart, State, multipart::MultipartError},
    http::StatusCode,
};

use super::{DELETED, Deleted};
use crate::{
    error::{AppError, Result},
    extract::{CurrentUser, Id},
    mail::{Mail, StoredUpload, UploadedFile},
    response::Success,
};

async fn read_form(mut multipart: Multipart) -> Result<Option<UploadedFile>, MultipartError> {
    let mut file = None;
    let mut is_inline = false;
    while let Some(field) = multipart.next_field().await? {
        match field.name() {
            Some("file") => {
                file = Some(UploadedFile {
                    name: field.file_name().unwrap_or_default().to_owned(),
                    mime_type: field.content_type().unwrap_or_default().to_owned(),
                    content: field.bytes().await?,
                    is_inline: false,
                });
            }
            Some("inline") => is_inline = field.text().await? == "true",
            _ => {}
        }
    }
    Ok(file.map(|file| UploadedFile { is_inline, ..file }))
}

pub async fn upload(CurrentUser(user): CurrentUser, State(mail): State<Mail>, multipart: Multipart) -> Result<Success<StoredUpload>> {
    let file = read_form(multipart)
        .await
        .map_err(|error| {
            if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
                AppError::MailUploadTooLarge
            } else {
                AppError::ValidationError(error.body_text())
            }
        })?
        .ok_or_else(|| AppError::ValidationError("a file is required".to_owned()))?;
    mail.store_upload(&user.id, file).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(mail): State<Mail>, Id(id): Id) -> Result<Success<Deleted>> {
    mail.delete_upload(&user.id, id).await?;
    Ok(Success(DELETED))
}
