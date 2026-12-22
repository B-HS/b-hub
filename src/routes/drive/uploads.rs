use axum::{
    body::Bytes,
    extract::{Multipart, State, multipart::MultipartError},
};
use garde::Validate;
use serde::Deserialize;

use crate::{
    drive::{CompletedUpload, Drive, DriveAccess, FinishedUpload, NewUpload, PreparedUpload, StartedUpload, UploadedFile},
    error::{AppError, Result},
    extract::{CurrentUser, FromUploadServer, Id, ValidJson},
    response::Success,
};

const UPLOADING: &str = "uploading";

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct StatusChange {
    #[serde(default)]
    upload_token: String,
    #[serde(default)]
    status: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AccessRequest {
    #[serde(default)]
    upload_token: String,
}

#[derive(Default)]
struct Form {
    file: Option<File>,
    folder_id: Option<String>,
}

struct File {
    name: String,
    mime_type: String,
    content: Bytes,
}

async fn read_form(mut multipart: Multipart) -> Result<Form, MultipartError> {
    let mut form = Form::default();
    while let Some(field) = multipart.next_field().await? {
        match field.name() {
            Some("file") => {
                form.file = Some(File {
                    name: field.file_name().unwrap_or_default().to_owned(),
                    mime_type: field.content_type().unwrap_or_default().to_owned(),
                    content: field.bytes().await?,
                });
            }
            Some("folderId") => form.folder_id = Some(field.text().await?).filter(|id| !id.is_empty()),
            _ => {}
        }
    }
    Ok(form)
}

pub async fn upload(CurrentUser(user): CurrentUser, State(drive): State<Drive>, multipart: Multipart) -> Result<Success<UploadedFile>> {
    let form = read_form(multipart)
        .await
        .map_err(|error| AppError::ValidationError(error.body_text()))?;
    let file = form
        .file
        .ok_or_else(|| AppError::ValidationError("a file is required".to_owned()))?;
    drive
        .upload(&user.id, &file.name, file.mime_type, form.folder_id, file.content)
        .await
        .map(Success)
}

pub async fn prepare(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidJson(upload): ValidJson<NewUpload>,
) -> Result<Success<PreparedUpload>> {
    drive.prepare_upload(&user.id, upload).await.map(Success)
}

pub async fn start(
    _: FromUploadServer,
    State(drive): State<Drive>,
    Id(id): Id,
    ValidJson(change): ValidJson<StatusChange>,
) -> Result<Success<StartedUpload>> {
    if change.status != UPLOADING {
        return Err(AppError::ValidationError("uploads can only be started".to_owned()));
    }
    drive.start_upload(id, &change.upload_token).await.map(Success)
}

pub async fn google_drive_token(
    _: FromUploadServer,
    State(drive): State<Drive>,
    Id(id): Id,
    ValidJson(request): ValidJson<AccessRequest>,
) -> Result<Success<DriveAccess>> {
    drive.upload_access(id, &request.upload_token).await.map(Success)
}

pub async fn complete(
    _: FromUploadServer,
    State(drive): State<Drive>,
    Id(id): Id,
    ValidJson(completed): ValidJson<CompletedUpload>,
) -> Result<Success<FinishedUpload>> {
    drive.finish_upload(id, completed).await.map(Success)
}
