//! Files of a page on their way to the blog. The files themselves stay closed, and only copies of them are open to everybody.

use std::{collections::HashMap, time::Duration};

use serde::Serialize;
use sqlx::types::Json;
use tokio::time::Instant;
use uuid::Uuid;

use super::{Memo, document::PublicFile, space::Space};
use crate::{
    error::{AppError, Result},
    image_type,
};

/// Larger pictures are not taken into memory.
const MAX_PICTURE_BYTES: i64 = 20 * 1024 * 1024;
/// The proxy gives up on an answer after a minute. What was done until then does not have to be done again.
const PATIENCE: Duration = Duration::from_secs(40);
const RETRY_AFTER: Duration = Duration::from_secs(1);

/// Why a file is missing in the blog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Obstacle {
    /// Nobody has sent the content yet, or it is gone.
    NoContent,
    TooLarge,
    /// A picture that cannot be made smaller, such as one in an unusual format.
    Unreadable,
    /// The user has no space left for a copy.
    NoSpace,
}

#[derive(Debug, Serialize)]
pub struct MissingFile {
    name: String,
    reason: Obstacle,
}

struct Source {
    id: String,
    name: String,
    hash: String,
    asset_id: i32,
    mime_type: Option<String>,
    size_bytes: Option<i64>,
}

impl Source {
    fn is_picture(&self) -> bool {
        self.mime_type.as_deref().is_some_and(|mime_type| mime_type.starts_with("image/"))
    }
}

impl Memo {
    /// Finds an address for each file that everybody can open, and tells which files have none. Pictures are made smaller and lose what a
    /// camera has written into them, such as where that was. What was sent before keeps its address.
    pub(super) async fn open_files_for_blog(&self, space: &Space, ids: Vec<Uuid>) -> Result<(HashMap<Uuid, PublicFile>, Vec<MissingFile>)> {
        let (mut open, mut missing) = (HashMap::new(), Vec::new());
        if ids.is_empty() {
            return Ok((open, missing));
        }
        let ids: Vec<_> = ids.iter().map(Uuid::to_string).collect();
        let sources = sqlx::query_as!(
            Source,
            r#"SELECT file.id, file.name, file.file_hash AS hash, file.asset_id, asset.mime_type AS "mime_type?",
                      asset.size_bytes AS "size_bytes?"
               FROM memo_file AS file
               LEFT JOIN cloud_assets AS asset ON asset.id = file.asset_id AND asset.user_id = ? AND asset.upload_status = 'ready'
               WHERE file.space_id = ? AND file.id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS shown)
               ORDER BY file.created_at, file.id"#,
            space.user_id,
            space.id,
            Json(ids) as _
        );
        let sources = sources.fetch_all(&self.database).await?;
        let hashes: Vec<_> = sources
            .iter()
            .filter(|file| file.is_picture())
            .map(|file| file.hash.clone())
            .collect();
        let known = self.neighbors.blog.known_images(&space.user_id, &hashes).await?;
        let deadline = Instant::now() + PATIENCE;
        for source in sources {
            let address = match known.get(&source.hash).filter(|_| source.is_picture()) {
                Some(address) => Ok(address.clone()),
                None if Instant::now() > deadline => return Err(AppError::ServiceUnavailable(RETRY_AFTER)),
                None => self.open_for_blog(&space.user_id, &source).await?,
            };
            match address {
                Ok(address) => {
                    let file = PublicFile {
                        address,
                        is_picture: source.is_picture(),
                        name: source.name,
                    };
                    open.insert(
                        Uuid::parse_str(&source.id).map_err(|error| AppError::InternalError(error.into()))?,
                        file,
                    );
                }
                Err(reason) => missing.push(MissingFile { name: source.name, reason }),
            }
        }
        Ok((open, missing))
    }

    async fn open_for_blog(&self, user_id: &str, source: &Source) -> Result<Result<String, Obstacle>> {
        let (Some(mime_type), Some(size_bytes)) = (&source.mime_type, source.size_bytes) else {
            return Ok(Err(Obstacle::NoContent));
        };
        if !source.is_picture() {
            return match self.drive.public_copy(source.asset_id, user_id).await {
                Ok(address) => Ok(Ok(address)),
                Err(error) => obstacle(error).map(Err),
            };
        }
        // The file as it is may say where and when it was taken.
        if !image_type::is_supported(mime_type) {
            return Ok(Err(Obstacle::Unreadable));
        }
        if size_bytes > MAX_PICTURE_BYTES {
            return Ok(Err(Obstacle::TooLarge));
        }
        let content = match self.drive.content(source.asset_id, user_id).await {
            Ok(content) => content,
            Err(error) => return obstacle(error).map(Err),
        };
        let (blog, hash, user_id) = (self.neighbors.blog.clone(), source.hash.clone(), user_id.to_owned());
        let take = async move { blog.take_image(&user_id, &hash, content).await };
        Ok(self
            .background
            .complete("picture for the blog", take)
            .await?
            .ok_or(Obstacle::Unreadable))
    }
}

/// The text goes to the blog without a file that can never come along. Other failures stay failures.
fn obstacle(error: AppError) -> Result<Obstacle> {
    match error {
        AppError::DriveAssetNotFound => Ok(Obstacle::NoContent),
        AppError::DriveFileTooLarge => Ok(Obstacle::TooLarge),
        AppError::DriveQuotaExceeded => Ok(Obstacle::NoSpace),
        error => Err(error),
    }
}
