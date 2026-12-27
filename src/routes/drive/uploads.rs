use axum::{
    body::Bytes,
    extract::{Multipart, State, multipart::MultipartError},
};

use crate::{
    drive::{Drive, NewUpload, PreparedUpload, UploadedFile},
    error::{AppError, Result},
    extract::{CurrentUser, FormData, Reason, ValidJson},
    response::Success,
};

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

pub async fn upload(CurrentUser(user): CurrentUser, State(drive): State<Drive>, FormData(form): FormData) -> Result<Success<UploadedFile>> {
    let form = read_form(form).await.map_err(|error| AppError::invalid(error.body_text()))?;
    let file = form.file.ok_or_else(|| AppError::invalid_field("file", Reason::Required))?;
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
