//! What administrators see of the files of all users. They get no address at which a file could be opened.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{
    Drive,
    asset::{has_name, has_type, is_in_folder},
    folder::Ancestor,
    kind::KIND,
    status::{Purpose, UploadStatus},
};
use crate::{
    error::Result,
    listing::{Listing, MAX_LIMIT, Order, Paging, Until, default_limit, first_page},
    response::Page,
    time::Timestamp,
};

const DEFAULT_MOVE_LIMIT: u32 = 30;
const MAX_MOVE_LIMIT: u32 = 200;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SortKey {
    #[default]
    CreatedAt,
    Name,
    Size,
    AccessCount,
    LastViewedAt,
}

impl SortKey {
    fn column(self) -> &'static str {
        match self {
            Self::CreatedAt => "cloud_assets.created_at",
            Self::Name => "cloud_assets.original_name",
            Self::Size => "cloud_assets.size_bytes",
            Self::AccessCount => "cloud_assets.access_count",
            Self::LastViewedAt => "cloud_assets.last_viewed_at",
        }
    }
}

/// Object storage or Google Drive.
#[derive(Clone, Copy, Deserialize, strum::IntoStaticStr)]
enum Tier {
    L1,
    L3,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AnyAssetFilter {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
    #[garde(inner(length(chars, max = 100)))]
    q: Option<String>,
    user_id: Option<String>,
    folder_id: Option<String>,
    /// Files that are in both places are found in either.
    tier: Option<Tier>,
    status: Option<UploadStatus>,
    mime_type: Option<String>,
    /// What the files are there for. Those of the drive and of memos are listed otherwise.
    purpose: Option<Purpose>,
    #[serde(default)]
    sort: SortKey,
    #[serde(default)]
    order: Order,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnyAsset {
    id: i32,
    purpose: Purpose,
    user_id: String,
    user_email: String,
    original_name: String,
    mime_type: String,
    kind: String,
    size_bytes: i64,
    folder_id: Option<String>,
    folder_name: Option<String>,
    storage_tiers: String,
    upload_status: String,
    is_public: bool,
    access_count: i32,
    last_viewed_at: Option<Timestamp>,
    created_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AnyFolderFilter {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
    #[garde(inner(length(chars, max = 100)))]
    q: Option<String>,
    user_id: Option<String>,
    parent_id: Option<String>,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnyFolder {
    id: String,
    user_id: String,
    user_email: String,
    name: String,
    parent_id: Option<String>,
    /// The folders on the way from the top, ending with this one.
    #[sqlx(skip)]
    path: Vec<Ancestor>,
    asset_count: i64,
    total_bytes: i64,
    created_at: Timestamp,
}

const fn default_move_limit() -> u32 {
    DEFAULT_MOVE_LIMIT
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct MoveFilter {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_move_limit")]
    #[garde(range(min = 1, max = MAX_MOVE_LIMIT))]
    limit: u32,
    asset_id: Option<i32>,
    user_id: Option<String>,
    action: Option<String>,
    from: Option<Timestamp>,
    to: Option<Until>,
}

/// A file that was moved between object storage and Google Drive.
#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    id: i32,
    asset_id: i32,
    original_name: String,
    user_id: String,
    user_email: String,
    action: String,
    from_tier: String,
    to_tier: String,
    reason: String,
    created_at: Timestamp,
}

impl Drive {
    pub async fn assets_of_everyone(&self, filter: &AnyAssetFilter) -> Result<Page<AnyAsset>> {
        let listing = Listing {
            columns: &format!(
                "cloud_assets.id, cloud_assets.purpose, cloud_assets.user_id, user.email AS user_email, cloud_assets.original_name, cloud_assets.mime_type, \
                 {} AS kind, cloud_assets.size_bytes, cloud_assets.folder_id, drive_folders.name AS folder_name, \
                 cloud_assets.storage_tiers, cloud_assets.upload_status, cloud_assets.is_public, cloud_assets.access_count, \
                 cloud_assets.last_viewed_at, cloud_assets.created_at",
                *KIND
            ),
            from: "cloud_assets JOIN user ON user.id = cloud_assets.user_id \
                   LEFT JOIN drive_folders ON drive_folders.id = cloud_assets.folder_id",
            order: &filter.order.by(filter.sort.column(), "cloud_assets.id"),
        };
        let page = listing.page(&self.database, Paging::new(filter.page, filter.limit), |files| {
            files.when(true, "cloud_assets.upload_status != 'deleted'");
            files.when(filter.purpose.is_none(), "cloud_assets.purpose IN ('drive', 'memo')");
            files.equals("cloud_assets.purpose", filter.purpose);
            has_name(files, "cloud_assets.original_name", filter.q.as_deref());
            files.equals("cloud_assets.user_id", filter.user_id.clone());
            is_in_folder(files, "cloud_assets.folder_id", filter.folder_id.as_deref());
            files.in_set("cloud_assets.storage_tiers", filter.tier.map(Into::into));
            files.equals("cloud_assets.upload_status", filter.status);
            has_type(files, "cloud_assets.mime_type", filter.mime_type.as_deref());
        });
        Ok(page.await?)
    }

    pub async fn folders_of_everyone(&self, filter: &AnyFolderFilter) -> Result<Page<AnyFolder>> {
        let listing = Listing {
            columns: "drive_folders.id, drive_folders.user_id, user.email AS user_email, drive_folders.name, drive_folders.parent_id, \
                      (SELECT COUNT(*) FROM cloud_assets WHERE folder_id = drive_folders.id) AS asset_count, \
                      (SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM cloud_assets WHERE folder_id = drive_folders.id) \
                      AS total_bytes, drive_folders.created_at",
            from: "drive_folders JOIN user ON user.id = drive_folders.user_id",
            order: &Order::Desc.by("drive_folders.created_at", "drive_folders.id"),
        };
        let page = listing.page(&self.database, Paging::new(filter.page, filter.limit), |folders| {
            has_name(folders, "drive_folders.name", filter.q.as_deref());
            folders.equals("drive_folders.user_id", filter.user_id.clone());
            folders.equals("drive_folders.parent_id", filter.parent_id.clone());
        });
        let mut page: Page<AnyFolder> = page.await?;
        let mut paths = self.folder_paths(page.items.iter().map(|folder| folder.id.as_str())).await?;
        for folder in &mut page.items {
            folder.path = paths.remove(&folder.id).unwrap_or_default();
        }
        Ok(page)
    }

    /// Lists what the scheduled jobs and the users moved.
    pub async fn moves(&self, filter: &MoveFilter) -> Result<Page<Move>> {
        let listing = Listing {
            columns: "storage_lifecycle_logs.id, storage_lifecycle_logs.asset_id, cloud_assets.original_name, cloud_assets.user_id, \
                      user.email AS user_email, storage_lifecycle_logs.action, storage_lifecycle_logs.from_tier, \
                      storage_lifecycle_logs.to_tier, storage_lifecycle_logs.reason, storage_lifecycle_logs.created_at",
            from: "storage_lifecycle_logs JOIN cloud_assets ON cloud_assets.id = storage_lifecycle_logs.asset_id \
                   JOIN user ON user.id = cloud_assets.user_id",
            order: &Order::Desc.by("storage_lifecycle_logs.created_at", "storage_lifecycle_logs.id"),
        };
        let page = listing.page(&self.database, Paging::new(filter.page, filter.limit), |moves| {
            moves.equals("storage_lifecycle_logs.asset_id", filter.asset_id);
            moves.equals("cloud_assets.user_id", filter.user_id.clone());
            moves.equals("storage_lifecycle_logs.action", filter.action.clone());
            moves.between("storage_lifecycle_logs.created_at", filter.from, filter.to.map(Into::into));
        });
        Ok(page.await?)
    }
}
