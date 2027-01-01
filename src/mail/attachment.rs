use axum::body::Bytes;

use super::{
    MAX_FILE_BYTES, Mail, folder,
    mailbox::{Mailbox, MailboxError},
    message::{Attachment, Message},
    remote::{RemoteAttachment, RemoteFile},
    text,
};
use crate::{
    error::{AppError, Result},
    filename,
    storage::StorageError,
};

pub(super) const FALLBACK_NAME: &str = "attachment";
pub(super) const FALLBACK_MIME_TYPE: &str = "application/octet-stream";

pub struct Download {
    pub content: Bytes,
    pub filename: String,
    pub mime_type: String,
}

/// Finds a file among those that a message has now, after its identifier has changed.
fn find_again<'a>(files: &'a [RemoteAttachment], wanted: &Attachment) -> Option<&'a RemoteAttachment> {
    let same_content_id = |file: &&RemoteAttachment| wanted.content_id.is_some() && file.content_id == wanted.content_id;
    let same_name = |file: &&RemoteAttachment| wanted.filename.is_some() && file.filename == wanted.filename;
    let same_size = |file: &&RemoteAttachment| wanted.size_bytes.is_some() && file.size_bytes == wanted.size_bytes;
    files
        .iter()
        .find(same_content_id)
        .or_else(|| files.iter().find(|file| same_name(file) && same_size(file)))
        .or_else(|| files.iter().find(same_name))
        .or(match files {
            [only] => Some(only),
            _ => None,
        })
}

/// How much room a file can take. Some mail servers only tell how long it is while it is encoded. Larger ones are not accepted.
pub(super) fn largest_size(file: &Attachment) -> usize {
    let size = file.size_bytes.and_then(|size| usize::try_from(size).ok());
    size.map_or(MAX_FILE_BYTES, |size| size.min(MAX_FILE_BYTES))
}

pub(super) async fn fetch(
    mailbox: &mut Mailbox<'_>,
    folder_id: &str,
    message_id: &str,
    wanted: &Attachment,
) -> Result<RemoteFile, MailboxError> {
    let id = wanted.remote_attachment_id.as_deref().ok_or(MailboxError::NoAttachment)?;
    let error = match mailbox.attachment(folder_id, message_id, id).await {
        Ok(file) => return Ok(file),
        Err(error) => error,
    };
    let files = mailbox.renamed_attachments(message_id).await.unwrap_or_default();
    match find_again(&files, wanted) {
        Some(file) if file.id != id => mailbox.attachment(folder_id, message_id, &file.id).await,
        _ => Err(error),
    }
}

impl Mail {
    pub async fn download(&self, user_id: &str, message_id: i32, attachment_id: i32) -> Result<Download> {
        let message = self.open_message(user_id, message_id, true).await?;
        let attachment = message.attachments.iter().find(|attachment| attachment.id == attachment_id);
        self.load_attachment(user_id, &message, attachment.ok_or(AppError::MailAttachmentNotFound)?)
            .await
    }

    /// Loads a file from the drive or the storage, or from the mail server when it is in neither.
    pub(super) async fn load_attachment(&self, user_id: &str, message: &Message, attachment: &Attachment) -> Result<Download> {
        let download = |content, name: Option<String>, mime_type: Option<String>| Download {
            content,
            filename: attachment.filename.clone().or(name).unwrap_or_else(|| FALLBACK_NAME.to_owned()),
            mime_type: attachment
                .mime_type
                .clone()
                .or(mime_type)
                .unwrap_or_else(|| FALLBACK_MIME_TYPE.to_owned()),
        };
        if let Some(asset_id) = attachment.asset_id {
            match self.drive.content(asset_id, user_id).await {
                Ok(content) => return Ok(download(content, None, None)),
                Err(error @ AppError::ServiceUnavailable(_)) => return Err(error),
                Err(error) => tracing::warn!(%error, asset_id, "a saved attachment could not be read"),
            }
        }
        if let Some(key) = &attachment.r2_key {
            match self.storage.read(key).await {
                Ok(Some(content)) => return Ok(download(content, None, None)),
                Ok(None) => {}
                // The mail server would only send the same amount again.
                Err(error @ StorageError::NoRoom) => return Err(error.into()),
                Err(error) => tracing::warn!(%error, key, "the copy of an attachment could not be read"),
            }
        }
        if attachment.remote_attachment_id.is_none() {
            return Err(AppError::MailAttachmentNotFound);
        }
        let folder_id = message.summary.folder_id;
        let (account_id, remote_folder_id) = self.folder_account(user_id, folder_id).await?;
        if folder::is_local(&remote_folder_id) {
            return Err(AppError::MailAttachmentNotFound);
        }
        // Whatever the mail server sends is in memory more than once until it is decoded.
        let place = self.storage.room_for(largest_size(attachment)).await?;
        let access = self.access(account_id, user_id).await?;
        let failed = |error: MailboxError| AppError::MailAttachmentDownloadFailed(text::without_hosts(&error.to_string()));
        let mut mailbox = access.open().await.map_err(failed)?;
        let file = fetch(&mut mailbox, &remote_folder_id, &message.summary.remote_message_id, attachment).await;
        mailbox.close().await;
        let file = file.map_err(failed)?;
        let download = download(place.hold(file.content), file.filename, file.mime_type);
        self.keep_copy(message.summary.id, attachment.id, &download);
        Ok(download)
    }

    /// Deletes the copies of attachments that were deleted, without anybody waiting for it.
    pub(super) fn discard_copies(&self, keys: Vec<String>) {
        if keys.is_empty() {
            return;
        }
        let storage = self.storage.clone();
        self.background.spawn("deletion of attachments", async move {
            for key in keys {
                storage.delete_quietly(&key).await;
            }
        });
    }

    /// Stores a file, so that the mail server need not be asked for it again.
    fn keep_copy(&self, message_id: i32, attachment_id: i32, download: &Download) {
        let key = format!(
            "mail/attachments/{message_id}/{attachment_id}/{}",
            filename::sanitize(&download.filename)
        );
        let (content, mime_type) = (download.content.clone(), download.mime_type.clone());
        let mail = self.clone();
        self.background.spawn("copy of an attachment", async move {
            if let Err(error) = mail.storage.upload(&key, content, &mime_type).await {
                tracing::warn!(%error, key, "the copy of an attachment could not be stored");
                return;
            }
            // It may have been saved to the drive in the meantime, or deleted.
            let stored = sqlx::query!(
                "UPDATE mail_attachments SET r2_key = ? WHERE id = ? AND asset_id IS NULL",
                key,
                attachment_id
            )
            .execute(&mail.database)
            .await;
            match stored {
                Ok(stored) if stored.rows_affected() == 0 => mail.storage.delete_quietly(&key).await,
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, key, "the copy of an attachment could not be recorded"),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: &str, name: &str, size: i32, content_id: Option<&str>) -> RemoteAttachment {
        RemoteAttachment {
            id: id.to_owned(),
            filename: Some(name.to_owned()),
            mime_type: None,
            size_bytes: Some(size),
            content_id: content_id.map(str::to_owned),
            is_inline: false,
            is_shown: false,
        }
    }

    #[test]
    fn finds_files_whose_identifier_changed() {
        let files = [
            file("a", "같은 이름.pdf", 1, None),
            file("b", "같은 이름.pdf", 2, None),
            file("c", "logo.png", 3, Some("logo")),
        ];
        let found = |name: &str, size: i32, content_id: Option<&str>| {
            let wanted = Attachment::known(name, size, content_id);
            find_again(&files, &wanted).map(|file| file.id.as_str())
        };
        assert_eq!(found("같은 이름.pdf", 2, None), Some("b"));
        assert_eq!(found("같은 이름.pdf", 9, None), Some("a"));
        assert_eq!(found("other.png", 9, Some("logo")), Some("c"));
        assert_eq!(found("other.png", 9, None), None);
        assert_eq!(find_again(&files[..1], &Attachment::known("other", 9, None)).unwrap().id, "a");
    }
}
