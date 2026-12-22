use axum::body::Bytes;
use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::future::try_join_all;
use serde::Serialize;
use sqlx::QueryBuilder;
use uuid::Uuid;

use super::{Ai, provider::Image};
use crate::{
    error::{AppError, Result},
    filename, image_type,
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
        let row = sqlx::query!(
            r#"
            SELECT storage_quota_bytes AS "quota!",
                   (SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM ai_attachments WHERE user_id = user.id) AS "used!: i64"
            FROM user
            WHERE id = ?
            "#,
            user_id
        )
        .fetch_one(&self.database)
        .await?;
        let size = i32::try_from(size_bytes).expect("the size is limited");
        if row.used + i64::from(size) > row.quota {
            return Err(AppError::AiAttachmentTooLarge);
        }

        let filename = filename::sanitize(&image.name);
        let key = format!("ai/attachments/{user_id}/{}/{filename}", Uuid::new_v4());
        let url = self.storage.upload(&key, image.content, &image.mime_type).await?;
        let inserted = sqlx::query!(
            "INSERT INTO ai_attachments (user_id, filename, mime_type, size_bytes, r2_key) VALUES (?, ?, ?, ?, ?)",
            user_id,
            filename,
            image.mime_type,
            size,
            key
        )
        .execute(&self.database)
        .await;
        match inserted {
            Ok(inserted) => Ok(StoredAttachment {
                id: i32::try_from(inserted.last_insert_id()).expect("id is an INT column"),
                url,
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
        self.storage.delete(&key).await?;
        Ok(())
    }

    /// Loads images to show them to a model. All of them must belong to the user.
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
        let load = |(mime_type, key): (String, String)| async move {
            let content = self.storage.read(&key).await?.ok_or(AppError::AiAttachmentNotFound)?;
            Ok::<_, AppError>(Image {
                mime_type,
                base64: BASE64_STANDARD.encode(content),
            })
        };
        try_join_all(attachments.into_iter().map(load)).await
    }
}
