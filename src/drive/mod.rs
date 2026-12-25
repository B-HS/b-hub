mod asset;
mod folder;
mod google_drive;
mod lifecycle;
mod tiers;
mod upload;

use sqlx::MySqlPool;

use crate::{background::Background, storage::Storage};

pub use asset::{Asset, AssetChanges, AssetDetail, AssetFilter, ChangedAsset, Quota};
pub use folder::{CreatedFolder, Folder, FolderChanges, FolderDetail, NewFolder};
pub use google_drive::{DriveAccess, GoogleDrive};
pub use upload::{CompletedUpload, FinishedUpload, NewUpload, PreparedUpload, StartedUpload, UploadedFile};

/// Stores the files of users. Each file lives in object storage, on Google Drive or in both.
#[derive(Clone)]
pub struct Drive {
    database: MySqlPool,
    background: Background,
    storage: Storage,
    google_drive: GoogleDrive,
}

impl Drive {
    pub fn new(database: MySqlPool, background: Background, storage: Storage, google_drive: GoogleDrive) -> Self {
        Self {
            database,
            background,
            storage,
            google_drive,
        }
    }
}
