//! Pictures that posts and messages show. All of them are WebP, whatever was sent.

use std::{collections::HashMap, io, time::Duration};

use axum::body::Bytes;
use serde::Serialize;
use sqlx::{MySqlPool, types::Json};
use tokio::{
    sync::Semaphore,
    time::{Instant, timeout_at},
};
use uuid::Uuid;

use super::Blog;
use crate::{
    domain::Domain,
    drive::{ListedFile, Purpose, add_to_list, picture_key},
    error::{AppError, Result},
    heavy::{self, Busy, Lane},
    picture::{self, PictureError, Webp},
    storage::Storage,
    time::Timestamp,
};

const IMAGE_TYPE: &str = "image/webp";
/// How long a picture waits until it is its turn to be converted.
const PATIENCE: Duration = Duration::from_secs(60);
/// When whoever was sent away may ask again.
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// Pictures are converted one after the other, because each of them takes much memory.
static CONVERSIONS: Semaphore = Semaphore::const_new(1);

/// A picture that nothing is recorded about yet.
pub struct NewImage {
    pub id: Uuid,
    pub uploaded_by: String,
    /// The SHA-256 of what was sent, which finds the picture when the same is sent again.
    pub source_hash: String,
    pub size_bytes: i32,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredImage {
    id: Uuid,
    pub url: String,
    mime_type: &'static str,
    size_bytes: i32,
    width: Option<i32>,
    height: Option<i32>,
}

impl NewImage {
    pub fn new(id: Uuid, uploaded_by: String, source_hash: String, image: &Webp) -> Result<Self> {
        Ok(Self {
            id,
            uploaded_by,
            source_hash,
            size_bytes: i32::try_from(image.content.len()).map_err(|error| AppError::InternalError(error.into()))?,
            width: i32::try_from(image.width).ok(),
            height: i32::try_from(image.height).ok(),
        })
    }
}

/// Converts a picture as soon as it is its turn. The inner failure says that this is no picture that can be converted.
pub async fn convert<C: AsRef<[u8]>>(read: impl Fn() -> io::Result<C> + Clone + Send + 'static) -> Result<Result<Webp, PictureError>> {
    let deadline = Instant::now() + PATIENCE;
    let busy = || AppError::ServiceUnavailable(RETRY_AFTER);
    let Ok(turn) = timeout_at(deadline, CONVERSIONS.acquire()).await else {
        return Err(busy());
    };
    let _turn = turn.expect("nothing closes this");
    loop {
        let read = read.clone();
        let work = move || read().map(|content| picture::to_webp(content.as_ref()));
        match heavy::run(Domain::Blog, Lane::Large, work).await {
            Ok(webp) => return Ok(webp?),
            Err(Busy) if Instant::now() < deadline => {}
            Err(Busy) => return Err(busy()),
        }
    }
}

async fn image_exists(database: &MySqlPool, id: Uuid) -> Result<bool> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM image_assets WHERE id = ?) AS "exists: bool""#,
        id.to_string()
    );
    Ok(exists.fetch_one(database).await?)
}

/// Stores a picture and records it, both as a picture and on the list of files. Nothing may have its id yet.
pub async fn store_image(database: &MySqlPool, storage: &Storage, image: NewImage, key: &str, content: Vec<u8>) -> Result<StoredImage> {
    let id = image.id;
    storage.upload(key, content, IMAGE_TYPE).await?;
    let recorded = record(database, storage, image, key).await;
    if recorded.is_err() && !image_exists(database, id).await? {
        storage.delete_quietly(key).await;
    }
    recorded
}

async fn record(database: &MySqlPool, storage: &Storage, image: NewImage, key: &str) -> Result<StoredImage> {
    let now = Timestamp::now();
    let mut transaction = database.begin().await?;
    sqlx::query!(
        "
        INSERT INTO image_assets (id, r2_key, bucket, mime_type, size_bytes, width, height, checksum, uploaded_by, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ",
        image.id.to_string(),
        key,
        storage.bucket_name().unwrap_or_default(),
        IMAGE_TYPE,
        image.size_bytes,
        image.width,
        image.height,
        image.source_hash,
        image.uploaded_by,
        now,
        now
    )
    .execute(&mut *transaction)
    .await?;
    let listed = ListedFile {
        user_id: &image.uploaded_by,
        purpose: Purpose::Blog,
        key,
        name: key.rsplit('/').next().unwrap_or(key),
        mime_type: IMAGE_TYPE,
        size_bytes: image.size_bytes.into(),
        is_public: true,
    };
    add_to_list(&mut *transaction, listed).await?;
    transaction.commit().await?;
    Ok(StoredImage {
        id: image.id,
        url: storage.public_url(key),
        mime_type: IMAGE_TYPE,
        size_bytes: image.size_bytes,
        width: image.width,
        height: image.height,
    })
}

impl Blog {
    /// Finds the addresses of pictures that the user has sent before, by what they were made of.
    pub async fn known_images(&self, user_id: &str, source_hashes: &[String]) -> sqlx::Result<HashMap<String, String>> {
        let rows = sqlx::query!(
            r#"SELECT checksum AS "hash!", MIN(r2_key) AS "key!" FROM image_assets
               WHERE uploaded_by = ? AND checksum IN (SELECT hash COLLATE utf8mb4_bin FROM JSON_TABLE(?, '$[*]' COLUMNS (hash VARCHAR(64) PATH '$')) AS wanted)
               GROUP BY checksum"#,
            user_id,
            Json(source_hashes) as _
        );
        let rows = rows.fetch_all(&self.database).await?;
        Ok(rows.into_iter().map(|row| (row.hash, self.storage.public_url(&row.key))).collect())
    }

    /// Makes a picture for posts of one that is somewhere else in the hub, without what a camera has written into it. Returns its
    /// address, or nothing when it cannot be converted.
    pub async fn take_image(&self, user_id: &str, source_hash: &str, content: Bytes) -> Result<Option<String>> {
        let image = match convert(move || Ok(content.clone())).await? {
            Ok(image) => image,
            Err(error) => {
                tracing::info!(%error, "a picture could not be converted for the blog");
                return Ok(None);
            }
        };
        // Another request may have done the same meanwhile.
        if let Some(address) = self.known_images(user_id, &[source_hash.to_owned()]).await?.remove(source_hash) {
            return Ok(Some(address));
        }
        let id = Uuid::new_v4();
        let key = picture_key(id);
        let new = NewImage::new(id, user_id.to_owned(), source_hash.to_owned(), &image)?;
        let stored = store_image(&self.database, &self.storage, new, &key, image.content).await?;
        Ok(Some(stored.url))
    }
}
