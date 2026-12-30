use axum::body::Bytes;
use futures_util::future::try_join_all;
use serde::Serialize;
use sqlx::QueryBuilder;

use super::{Ai, provider::Image};
use crate::{
    drive::{ListedFile, Purpose, URL_LIFETIME, add_to_list, new_key, space, take_off_list},
    error::{AppError, Result},
    filename, image_type, token,
};

pub const MAX_BYTES: usize = 20 * 1024 * 1024;

pub struct UploadedImage {
    pub name: String,
    pub mime_type: String,
    pub content: Bytes,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAttachment {
    id: i32,
    /// Works for a few minutes.
    url: String,
    filename: String,
    mime_type: String,
    size_bytes: usize,
}

impl Ai {
    /// Stores an image that can be shown to a model later.
    pub async fn store_attachment(&self, user_id: &str, image: UploadedImage) -> Result<StoredAttachment> {
        let size_bytes = image.content.len();
        if !image_type::is_supported(&image.mime_type) {
            return Err(AppError::AiAttachmentInvalidType);
        }
        if size_bytes > MAX_BYTES {
            return Err(AppError::AiAttachmentTooLarge);
        }
        if !image_type::matches(&image.content, &image.mime_type) {
            return Err(AppError::AiAttachmentInvalidType);
        }
        let size = i32::try_from(size_bytes).expect("the size is limited");
        if !space(&self.database, user_id, None).await?.has_room_for(size.into()) {
            return Err(AppError::AiAttachmentTooLarge);
        }

        let filename = filename::sanitize(&image.name);
        let key = new_key(user_id, &filename);
        self.storage.upload_named(&key, image.content, &image.mime_type, &filename).await?;
        let recorded = async {
            let mut transaction = self.database.begin().await?;
            let inserted = sqlx::query!(
                "INSERT INTO ai_attachments (user_id, filename, mime_type, size_bytes, r2_key) VALUES (?, ?, ?, ?, ?)",
                user_id,
                filename,
                image.mime_type,
                size,
                key
            )
            .execute(&mut *transaction)
            .await?;
            let listed = ListedFile {
                user_id,
                purpose: Purpose::Ai,
                key: &key,
                name: &filename,
                mime_type: &image.mime_type,
                size_bytes: size.into(),
                is_public: false,
            };
            add_to_list(&mut *transaction, listed).await?;
            transaction.commit().await?;
            Ok::<_, sqlx::Error>(inserted.last_insert_id())
        };
        match recorded.await {
            Ok(id) => Ok(StoredAttachment {
                id: i32::try_from(id).expect("id is an INT column"),
                url: self.storage.temporary_url(&key, URL_LIFETIME)?.into(),
                filename,
                mime_type: image.mime_type,
                size_bytes,
            }),
            Err(error) => {
                if let Err(error) = self.storage.delete(&key).await {
                    tracing::warn!(%error, key, "an attachment without a record could not be deleted");
                }
                Err(error.into())
            }
        }
    }

    pub async fn delete_attachment(&self, user_id: &str, id: i32) -> Result<()> {
        let key = sqlx::query_scalar!("SELECT r2_key FROM ai_attachments WHERE id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::AiAttachmentNotFound)?;
        sqlx::query!("DELETE FROM ai_attachments WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        take_off_list(&self.database, Purpose::Ai, &key).await?;
        self.storage.delete(&key).await?;
        Ok(())
    }

    /// Opens images to show them to a model. All of them must belong to the user.
    pub(super) async fn images(&self, user_id: &str, ids: &[i32]) -> Result<Vec<Image>> {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new("SELECT mime_type, r2_key FROM ai_attachments WHERE user_id = ");
        query.push_bind(user_id).push(" AND id IN (");
        let mut list = query.separated(", ");
        for id in &ids {
            list.push_bind(id);
        }
        query.push(") ORDER BY id");
        let attachments: Vec<(String, String)> = query.build_query_as().fetch_all(&self.database).await?;
        if attachments.len() != ids.len() {
            return Err(AppError::AiAttachmentNotFound);
        }
        let open = |(mime_type, key): (String, String)| async move {
            Ok::<_, AppError>(Image {
                mime_type,
                placeholder: token::generate(),
                content: self.storage.open(&key).await?.ok_or(AppError::AiAttachmentNotFound)?,
            })
        };
        try_join_all(attachments.into_iter().map(open)).await
    }
}
