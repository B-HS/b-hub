mod admin;
mod asset;
mod folder;
mod google_drive;
mod item;
mod kind;
mod lifecycle;
mod receive;
mod status;
mod tiers;
mod upload;
mod usage;
mod visibility;

use std::sync::Arc;

use sqlx::{Encode, MySql, MySqlPool, QueryBuilder, Transaction, Type};
use url::Url;

use crate::{background::Background, storage::Storage};

pub use admin::{AnyAsset, AnyAssetFilter, AnyFolder, AnyFolderFilter, Move, MoveFilter};
pub use asset::{Asset, AssetChanges, AssetDetail, AssetFilter, DownloadUrl};
pub use folder::{Folder, FolderChanges, FolderContent, FolderDetail, NewFolder};
pub use google_drive::{DriveAccess, GoogleDrive};
pub use item::{Outcome, Selection, Target, VisibilityChange};
pub use tiers::Tiers;
pub use upload::{CompletedUpload, FinishedUpload, NewUpload, PreparedUpload, StartedUpload, UploadedFile};
pub use usage::{KindUsage, Quota};

/// Clients ask for what is outside of any folder by this name.
const ROOT_FOLDER: &str = "root";

/// Stores the files of users. Each file lives in object storage, on Google Drive or in both.
#[derive(Clone)]
pub struct Drive {
    database: MySqlPool,
    background: Background,
    storage: Storage,
    google_drive: GoogleDrive,
    /// Where browsers send files. Missing when there is no upload server.
    upload_url: Option<Arc<str>>,
    max_upload_bytes: i64,
}

/// The server that receives files from browsers.
pub struct UploadConfig<'a> {
    /// Any address of the server. Images for the blog have one of their own there.
    pub server_url: &'a str,
    pub max_bytes: u64,
}

impl Drive {
    pub fn new(
        database: MySqlPool,
        background: Background,
        storage: Storage,
        google_drive: GoogleDrive,
        uploads: &UploadConfig<'_>,
    ) -> Self {
        Self {
            database,
            background,
            storage,
            google_drive,
            upload_url: upload_url(uploads.server_url).map(Into::into),
            max_upload_bytes: i64::try_from(uploads.max_bytes).unwrap_or(i64::MAX),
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

fn upload_url(server_url: &str) -> Option<String> {
    let server = Url::parse(server_url).ok()?;
    server.join("/upload").ok().map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_where_to_send_files() {
        for server in [
            "https://upload.example.test",
            "https://upload.example.test/",
            "https://upload.example.test/upload-blog-image",
        ] {
            assert_eq!(
                upload_url(server).as_deref(),
                Some("https://upload.example.test/upload"),
                "{server}"
            );
        }
        assert_eq!(upload_url(""), None);
    }
}
