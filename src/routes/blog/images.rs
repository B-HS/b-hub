use std::{collections::BTreeSet, sync::Arc};

use axum::{
    Router,
    extract::State,
    routing::{get, post},
};
use garde::Validate;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlConnection, MySqlPool, types::Json};
use uuid::Uuid;

use crate::{
    AppState, UploadServer,
    access::{action, resource},
    blog::{UploadToken, UploadTokens, image_key},
    error::{AppError, Result},
    extract::{CurrentUser, Id, Permitted, ValidJson},
    response::Success,
    storage::Storage,
    time::Timestamp,
    uri::COMPONENT,
};

pub const MIME_TYPE: &str = "image/webp";

/// What browsers escape in the path of an address.
const PATH: AsciiSet = CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'}');
/// What `encodeURI` escapes, and what would end the path.
const ADDRESS: AsciiSet = PATH.add(b'%').add(b'[').add(b'\\').add(b']').add(b'|');
/// What `encodeURIComponent` escapes in each part of the path.
const PARTS: AsciiSet = COMPONENT.remove(b'/');
/// What the storage itself escapes.
const OBJECT: AsciiSet = PARTS.add(b'!').add(b'*').add(b'\'').add(b'(').add(b')');

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/images", get(list))
        .route("/images/prepare", post(prepare))
        .route("/images/complete", post(complete))
        .route("/images/{id}", get(show).delete(remove))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    id: String,
    r2_key: String,
    url: String,
    mime_type: String,
    size_bytes: i32,
    width: Option<i32>,
    height: Option<i32>,
    created_at: Timestamp,
}

/// An image as it is stored.
#[derive(FromRow)]
pub struct ImageRow {
    pub id: String,
    pub r2_key: String,
    mime_type: String,
    size_bytes: i32,
    width: Option<i32>,
    height: Option<i32>,
    created_at: Timestamp,
}

impl ImageRow {
    pub fn describe(self, storage: &Storage) -> Image {
        Image {
            url: storage.public_url(&self.r2_key),
            id: self.id,
            r2_key: self.r2_key,
            mime_type: self.mime_type,
            size_bytes: self.size_bytes,
            width: self.width,
            height: self.height,
            created_at: self.created_at,
        }
    }
}

/// A post that shows an image.
pub struct ImageUse {
    pub r2_key: String,
    pub post_id: i32,
    pub title: String,
    /// Only the changes that are not published yet show it.
    pub is_draft: bool,
}

#[derive(Serialize)]
pub struct ImageList {
    images: Vec<Image>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    #[serde(flatten)]
    token: UploadToken,
    upload_url: String,
}

/// What the upload server stored, reported by the browser that uploaded it.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct CompletedUpload {
    asset_id: Uuid,
    s3_key: String,
    upload_token: String,
    #[garde(range(min = 1))]
    size_bytes: i32,
    #[garde(inner(range(min = 0)))]
    width: Option<i32>,
    #[garde(inner(range(min = 0)))]
    height: Option<i32>,
}

/// An image that nothing is recorded about yet.
pub struct NewImage {
    pub id: Uuid,
    pub uploaded_by: String,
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

#[derive(Serialize)]
pub struct DeletedImage {
    pub id: String,
}

/// Lists the images that can be used in posts, which are those that no message contains.
pub async fn list(
    _: Permitted<resource::Image, action::Read>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
) -> Result<Success<ImageList>> {
    let rows = sqlx::query_as!(
        ImageRow,
        "
        SELECT id, r2_key, mime_type, size_bytes, width, height, created_at
        FROM image_assets
        WHERE NOT EXISTS (SELECT 1 FROM message_images WHERE message_images.imageId = image_assets.id)
        ORDER BY created_at DESC
        "
    )
    .fetch_all(&database)
    .await?;
    let images = rows.into_iter().map(|row| row.describe(&storage)).collect();
    Ok(Success(ImageList { images }))
}

/// Shows any image, so that editors can check on one that they have just uploaded.
async fn show(
    _: Permitted<resource::Image, action::Read>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    Id(id): Id<String>,
) -> Result<Success<Image>> {
    let row = sqlx::query_as!(
        ImageRow,
        "SELECT id, r2_key, mime_type, size_bytes, width, height, created_at FROM image_assets WHERE id = ?",
        id
    )
    .fetch_optional(&database)
    .await?
    .ok_or(AppError::NotFound)?;
    Ok(Success(row.describe(&storage)))
}

/// An image to look for in posts.
#[derive(Serialize)]
struct Wanted<'a> {
    key: &'a str,
    spellings: BTreeSet<String>,
}

/// Collects how the address of an image may be written. Old keys can contain spaces or Korean, which addresses escape.
fn spellings(key: &str) -> BTreeSet<String> {
    let escaped = [&PATH, &ADDRESS, &PARTS, &OBJECT].map(|set| utf8_percent_encode(key, set).to_string());
    escaped.into_iter().chain([key.to_owned()]).collect()
}

/// Finds the posts that show some of the images, whether readers see that already or only the draft does.
///
/// Keys may contain the wildcards of patterns, so they are not looked for with one.
pub async fn posts_with_images(connection: &mut MySqlConnection, keys: &[impl AsRef<str>]) -> sqlx::Result<Vec<ImageUse>> {
    let wanted = keys.iter().map(AsRef::as_ref).map(|key| Wanted {
        key,
        spellings: spellings(key),
    });
    sqlx::query_as!(
        ImageUse,
        r#"
        SELECT image.r2_key COLLATE utf8mb4_bin AS "r2_key!", posts.postId AS post_id, posts.title,
               MAX(INSTR(posts.description COLLATE utf8mb4_bin, image.spelling)) = 0 AS "is_draft!: bool"
        FROM JSON_TABLE(?, '$[*]' COLUMNS (r2_key VARCHAR(255) PATH '$.key',
                                           NESTED PATH '$.spellings[*]' COLUMNS (spelling TEXT PATH '$'))) AS image
        JOIN posts
        LEFT JOIN post_drafts ON post_drafts.post_id = posts.postId
        WHERE INSTR(posts.description COLLATE utf8mb4_bin, image.spelling) > 0
           OR INSTR(post_drafts.description COLLATE utf8mb4_bin, image.spelling) > 0
        GROUP BY image.r2_key COLLATE utf8mb4_bin, posts.postId
        ORDER BY posts.postId DESC
        "#,
        Json(wanted.collect::<Vec<_>>()) as _
    )
    .fetch_all(connection)
    .await
}

/// Deletes an image from the storage and then its row, which stays when the storage fails. Unless this is forced, an image that
/// a post, a draft or a message shows is refused. Messages count until they are gone for good, because they can be restored.
pub async fn delete_image(database: &MySqlPool, storage: &Storage, id: &str, force: bool) -> Result<()> {
    let mut transaction = database.begin().await?;
    // No message can attach the image from here on.
    let key = sqlx::query_scalar!("SELECT r2_key FROM image_assets WHERE id = ? FOR UPDATE", id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(AppError::NotFound)?;
    if !force {
        let is_attached = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM message_images WHERE imageId = ?) AS "is_attached: bool""#,
            id
        );
        let is_attached = is_attached.fetch_one(&mut *transaction).await?;
        if is_attached || !posts_with_images(&mut transaction, &[&key]).await?.is_empty() {
            return Err(AppError::BlogImageInUse);
        }
    }
    storage.delete(&key).await?;
    sqlx::query!("DELETE FROM image_assets WHERE id = ?", id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(())
}

pub async fn prepare(
    _: Permitted<resource::Image, action::Write>,
    CurrentUser(user): CurrentUser,
    State(upload_server): State<Arc<UploadServer>>,
) -> Result<Success<Upload>> {
    let token = UploadTokens::new(upload_server.secret.as_deref())?.issue(&user.id);
    upload_server.expected_images.expect_one();
    Ok(Success(Upload {
        token,
        upload_url: upload_server.url.clone(),
    }))
}

/// Records an image that the upload server has stored. The token proves that an administrator started the upload.
pub async fn complete(
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    State(upload_server): State<Arc<UploadServer>>,
    ValidJson(upload): ValidJson<CompletedUpload>,
) -> Result<Success<StoredImage>> {
    let uploaded_by = UploadTokens::new(upload_server.secret.as_deref())?.verify(&upload.upload_token, upload.asset_id)?;
    if upload.s3_key != image_key(upload.asset_id) {
        return Err(AppError::Unauthorized);
    }
    let known = |length: Option<i32>| length.filter(|length| *length > 0);
    let image = NewImage {
        id: upload.asset_id,
        uploaded_by,
        size_bytes: upload.size_bytes,
        width: known(upload.width),
        height: known(upload.height),
    };
    record(&database, &storage, image).await.map(Success)
}

pub async fn exists(database: &MySqlPool, id: Uuid) -> Result<bool> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM image_assets WHERE id = ?) AS "exists: bool""#,
        id.to_string()
    );
    Ok(exists.fetch_one(database).await?)
}

/// Records an image that is in the storage under the key of its id.
pub async fn record(database: &MySqlPool, storage: &Storage, image: NewImage) -> Result<StoredImage> {
    let key = image_key(image.id);
    let now = Timestamp::now();
    sqlx::query!(
        "
        INSERT INTO image_assets (id, r2_key, bucket, mime_type, size_bytes, width, height, uploaded_by, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ",
        image.id.to_string(),
        key,
        storage.bucket_name().unwrap_or_default(),
        MIME_TYPE,
        image.size_bytes,
        image.width,
        image.height,
        image.uploaded_by,
        now,
        now
    )
    .execute(database)
    .await?;
    Ok(StoredImage {
        id: image.id,
        url: storage.public_url(&key),
        mime_type: MIME_TYPE,
        size_bytes: image.size_bytes,
        width: image.width,
        height: image.height,
    })
}

pub async fn remove(
    _: Permitted<resource::Image, action::Delete>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    Id(id): Id<String>,
) -> Result<Success<DeletedImage>> {
    let key = sqlx::query_scalar!("SELECT r2_key FROM image_assets WHERE id = ?", id)
        .fetch_optional(&database)
        .await?
        .ok_or(AppError::NotFound)?;
    if key != format!("{id}.webp") && key != format!("blog/{id}.webp") {
        return Err(AppError::Forbidden);
    }
    storage.delete(&key).await?;
    sqlx::query!("DELETE FROM image_assets WHERE id = ?", id).execute(&database).await?;
    Ok(Success(DeletedImage { id }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells_ordinary_keys_only_one_way() {
        for key in ["11111111-1111-4111-8111-111111111111.webp", "blog/a_b~1.webp"] {
            assert_eq!(spellings(key), BTreeSet::from([key.to_owned()]));
        }
    }

    #[test]
    fn spells_keys_as_addresses_do() {
        for (key, expected) in [
            ("old/my photo.webp", &["old/my photo.webp", "old/my%20photo.webp"][..]),
            ("사진.webp", &["사진.webp", "%EC%82%AC%EC%A7%84.webp"]),
            ("100%.webp", &["100%.webp", "100%25.webp"]),
            (
                "a [1] (b).webp",
                &[
                    "a [1] (b).webp",
                    "a%20[1]%20(b).webp",
                    "a%20%5B1%5D%20(b).webp",
                    "a%20%5B1%5D%20%28b%29.webp",
                ],
            ),
            ("a&b.webp", &["a&b.webp", "a%26b.webp"]),
        ] {
            assert_eq!(spellings(key), expected.iter().map(|text| (*text).to_owned()).collect(), "{key}");
        }
    }
}
