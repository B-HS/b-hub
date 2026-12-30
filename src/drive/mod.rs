mod admin;
mod asset;
mod folder;
mod google_drive;
mod item;
mod kind;
mod lifecycle;
mod list;
mod picture;
mod receive;
mod status;
mod tiers;
mod upload;
mod usage;
mod visibility;

use std::sync::Arc;

use sqlx::{Encode, MySql, MySqlPool, QueryBuilder, Transaction, Type};

use crate::{background::Background, storage::Storage};

pub use admin::{AnyAsset, AnyAssetFilter, AnyFolder, AnyFolderFilter, Move, MoveFilter};
pub use asset::URL_LIFETIME;
pub use asset::{Asset, AssetChanges, AssetDetail, AssetFilter, DownloadUrl};
pub use folder::{Folder, FolderChanges, FolderContent, FolderDetail, NewFolder};
pub use google_drive::GoogleDrive;
pub use item::{Outcome, Selection, Target, VisibilityChange};
pub use list::{ListedFile, add_to_list, take_off_list};
pub use picture::{MAX_PICTURE_BYTES, PreparedPicture, picture_key};
pub use status::COUNTED;
pub use status::Purpose;
pub use tiers::Tiers;
pub use upload::{MemoUpload, NewUpload, PreparedUpload, UploadedFile, new_key, new_public_key, public_key_for};
pub use usage::{KindUsage, Quota, space};

/// Clients ask for what is outside of any folder by this name.
const ROOT_FOLDER: &str = "root";

/// Stores the files of users. Each file lives in object storage, on Google Drive or in both.
#[derive(Clone)]
pub struct Drive {
    database: MySqlPool,
    background: Background,
    storage: Storage,
    google_drive: GoogleDrive,
    /// Where browsers send files.
    upload_url: Arc<str>,
    max_upload_bytes: i64,
}

impl Drive {
    pub fn new(
        database: MySqlPool,
        background: Background,
        storage: Storage,
        google_drive: GoogleDrive,
        upload_url: String,
        max_upload_bytes: u64,
    ) -> Self {
        Self {
            database,
            background,
            storage,
            google_drive,
            upload_url: upload_url.into(),
            max_upload_bytes: i64::try_from(max_upload_bytes).unwrap_or(i64::MAX),
        }
    }

    /// The same files through other connections, so that scheduled work does not use up those of requests.
    pub fn with_database(&self, database: MySqlPool) -> Self {
        Self { database, ..self.clone() }
    }

    /// Begins a change that depends on what else a user has, such as folders, their names or the space that is left. Others of
    /// the same user wait until it is over, so that what was checked stays true.
    async fn begin_change(&self, user_id: &str) -> sqlx::Result<Transaction<'static, MySql>> {
        let mut transaction = self.database.begin().await?;
        sqlx::query_scalar!("SELECT id FROM user WHERE id = ? FOR UPDATE", user_id)
            .fetch_one(&mut *transaction)
            .await?;
        Ok(transaction)
    }
}

/// Adds a list of values, as after `IN`. It must not be empty.
fn push_list<'a, T: 'a + Encode<'a, MySql> + Type<MySql>>(query: &mut QueryBuilder<MySql>, values: impl IntoIterator<Item = T>) {
    query.push("(");
    let mut list = query.separated(", ");
    for value in values {
        list.push_bind(value);
    }
    query.push(")");
}
