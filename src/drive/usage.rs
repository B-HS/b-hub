use serde::Serialize;
use sqlx::{FromRow, MySqlExecutor, QueryBuilder};

use super::{
    Drive, ROOT_FOLDER,
    folder::check_folder,
    kind::KIND,
    status::{COUNTED, LISTED},
    tiers::MAX_OBJECT_BYTES,
    upload::BLOCKED_EXTENSIONS,
};
use crate::error::Result;

#[derive(Serialize)]
pub struct Quota {
    pub used: i64,
    pub total: i64,
    pub remaining: i64,
    pub limits: UploadLimits,
}

/// What clients check before they send a file.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadLimits {
    max_file_bytes: i64,
    blocked_extensions: [&'static str; BLOCKED_EXTENSIONS.len()],
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KindUsage {
    kind: String,
    count: i64,
    #[sqlx(rename = "bytes")]
    size_bytes: i64,
}

/// The space of a user, and how much of it is taken up.
#[derive(FromRow)]
pub(super) struct Space {
    pub total: i64,
    pub used: i64,
}

impl Space {
    pub fn has_room_for(&self, bytes: i64) -> bool {
        self.used.saturating_add(bytes) <= self.total
    }
}

impl Drive {
    pub async fn quota(&self, user_id: &str) -> Result<Quota> {
        let (space, max_file_bytes) = tokio::join!(space(&self.database, user_id, None), self.max_file_bytes());
        let Space { total, used } = space?;
        Ok(Quota {
            used,
            total,
            remaining: total - used,
            limits: UploadLimits {
                max_file_bytes,
                blocked_extensions: BLOCKED_EXTENSIONS,
            },
        })
    }

    /// Adds up the files of a user by what they are about.
    pub async fn usage(&self, user_id: &str, folder_id: Option<&str>) -> Result<Vec<KindUsage>> {
        let mut query = QueryBuilder::new("SELECT ");
        query
            .push(&*KIND)
            .push(" AS kind, CAST(SUM(")
            .push(LISTED)
            .push(") AS SIGNED) AS count, CAST(SUM(IF(")
            .push(COUNTED)
            .push(", size_bytes, 0)) AS SIGNED) AS bytes FROM cloud_assets WHERE (")
            .push(LISTED)
            .push(" OR ")
            .push(COUNTED)
            .push(") AND purpose = 'drive' AND user_id = ")
            .push_bind(user_id.to_owned());
        match folder_id {
            None => {}
            Some(ROOT_FOLDER) => {
                query.push(" AND folder_id IS NULL");
            }
            Some(folder_id) => {
                check_folder(&self.database, folder_id, user_id).await?;
                query.push(" AND folder_id = ").push_bind(folder_id.to_owned());
            }
        }
        query.push(" GROUP BY kind ORDER BY bytes DESC, kind");
        Ok(query.build_query_as().fetch_all(&self.database).await?)
    }

    /// The largest file that somebody can send. Large files have to go to Google Drive.
    pub(super) async fn max_file_bytes(&self) -> i64 {
        if self.google_drive.is_connected().await {
            self.max_upload_bytes
        } else {
            self.max_upload_bytes.min(MAX_OBJECT_BYTES)
        }
    }
}

/// Finds out how much room a user has, without a file whose size is about to change.
pub(super) async fn space(executor: impl MySqlExecutor<'_>, user_id: &str, except: Option<i32>) -> Result<Space> {
    let mut query = QueryBuilder::new(
        "SELECT storage_quota_bytes AS total, \
         (SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM cloud_assets WHERE user_id = user.id AND ",
    );
    query.push(COUNTED);
    if let Some(id) = except {
        query.push(" AND id != ").push_bind(id);
    }
    query.push(") AS used FROM user WHERE id = ").push_bind(user_id.to_owned());
    Ok(query.build_query_as().fetch_one(executor).await?)
}
