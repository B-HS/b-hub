use std::{collections::HashMap, sync::LazyLock, time::Duration};

use axum::body::Body;
use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, QueryBuilder};
use uuid::Uuid;

use super::{
    Drive, ROOT_FOLDER,
    folder::{Ancestor, check_place},
    kind::{KIND, Kind},
    push_list,
    status::{LISTED, UploadStatus},
    tiers::{StoredFile, Tiers},
};
use crate::{
    error::{AppError, Result},
    extract::{Patch, Reason},
    filename,
    listing::{Conditions, Listing, MAX_LIMIT, Order, Paging, default_limit, first_page},
    public_url::PublicUrl,
    time::Timestamp,
};

pub const URL_LIFETIME: Duration = Duration::from_mins(5);

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SortKey {
    #[default]
    Created,
    Updated,
    Name,
    Size,
}

impl SortKey {
    fn column(self) -> &'static str {
        match self {
            Self::Created => "created_at",
            Self::Updated => "updated_at",
            Self::Name => "original_name",
            Self::Size => "size_bytes",
        }
    }
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AssetFilter {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
    mime_type: Option<String>,
    kind: Option<Kind>,
    /// Searches all folders unless one is named.
    #[garde(inner(length(chars, max = 100)))]
    q: Option<String>,
    folder_id: Option<String>,
    upload_status: Option<UploadStatus>,
    is_public: Option<bool>,
    /// Previews make up most of an answer, so clients that do not show them can do without.
    #[serde(default = "included")]
    thumbnail: bool,
    #[serde(default)]
    sort: SortKey,
    #[serde(default)]
    order: Order,
}

fn included() -> bool {
    true
}

impl AssetFilter {
    pub fn paging(&self) -> Paging {
        Paging::new(self.page, self.limit)
    }

    fn apply(&self, user_id: &str, files: &mut Conditions<'_>) {
        files.equals("user_id", Some(user_id.to_owned()));
        files.when(true, LISTED);
        has_type(files, "mime_type", self.mime_type.as_deref());
        files.equals(&KIND, self.kind.map(Kind::name));
        has_name(files, "original_name", self.q.as_deref());
        is_in_folder(files, "folder_id", self.folder_id.as_deref());
        files.equals("upload_status", self.upload_status);
        files.equals("is_public", self.is_public);
    }
}

/// Keeps the files whose type begins like this, as in `image/`.
pub(super) fn has_type(files: &mut Conditions<'_>, column: &str, beginning: Option<&str>) {
    let beginning = beginning.filter(|beginning| !beginning.is_empty()).map(str::to_owned);
    let length = beginning.as_deref().map_or(0, |beginning| beginning.chars().count());
    files.equals(&format!("LEFT({column}, {length})"), beginning);
}

/// Finds a part of a name. Names that come from a Mac may have the letters of every Hangul syllable apart.
pub(super) fn has_name(rows: &mut Conditions<'_>, column: &str, part: Option<&str>) {
    let Some(part) = part else { return };
    let (composed, decomposed) = (filename::compose(part), filename::decompose(part));
    let spellings: &[&str] = if composed == decomposed {
        &[&composed]
    } else {
        &[&composed, &decomposed]
    };
    rows.contains_any(&[column], spellings);
}

pub(super) fn is_in_folder(files: &mut Conditions<'_>, column: &str, folder_id: Option<&str>) {
    if folder_id == Some(ROOT_FOLDER) {
        files.when(true, &format!("{column} IS NULL"));
    } else {
        files.equals(column, folder_id.map(str::to_owned));
    }
}

static COLUMNS: LazyLock<String> = LazyLock::new(|| columns("thumbnail_blob"));
static COLUMNS_WITHOUT_THUMBNAIL: LazyLock<String> = LazyLock::new(|| columns("NULL"));

fn columns(thumbnail: &str) -> String {
    format!(
        "id, s3_key, original_name, mime_type, {} AS kind, size_bytes, folder_id, is_public, storage_tiers, upload_status, \
         {thumbnail} AS thumbnail_blob, created_at, updated_at",
        *KIND
    )
}

#[derive(FromRow)]
struct AssetRow {
    id: i32,
    s3_key: String,
    original_name: String,
    mime_type: String,
    kind: String,
    size_bytes: i64,
    folder_id: Option<String>,
    is_public: bool,
    storage_tiers: String,
    upload_status: String,
    thumbnail_blob: Option<Vec<u8>>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(FromRow)]
struct DetailRow {
    #[sqlx(flatten)]
    asset: AssetRow,
    file_hash: String,
    access_count: i32,
    last_viewed_at: Option<Timestamp>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub id: i32,
    pub original_name: String,
    pub mime_type: String,
    pub kind: String,
    pub size_bytes: i64,
    pub folder_id: Option<String>,
    /// The folders that lead to the file, from the top. Only searches tell, because their results come from everywhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_path: Option<Vec<Ancestor>>,
    pub is_public: bool,
    /// Where everybody can open the file, as long as it is public.
    pub public_url: Option<String>,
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
    pub access_count: i32,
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
pub struct DownloadUrl {
    url: String,
    name: String,
    /// Missing when the address needs a session, because that is what limits it then.
    expires_at: Option<Timestamp>,
}

pub struct Download {
    pub name: String,
    pub mime_type: String,
    pub size: Option<u64>,
    pub content: Body,
}

impl Drive {
    pub async fn assets(&self, user_id: &str, filter: &AssetFilter) -> Result<(Vec<Asset>, i64)> {
        let listing = Listing {
            columns: if filter.thumbnail { &COLUMNS } else { &COLUMNS_WITHOUT_THUMBNAIL },
            from: "cloud_assets",
            order: &filter.order.by(filter.sort.column(), "id"),
        };
        let (rows, total): (Vec<AssetRow>, _) = listing
            .fetch(&self.database, filter.paging(), |files| filter.apply(user_id, files))
            .await?;
        let is_search = filter.q.as_deref().is_some_and(|text| !text.is_empty());
        let paths = if is_search {
            self.folder_paths(rows.iter().filter_map(|row| row.folder_id.as_deref())).await?
        } else {
            HashMap::new()
        };
        let assets = rows.into_iter().map(|row| {
            let path = row.folder_id.as_ref().and_then(|id| paths.get(id)).cloned();
            Asset {
                folder_path: is_search.then(|| path.unwrap_or_default()),
                ..self.present(row)
            }
        });
        Ok((assets.collect(), total))
    }

    /// Finds those of some files that the user has in the drive, without opening them.
    pub async fn assets_named(&self, user_id: &str, ids: &[i32]) -> sqlx::Result<Vec<Asset>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new("SELECT ");
        query
            .push(&*COLUMNS)
            .push(" FROM cloud_assets WHERE user_id = ")
            .push_bind(user_id)
            .push(format!(" AND {LISTED} AND id IN ("));
        let mut list = query.separated(", ");
        for id in ids {
            list.push_bind(id);
        }
        list.push_unseparated(")");
        let rows: Vec<AssetRow> = query.build_query_as().fetch_all(&self.database).await?;
        Ok(rows.into_iter().map(|row| self.present(row)).collect())
    }

    /// Shows a file. Opening it counts for how fast its storage has to be, unless it is only managed.
    pub async fn asset(&self, id: i32, user_id: &str, is_opened: bool) -> Result<AssetDetail> {
        let mut query = QueryBuilder::new("SELECT ");
        query
            .push(&*COLUMNS)
            .push(", file_hash, access_count, last_viewed_at FROM cloud_assets WHERE id = ")
            .push_bind(id)
            .push(" AND upload_status != 'deleted' AND user_id = ")
            .push_bind(user_id);
        let row: Option<DetailRow> = query.build_query_as().fetch_optional(&self.database).await?;
        let row = row.ok_or(AppError::DriveAssetNotFound)?;
        if is_opened {
            self.record_access(id);
        }

        let asset = &row.asset;
        let url = if !Tiers::parse(&asset.storage_tiers).object_storage {
            download_path(id)
        } else if asset.is_public {
            self.storage.public_url(&asset.s3_key)
        } else {
            self.storage.temporary_url(&asset.s3_key, URL_LIFETIME)?.into()
        };
        Ok(AssetDetail {
            asset: self.present(row.asset),
            file_hash: row.file_hash,
            url,
            access_count: row.access_count,
            last_viewed_at: row.last_viewed_at,
        })
    }

    fn present(&self, row: AssetRow) -> Asset {
        let thumbnail = row.thumbnail_blob.filter(|image| !image.is_empty());
        let has_address = row.is_public && Tiers::parse(&row.storage_tiers).object_storage;
        Asset {
            id: row.id,
            original_name: row.original_name,
            mime_type: row.mime_type,
            kind: row.kind,
            size_bytes: row.size_bytes,
            folder_id: row.folder_id,
            folder_path: None,
            is_public: row.is_public,
            public_url: has_address.then(|| self.storage.public_url(&row.s3_key)),
            storage_tiers: row.storage_tiers,
            upload_status: row.upload_status,
            thumbnail: thumbnail.map(|image| format!("data:image/webp;base64,{}", BASE64_STANDARD.encode(image))),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }

    /// Opens a file for downloading, from object storage when it is there.
    pub async fn download(&self, id: i32, user_id: &str) -> Result<Download> {
        let row = sqlx::query!(
            "
            SELECT s3_key, original_name, mime_type, storage_tiers, gdrive_file_id
            FROM cloud_assets
            WHERE id = ? AND user_id = ? AND upload_status != 'deleted' AND purpose IN ('drive', 'memo')
            ",
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveAssetNotFound)?;
        self.record_access(id);

        let tiers = Tiers::parse(&row.storage_tiers);
        let mut file = None;
        if tiers.object_storage {
            file = self.storage.open(&row.s3_key).await.unwrap_or_else(|error| {
                tracing::error!(%error, id, "object storage did not send a file");
                None
            });
        }
        if tiers.google_drive
            && file.is_none()
            && let Some(google_drive_id) = &row.gdrive_file_id
        {
            file = self.google_drive.open(google_drive_id).await?;
        }
        let file = file.ok_or(AppError::DriveAllTiersFailed)?;
        Ok(Download {
            name: row.original_name,
            mime_type: row.mime_type,
            size: file.content_length(),
            content: Body::from_stream(file.bytes_stream()),
        })
    }

    /// Finds an address at which browsers save a file under its name. Files that are only on Google Drive go through this server.
    pub async fn download_url(&self, id: i32, user_id: &str, public_url: &PublicUrl) -> Result<DownloadUrl> {
        let row = sqlx::query!(
            "
            SELECT s3_key, original_name, storage_tiers, gdrive_file_id
            FROM cloud_assets
            WHERE id = ? AND user_id = ? AND upload_status != 'deleted' AND purpose IN ('drive', 'memo')
            ",
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveAssetNotFound)?;
        let tiers = Tiers::parse(&row.storage_tiers);
        if tiers.object_storage {
            self.record_access(id);
            let expires_at = Timestamp::now() + chrono::TimeDelta::from_std(URL_LIFETIME).expect("addresses are short-lived");
            let url = self.storage.download_url(&row.s3_key, &row.original_name, URL_LIFETIME)?;
            return Ok(DownloadUrl {
                url: url.into(),
                name: row.original_name,
                expires_at: Some(expires_at),
            });
        }
        // The download itself is what counts as opening the file here.
        if !tiers.google_drive || row.gdrive_file_id.is_none() || !self.google_drive.is_readable().await? {
            return Err(AppError::DriveAllTiersFailed);
        }
        Ok(DownloadUrl {
            url: public_url.to(&download_path(id)),
            name: row.original_name,
            expires_at: None,
        })
    }

    /// Renames, moves, publishes or hides a file. Returns it as lists show it.
    pub async fn change_asset(&self, id: i32, user_id: &str, changes: AssetChanges) -> Result<Asset> {
        let original_name = changes.original_name.as_deref().map(readable_name).transpose()?;
        let folder_id = changes.folder_id.value().map(String::as_str);
        check_place(&self.database, folder_id, user_id).await?;
        // This is the only part that can fail halfway, so it comes first.
        if let Some(is_public) = changes.is_public {
            self.change_visibility(id, user_id, is_public, Self::visibility_deadline()).await?;
        }
        let mut transaction = self.begin_change(user_id).await?;
        let folder_id = check_place(&mut *transaction, folder_id, user_id).await?;
        let changed = sqlx::query!(
            "
            UPDATE cloud_assets
            SET original_name = COALESCE(?, original_name), folder_id = IF(?, folder_id, ?), updated_at = ?
            WHERE id = ? AND user_id = ? AND upload_status != 'deleted' AND purpose IN ('drive', 'memo')
            ",
            original_name,
            changes.folder_id.is_keep(),
            folder_id,
            Timestamp::now(),
            id,
            user_id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::DriveAssetNotFound);
        }
        let mut query = QueryBuilder::new("SELECT ");
        query.push(&*COLUMNS).push(" FROM cloud_assets WHERE id = ").push_bind(id);
        let row = query.build_query_as().fetch_optional(&self.database).await?;
        row.map(|row| self.present(row)).ok_or(AppError::DriveAssetNotFound)
    }

    /// Finds which of the files a user has, with the folders they are in.
    pub(super) async fn homes(&self, ids: &[i32], user_id: &str) -> sqlx::Result<HashMap<i32, Option<String>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut query = QueryBuilder::new("SELECT id, folder_id FROM cloud_assets WHERE user_id = ");
        query
            .push_bind(user_id)
            .push(" AND upload_status != 'deleted' AND purpose IN ('drive', 'memo') AND id IN ");
        push_list(&mut query, ids);
        let rows: Vec<(i32, Option<String>)> = query.build_query_as().fetch_all(&self.database).await?;
        Ok(rows.into_iter().collect())
    }

    /// Moves files into a folder of the same user, or to the top.
    pub(super) async fn move_assets(&self, ids: &[i32], user_id: &str, folder_id: Option<&str>) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut transaction = self.begin_change(user_id).await?;
        let folder_id = check_place(&mut *transaction, folder_id, user_id).await?;
        let mut query = QueryBuilder::new("UPDATE cloud_assets SET folder_id = ");
        query.push_bind(folder_id).push(", updated_at = ").push_bind(Timestamp::now());
        query
            .push(" WHERE user_id = ")
            .push_bind(user_id)
            .push(" AND upload_status != 'deleted' AND purpose IN ('drive', 'memo') AND id IN ");
        push_list(&mut query, ids);
        query.build().execute(&mut *transaction).await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn delete_asset(&self, id: i32, user_id: &str) -> Result<()> {
        let file = self.stored_file(id, user_id).await?;
        self.delete_file(file).await
    }

    /// Deletes a file from everywhere, and then its record. When the file changes meanwhile, as when somebody publishes it, there
    /// may be something new to delete.
    pub(super) async fn delete_file(&self, mut file: StoredFile) -> Result<()> {
        loop {
            let google_drive_id = file.google_drive_id.as_deref();
            if file.is_public {
                // Everybody could still open the file, but its owner could not do anything about it any more. So its record stays
                // when this fails, and then Google Drive must still have the file as well.
                self.delete_object(&file.s3_key).await?;
                self.delete_from_google_drive(google_drive_id).await;
            } else {
                drop(self.delete_stored(&file.s3_key, google_drive_id).await);
            }
            if self.forget(&file).await? {
                return Ok(());
            }
            file = match self.stored_file(file.id, &file.user_id).await {
                // Another request has deleted it.
                Err(AppError::DriveAssetNotFound) => return Ok(()),
                file => file?,
            };
        }
    }

    /// Deletes the record of a file. Returns `false` when it has changed and needs another look.
    ///
    /// A file that is still on its way arrives after this. So its record stays, although nobody sees it, until it is known
    /// where the file went. Without that, nothing would know what is left to delete.
    async fn forget(&self, file: &StoredFile) -> sqlx::Result<bool> {
        let forgotten = if file.upload_token.is_some() {
            sqlx::query!(
                "
                UPDATE cloud_assets
                SET upload_status = ?, upload_token = NULL, file_hash = ?, folder_id = NULL, is_public = FALSE, size_bytes = 0, updated_at = ?
                WHERE id = ? AND s3_key = ? AND storage_tiers = ? AND is_public = ? AND upload_token = ?
                ",
                UploadStatus::Deleted,
                // The same file can be uploaded again.
                format!("deleted_{}", Uuid::new_v4()),
                Timestamp::now(),
                file.id,
                file.s3_key,
                file.storage_tiers,
                file.is_public,
                file.upload_token
            )
            .execute(&self.database)
            .await?
        } else {
            sqlx::query!(
                "DELETE FROM cloud_assets WHERE id = ? AND s3_key = ? AND storage_tiers = ? AND is_public = ? AND upload_token IS NULL",
                file.id,
                file.s3_key,
                file.storage_tiers,
                file.is_public
            )
            .execute(&self.database)
            .await?
        };
        Ok(forgotten.rows_affected() > 0)
    }

    /// Deletes a file whoever owns it. Its history goes with it.
    pub async fn delete_asset_of_anyone(&self, id: i32) -> Result<()> {
        let owner = sqlx::query_scalar!("SELECT user_id FROM cloud_assets WHERE id = ?", id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::DriveAssetNotFound)?;
        self.delete_asset(id, &owner).await
    }

    /// Keeps track of when and how often files are opened. That is no change of the file.
    pub(super) fn record_access(&self, id: i32) {
        let database = self.database.clone();
        let now = Timestamp::now();
        self.background.write("file access", async move {
            sqlx::query!(
                "UPDATE cloud_assets SET last_viewed_at = ?, access_count = access_count + 1 WHERE id = ?",
                now,
                id
            )
            .execute(&database)
            .await
            .map(drop)
        });
    }
}

fn download_path(id: i32) -> String {
    format!("/api/drive/assets/{id}/download")
}

/// Only uploads are named after nothing. Somebody who renames a file has to hear that the name is of no use.
fn readable_name(name: &str) -> Result<String> {
    filename::clean(name).ok_or_else(|| {
        let reason = if name.trim().is_empty() {
            Reason::Required
        } else {
            Reason::InvalidValue
        };
        AppError::invalid_field("originalName", reason)
    })
}
