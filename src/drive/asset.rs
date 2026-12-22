use std::time::Duration;

use axum::body::Body;
use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySql, QueryBuilder};

use super::{Drive, tiers::Tiers};
use crate::{
    error::{AppError, Result},
    extract::Patch,
    filename,
    time::Timestamp,
};

const URL_LIFETIME: Duration = Duration::from_mins(5);
/// Uploads that never finished disappear from lists after this many minutes.
const STALE_UPLOAD_MINUTES: i64 = 10;
/// Clients ask for files outside of any folder by this name.
const ROOT_FOLDER: &str = "root";
const DEFAULT_LIMIT: u32 = 20;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SortKey {
    #[default]
    Created,
    Name,
    Size,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SortOrder {
    Asc,
    #[default]
    Desc,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AssetFilter {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    pub page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = 100))]
    pub limit: u32,
    mime_type: Option<String>,
    folder_id: Option<String>,
    #[serde(default)]
    sort: SortKey,
    #[serde(default)]
    order: SortOrder,
}

fn first_page() -> u32 {
    1
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

impl AssetFilter {
    fn push_conditions(&self, query: &mut QueryBuilder<MySql>, user_id: &str) {
        query
            .push(" WHERE user_id = ")
            .push_bind(user_id.to_owned())
            .push(" AND (upload_status NOT IN ('preparing', 'failed') OR created_at >= ")
            .push_bind(Timestamp::now() - chrono::TimeDelta::minutes(STALE_UPLOAD_MINUTES))
            .push(")");
        if let Some(mime_type) = self.mime_type.as_ref().filter(|mime_type| !mime_type.is_empty()) {
            query.push(" AND mime_type LIKE ").push_bind(format!("{mime_type}%"));
        }
        match self.folder_id.as_deref() {
            None => {}
            Some(ROOT_FOLDER) => {
                query.push(" AND folder_id IS NULL");
            }
            Some(folder_id) => {
                query.push(" AND folder_id = ").push_bind(folder_id.to_owned());
            }
        }
    }

    fn order(&self) -> &'static str {
        match (&self.sort, &self.order) {
            (SortKey::Created, SortOrder::Asc) => " ORDER BY created_at, id",
            (SortKey::Created, SortOrder::Desc) => " ORDER BY created_at DESC, id DESC",
            (SortKey::Name, SortOrder::Asc) => " ORDER BY original_name, id",
            (SortKey::Name, SortOrder::Desc) => " ORDER BY original_name DESC, id DESC",
            (SortKey::Size, SortOrder::Asc) => " ORDER BY size_bytes, id",
            (SortKey::Size, SortOrder::Desc) => " ORDER BY size_bytes DESC, id DESC",
        }
    }
}

#[derive(FromRow)]
struct AssetRow {
    id: i32,
    original_name: String,
    mime_type: String,
    size_bytes: i64,
    folder_id: Option<String>,
    is_public: bool,
    storage_tiers: String,
    upload_status: String,
    thumbnail_blob: Option<Vec<u8>>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub id: i32,
    pub original_name: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub folder_id: Option<String>,
    pub is_public: bool,
    pub storage_tiers: String,
    pub upload_status: String,
    pub thumbnail: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetDetail {
    #[serde(flatten)]
    pub asset: Asset,
    pub file_hash: String,
    /// Works without a session, but only for a few minutes unless the file is public.
    pub url: String,
    pub last_viewed_at: Option<Timestamp>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AssetChanges {
    #[garde(inner(length(chars, min = 1, max = 255)))]
    original_name: Option<String>,
    is_public: Option<bool>,
    #[serde(default)]
    folder_id: Patch<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedAsset {
    id: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    original_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_public: Option<bool>,
    #[serde(skip_serializing_if = "Patch::is_keep")]
    folder_id: Patch<String>,
}

#[derive(Serialize)]
pub struct Quota {
    pub used: i64,
    pub total: i64,
    pub remaining: i64,
}

pub struct Download {
    pub name: String,
    pub mime_type: String,
    pub size: Option<u64>,
    pub content: Body,
}

impl From<AssetRow> for Asset {
    fn from(row: AssetRow) -> Self {
        let thumbnail = row.thumbnail_blob.filter(|image| !image.is_empty());
        Self {
            id: row.id,
            original_name: row.original_name,
            mime_type: row.mime_type,
            size_bytes: row.size_bytes,
            folder_id: row.folder_id,
            is_public: row.is_public,
            storage_tiers: row.storage_tiers,
            upload_status: row.upload_status,
            thumbnail: thumbnail.map(|image| format!("data:image/webp;base64,{}", BASE64_STANDARD.encode(image))),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

impl Drive {
    pub async fn assets(&self, user_id: &str, filter: &AssetFilter) -> Result<(Vec<Asset>, i64)> {
        let mut rows = QueryBuilder::new(
            "SELECT id, original_name, mime_type, size_bytes, folder_id, is_public, storage_tiers, upload_status, thumbnail_blob, \
             created_at, updated_at FROM cloud_assets",
        );
        filter.push_conditions(&mut rows, user_id);
        rows.push(filter.order())
            .push(" LIMIT ")
            .push_bind(filter.limit)
            .push(" OFFSET ")
            .push_bind(u64::from(filter.page - 1) * u64::from(filter.limit));
        let mut total = QueryBuilder::new("SELECT COUNT(*) FROM cloud_assets");
        filter.push_conditions(&mut total, user_id);
        let (rows, total) = tokio::try_join!(
            rows.build_query_as::<AssetRow>().fetch_all(&self.database),
            total.build_query_scalar().fetch_one(&self.database)
        )?;
        Ok((rows.into_iter().map(Asset::from).collect(), total))
    }

    pub async fn asset(&self, id: i32, user_id: &str) -> Result<AssetDetail> {
        let row = sqlx::query!(
            r#"
            SELECT id, s3_key, original_name, mime_type, size_bytes, file_hash, folder_id, thumbnail_blob, is_public AS "is_public: bool",
                   upload_status, storage_tiers, last_viewed_at, created_at, updated_at
            FROM cloud_assets
            WHERE id = ? AND user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveAssetNotFound)?;
        self.record_access(id);

        let url = if !Tiers::parse(&row.storage_tiers).object_storage {
            format!("/api/drive/assets/{id}/download")
        } else if row.is_public {
            self.storage.public_url(&row.s3_key)
        } else {
            self.storage.temporary_url(&row.s3_key, URL_LIFETIME)?.into()
        };
        Ok(AssetDetail {
            asset: AssetRow {
                id: row.id,
                original_name: row.original_name,
                mime_type: row.mime_type,
                size_bytes: row.size_bytes,
                folder_id: row.folder_id,
                is_public: row.is_public,
                storage_tiers: row.storage_tiers,
                upload_status: row.upload_status,
                thumbnail_blob: row.thumbnail_blob,
                created_at: row.created_at,
                updated_at: row.updated_at,
            }
            .into(),
            file_hash: row.file_hash,
            url,
            last_viewed_at: row.last_viewed_at,
        })
    }

    /// Opens a file for downloading, from Google Drive when it is there.
    pub async fn download(&self, id: i32, user_id: &str) -> Result<Download> {
        let row = sqlx::query!(
            "SELECT s3_key, original_name, mime_type, storage_tiers, gdrive_file_id FROM cloud_assets WHERE id = ? AND user_id = ?",
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveAssetNotFound)?;
        self.record_access(id);

        let tiers = Tiers::parse(&row.storage_tiers);
        let mut file = None;
        if tiers.google_drive
            && let Some(google_drive_id) = &row.gdrive_file_id
        {
            file = self.google_drive.open(google_drive_id).await?;
        }
        if tiers.object_storage && file.is_none() {
            file = self.storage.open(&row.s3_key).await?;
        }
        let file = file.ok_or(AppError::DriveAllTiersFailed)?;
        Ok(Download {
            name: row.original_name,
            mime_type: row.mime_type,
            size: file.content_length(),
            content: Body::from_stream(file.bytes_stream()),
        })
    }

    pub async fn change_asset(&self, id: i32, user_id: &str, changes: AssetChanges) -> Result<ChangedAsset> {
        if let Patch::Set(folder_id) = &changes.folder_id {
            self.check_folder(folder_id, user_id).await?;
        }
        let original_name = changes.original_name.as_deref().map(filename::sanitize);
        let changed = sqlx::query!(
            "
            UPDATE cloud_assets
            SET original_name = COALESCE(?, original_name), is_public = COALESCE(?, is_public),
                folder_id = IF(?, folder_id, ?), updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            original_name,
            changes.is_public,
            changes.folder_id.is_keep(),
            changes.folder_id.value(),
            Timestamp::now(),
            id,
            user_id
        )
        .execute(&self.database)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::DriveAssetNotFound);
        }
        Ok(ChangedAsset {
            id,
            original_name,
            is_public: changes.is_public,
            folder_id: changes.folder_id,
        })
    }

    pub async fn delete_asset(&self, id: i32, user_id: &str) -> Result<()> {
        let row = sqlx::query!(
            "SELECT s3_key, storage_tiers, gdrive_file_id FROM cloud_assets WHERE id = ? AND user_id = ?",
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveAssetNotFound)?;
        self.delete_stored(&row.s3_key, Tiers::parse(&row.storage_tiers), row.gdrive_file_id.as_deref())
            .await;
        sqlx::query!("DELETE FROM cloud_assets WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        Ok(())
    }

    /// Deletes a file whoever owns it, together with its history.
    pub async fn delete_asset_of_anyone(&self, id: i32) -> Result<()> {
        let owner = sqlx::query_scalar!("SELECT user_id FROM cloud_assets WHERE id = ?", id)
            .fetch_optional(&self.database)
            .await?;
        if let Some(owner) = owner {
            sqlx::query!("DELETE FROM storage_lifecycle_logs WHERE asset_id = ?", id)
                .execute(&self.database)
                .await?;
            self.delete_asset(id, &owner).await?;
        }
        Ok(())
    }

    pub async fn quota(&self, user_id: &str) -> Result<Quota> {
        let row = sqlx::query!(
            r#"
            SELECT storage_quota_bytes AS "total!",
                   (SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM cloud_assets WHERE user_id = user.id) AS "used!: i64"
            FROM user
            WHERE id = ?
            "#,
            user_id
        )
        .fetch_one(&self.database)
        .await?;
        Ok(Quota {
            used: row.used,
            total: row.total,
            remaining: row.total - row.used,
        })
    }

    fn record_access(&self, id: i32) {
        let database = self.database.clone();
        let now = Timestamp::now();
        self.background.write("file access", async move {
            sqlx::query!(
                "UPDATE cloud_assets SET last_viewed_at = ?, access_count = access_count + 1, updated_at = ? WHERE id = ?",
                now,
                now,
                id
            )
            .execute(&database)
            .await
            .map(drop)
        });
    }
}
