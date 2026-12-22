use std::{collections::HashSet, sync::LazyLock};

use axum::body::Bytes;
use futures_util::future::try_join_all;
use regex::Regex;
use serde::Serialize;
use sqlx::QueryBuilder;
use uuid::Uuid;

use super::{Mail, folder::push_ids, outgoing::OutgoingFile};
use crate::{
    error::{AppError, Result},
    filename, image_type,
};

pub const MAX_FILE_BYTES: usize = 25 * 1024 * 1024;
const MAX_INLINE_BYTES: usize = 10 * 1024 * 1024;
const PROGRAM_TYPES: [&str; 11] = [
    "application/x-msdownload",
    "application/x-executable",
    "application/x-msdos-program",
    "application/x-sh",
    "application/x-bat",
    "application/x-csh",
    "text/html",
    "application/javascript",
    "application/x-msi",
    "application/hta",
    "application/x-ms-shortcut",
];
const PROGRAM_EXTENSIONS: [&str; 11] = ["exe", "bat", "cmd", "scr", "msi", "pif", "vbs", "js", "ps1", "sh", "com"];

/// A file that a user wants to send later.
pub struct UploadedFile {
    pub name: String,
    pub mime_type: String,
    pub content: Bytes,
    /// Whether the message will show the file, which must be an image then.
    pub is_inline: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredUpload {
    id: i32,
    url: String,
    filename: String,
    mime_type: String,
    size_bytes: usize,
    is_inline: bool,
}

fn is_mime_type(text: &str) -> bool {
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        let name = r"[a-zA-Z0-9][a-zA-Z0-9!#$&\-^_.+]*";
        Regex::new(&format!("^{name}/{name}$")).expect("the pattern is valid")
    });
    PATTERN.is_match(text)
}

fn check(file: &UploadedFile, name: &str) -> Result<()> {
    if !is_mime_type(&file.mime_type) {
        return Err(AppError::MailUploadInvalidType);
    }
    if file.is_inline {
        if !image_type::is_supported(&file.mime_type) {
            return Err(AppError::MailUploadInvalidType);
        }
        if file.content.len() > MAX_INLINE_BYTES {
            return Err(AppError::MailUploadTooLarge);
        }
        if !image_type::matches(&file.content, &file.mime_type) {
            return Err(AppError::MailUploadInvalidType);
        }
        return Ok(());
    }
    if PROGRAM_TYPES.contains(&file.mime_type.as_str()) {
        return Err(AppError::MailUploadInvalidType);
    }
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_lowercase());
    if extension.is_some_and(|extension| PROGRAM_EXTENSIONS.contains(&extension.as_str())) {
        return Err(AppError::MailUploadBlockedExtension);
    }
    if file.content.len() > MAX_FILE_BYTES {
        return Err(AppError::MailUploadTooLarge);
    }
    Ok(())
}

impl Mail {
    pub async fn store_upload(&self, user_id: &str, file: UploadedFile) -> Result<StoredUpload> {
        let filename = filename::sanitize(&file.name);
        check(&file, &filename)?;
        let size_bytes = file.content.len();
        let key = format!("mail/uploads/{user_id}/{}/{filename}", Uuid::new_v4());
        let url = self.storage.upload(&key, file.content, &file.mime_type).await?;
        let inserted = sqlx::query!(
            "INSERT INTO mail_uploads (user_id, filename, mime_type, size_bytes, r2_key, is_inline) VALUES (?, ?, ?, ?, ?, ?)",
            user_id,
            filename,
            file.mime_type,
            i32::try_from(size_bytes).expect("the size is limited"),
            key,
            file.is_inline
        )
        .execute(&self.database)
        .await;
        match inserted {
            Ok(inserted) => Ok(StoredUpload {
                id: i32::try_from(inserted.last_insert_id()).expect("id is an INT column"),
                url,
                filename,
                mime_type: file.mime_type,
                size_bytes,
                is_inline: file.is_inline,
            }),
            Err(error) => {
                if let Err(error) = self.storage.delete(&key).await {
                    tracing::warn!(%error, key, "an upload without a record could not be deleted");
                }
                Err(error.into())
            }
        }
    }

    pub async fn delete_upload(&self, user_id: &str, id: i32) -> Result<()> {
        let key = sqlx::query_scalar!("SELECT r2_key FROM mail_uploads WHERE id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::MailUploadNotFound)?;
        self.storage.delete(&key).await?;
        sqlx::query!("DELETE FROM mail_uploads WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        Ok(())
    }

    /// Loads uploads to send them. All of them must belong to the user.
    pub(super) async fn uploads(&self, user_id: &str, ids: &[i32]) -> Result<Vec<OutgoingFile>> {
        let ids: Vec<_> = ids.iter().copied().collect::<HashSet<_>>().into_iter().collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new("SELECT filename, mime_type, r2_key FROM mail_uploads WHERE user_id = ");
        query.push_bind(user_id).push(" AND id IN (");
        push_ids(&mut query, &ids);
        query.push(") ORDER BY id");
        let uploads: Vec<(String, String, String)> = query.build_query_as().fetch_all(&self.database).await?;
        if uploads.len() != ids.len() {
            return Err(AppError::MailUploadNotFound);
        }
        let load = |(filename, mime_type, key): (String, String, String)| async move {
            Ok::<_, AppError>(OutgoingFile {
                content: self.storage.read(&key).await?.ok_or(AppError::MailUploadNotFound)?,
                filename,
                mime_type,
                content_id: None,
            })
        };
        try_join_all(uploads.into_iter().map(load)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, mime_type: &str, is_inline: bool) -> Result<()> {
        let file = UploadedFile {
            name: name.to_owned(),
            mime_type: mime_type.to_owned(),
            content: Bytes::from_static(b"\x89PNG\r\n\x1a\n"),
            is_inline,
        };
        check(&file, name)
    }

    #[test]
    fn refuses_programs() {
        assert!(file("문서.pdf", "application/pdf", false).is_ok());
        assert!(matches!(
            file("a.EXE", "application/pdf", false),
            Err(AppError::MailUploadBlockedExtension)
        ));
        for mime_type in ["text/html", "", "pdf", "a/b; c=d"] {
            assert!(
                matches!(file("a", mime_type, false), Err(AppError::MailUploadInvalidType)),
                "{mime_type}"
            );
        }
    }

    #[test]
    fn shows_only_images() {
        assert!(file("a.png", "image/png", true).is_ok());
        assert!(matches!(file("a.gif", "image/gif", true), Err(AppError::MailUploadInvalidType)));
        assert!(matches!(
            file("a.pdf", "application/pdf", true),
            Err(AppError::MailUploadInvalidType)
        ));
    }
}
