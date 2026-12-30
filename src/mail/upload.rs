use std::{collections::HashSet, sync::LazyLock};

use axum::body::Bytes;
use futures_util::future::try_join_all;
use garde::Validate;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, QueryBuilder};

use super::{Mail, outgoing::OutgoingFile};
use crate::{
    drive::{ListedFile, Purpose, URL_LIFETIME, add_to_list, new_key, new_public_key, take_off_list},
    error::{AppError, Result},
    filename, image_type,
    listing::{Conditions, Listing, MAX_LIMIT, Order, Paging, default_limit, first_page},
    response::Page,
    sql::push_list,
    time::Timestamp,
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

/// The columns of an [`Upload`].
pub const UPLOAD_COLUMNS: &str = "upload.id, file.original_name AS filename, file.mime_type, file.size_bytes, upload.is_inline, upload.created_at, \
                                  upload.r2_key";
/// Where they are. The list of files knows what every file is.
pub const UPLOAD_TABLES: &str = "mail_uploads upload JOIN cloud_assets file ON file.s3_key = upload.r2_key";

/// A file that was uploaded before, and may be part of messages that are still being written.
#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    id: i32,
    filename: String,
    mime_type: String,
    size_bytes: i64,
    is_inline: bool,
    created_at: Timestamp,
    #[serde(skip)]
    r2_key: String,
}

/// An upload as its owner sees it, who may also open it.
#[derive(Serialize)]
pub struct OwnUpload {
    #[serde(flatten)]
    upload: Upload,
    url: String,
}

/// Which part of the own uploads to list.
#[derive(Deserialize, Validate)]
pub struct UploadPage {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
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
        // Mails show pictures of their text at this address, for as long as somebody keeps the mail. Everything else goes along in the
        // mail itself, so nobody else ever needs an address of it.
        let key = if file.is_inline {
            new_public_key(&filename)
        } else {
            new_key(user_id, &filename)
        };
        self.storage.upload_named(&key, file.content, &file.mime_type, &filename).await?;
        let recorded = async {
            let mut transaction = self.database.begin().await?;
            let inserted = sqlx::query!(
                "INSERT INTO mail_uploads (user_id, r2_key, is_inline) VALUES (?, ?, ?)",
                user_id,
                key,
                file.is_inline
            )
            .execute(&mut *transaction)
            .await?;
            let listed = ListedFile {
                user_id,
                purpose: Purpose::Mail,
                key: &key,
                name: &filename,
                mime_type: &file.mime_type,
                size_bytes: i64::try_from(size_bytes).expect("the size is limited"),
                is_public: file.is_inline,
            };
            add_to_list(&mut *transaction, listed).await?;
            transaction.commit().await?;
            Ok::<_, sqlx::Error>(inserted.last_insert_id())
        };
        match recorded.await {
            Ok(id) => Ok(StoredUpload {
                id: i32::try_from(id).expect("id is an INT column"),
                url: self.upload_address(&key, file.is_inline)?,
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

    /// Lists what a user has uploaded, the latest first.
    pub async fn own_uploads(&self, user_id: &str, UploadPage { page, limit }: UploadPage) -> Result<Page<OwnUpload>> {
        let listing = Listing {
            columns: UPLOAD_COLUMNS,
            from: UPLOAD_TABLES,
            order: &Order::Desc.by("upload.created_at", "upload.id"),
        };
        let of_user = |uploads: &mut Conditions<'_>| uploads.equals("upload.user_id", Some(user_id.to_owned()));
        let found: Page<Upload> = listing.page(&self.database, Paging::new(page, limit), of_user).await?;
        let own = |upload: Upload| {
            Ok::<_, AppError>(OwnUpload {
                url: self.upload_address(&upload.r2_key, upload.is_inline)?,
                upload,
            })
        };
        Ok(Page {
            items: found.items.into_iter().map(own).collect::<Result<_>>()?,
            page: found.page,
            limit: found.limit,
            total: found.total,
        })
    }

    /// Where a file can be opened. Only pictures that mails show have an address that works for everybody and always.
    fn upload_address(&self, key: &str, is_inline: bool) -> Result<String> {
        if is_inline {
            return Ok(self.storage.public_url(key));
        }
        Ok(self.storage.temporary_url(key, URL_LIFETIME)?.into())
    }

    pub async fn delete_upload(&self, user_id: &str, id: i32) -> Result<()> {
        self.delete_upload_of(Some(user_id), id).await
    }

    /// Deletes a file together with its record, which stays when the storage does not delete the file. Without a user, the file may
    /// be anybody's.
    pub(super) async fn delete_upload_of(&self, user_id: Option<&str>, id: i32) -> Result<()> {
        let key = sqlx::query_scalar!(
            "SELECT r2_key FROM mail_uploads WHERE id = ? AND user_id = COALESCE(?, user_id)",
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailUploadNotFound)?;
        self.storage.delete(&key).await?;
        sqlx::query!("DELETE FROM mail_uploads WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        take_off_list(&self.database, Purpose::Mail, &key).await?;
        Ok(())
    }

    /// Loads uploads to send them. All of them must belong to the user.
    pub(super) async fn uploads(&self, user_id: &str, ids: &[i32]) -> Result<Vec<OutgoingFile>> {
        let ids: Vec<_> = ids.iter().copied().collect::<HashSet<_>>().into_iter().collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new("SELECT file.original_name, file.mime_type, upload.r2_key FROM ");
        query.push(UPLOAD_TABLES).push(" WHERE upload.user_id = ").push_bind(user_id);
        query.push(" AND upload.id IN ");
        push_list(&mut query, &ids);
        query.push(" ORDER BY upload.id");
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
