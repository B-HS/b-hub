use std::{collections::BTreeSet, slice, sync::Arc};

use axum::{
    Router,
    extract::State,
    routing::{get, post},
};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde::Serialize;
use sqlx::{FromRow, MySqlConnection, MySqlPool, types::Json};

use crate::{
    AppState, UploadServer,
    access::{action, resource},
    drive::{Drive, PreparedPicture, Purpose, take_off_list},
    error::{AppError, Result},
    extract::{CurrentUser, Id, Permitted},
    response::Success,
    storage::Storage,
    time::Timestamp,
    uri::COMPONENT,
};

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
        .route("/images/{id}", get(show))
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
    /// Where the image was before it moved. Posts may still show it there.
    pub former_key: Option<String>,
    mime_type: String,
    size_bytes: i32,
    width: Option<i32>,
    height: Option<i32>,
    created_at: Timestamp,
}

/// Where an image is and was.
#[derive(Clone, FromRow)]
pub struct ImageKeys {
    pub r2_key: String,
    pub former_key: Option<String>,
}

impl ImageKeys {
    fn all(&self) -> impl Iterator<Item = &str> {
        [Some(&self.r2_key), self.former_key.as_ref()]
            .into_iter()
            .flatten()
            .map(String::as_str)
    }
}

impl ImageRow {
    pub fn keys(&self) -> ImageKeys {
        ImageKeys {
            r2_key: self.r2_key.clone(),
            former_key: self.former_key.clone(),
        }
    }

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
        SELECT id, r2_key, former_key, mime_type, size_bytes, width, height, created_at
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
        "SELECT id, r2_key, former_key, mime_type, size_bytes, width, height, created_at FROM image_assets WHERE id = ?",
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
pub async fn posts_with_images(connection: &mut MySqlConnection, images: &[ImageKeys]) -> sqlx::Result<Vec<ImageUse>> {
    let wanted = images.iter().map(|image| Wanted {
        key: &image.r2_key,
        spellings: image.all().flat_map(spellings).collect(),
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

/// Deletes an image from the storage, wherever it is and was, and then its row, which stays when the storage fails. Unless this is forced, an image that
/// a post, a draft or a message shows is refused. Messages count until they are gone for good, because they can be restored.
pub async fn delete_image(database: &MySqlPool, storage: &Storage, id: &str, force: bool) -> Result<()> {
    let mut transaction = database.begin().await?;
    // No message can attach the image from here on.
    let keys = sqlx::query_as!(ImageKeys, "SELECT r2_key, former_key FROM image_assets WHERE id = ? FOR UPDATE", id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(AppError::NotFound)?;
    if !force {
        let is_attached = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM message_images WHERE imageId = ?) AS "is_attached: bool""#,
            id
        );
        let is_attached = is_attached.fetch_one(&mut *transaction).await?;
        if is_attached || !posts_with_images(&mut transaction, slice::from_ref(&keys)).await?.is_empty() {
            return Err(AppError::BlogImageInUse);
        }
    }
    for key in keys.all() {
        storage.delete(key).await?;
    }
    sqlx::query!("DELETE FROM image_assets WHERE id = ?", id)
        .execute(&mut *transaction)
        .await?;
    take_off_list(&mut *transaction, Purpose::Blog, &keys.r2_key).await?;
    transaction.commit().await?;
    Ok(())
}

/// Permits to send an image.
async fn prepare(
    _: Permitted<resource::Image, action::Write>,
    CurrentUser(user): CurrentUser,
    State(upload_server): State<Arc<UploadServer>>,
    State(drive): State<Drive>,
) -> Result<Success<PreparedPicture>> {
    if !upload_server.is_open {
        return Err(AppError::ServiceNotConfigured);
    }
    Ok(Success(drive.prepare_picture(&user.id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        iidx::testing::FakeStorage,
        testing::{Actor, TestServer},
    };

    /// Pictures that have moved are still known where they were, at the former domain as well as at the present one.
    #[tokio::test]
    async fn knows_pictures_at_their_former_address() {
        let storage = FakeStorage::default();
        let config = storage.start().await;
        let server = TestServer::start_configured("former_pictures", |hub| {
            hub.storage = Some(config);
            hub.storage_public_url = "https://files.example.test".to_owned();
        })
        .await;
        let database = &server.state.database;
        sqlx::raw_sql(
            "INSERT INTO image_assets (id, r2_key, former_key, mime_type, size_bytes, width, height, created_at, updated_at) VALUES
                 ('former-1', 'files/1.webp', 'old/1.webp', 'image/webp', 5, 40, 20, NOW(), NOW());
             INSERT INTO posts (postId, title, description, created_at, updated_at) VALUES
                 (900, '글', '![](https://blogimg.gumyo.net/old/1.webp) ![](https://files.example.test/files/1.webp)', NOW(), NOW())",
        )
        .execute(database)
        .await
        .unwrap();
        for key in ["old/1.webp", "files/1.webp"] {
            storage.put(key, "image/webp", "image");
        }

        let post = server.get(Actor::Admin, "/api/blog/admin/posts/900").await;
        assert_eq!(post.body["data"]["post"]["images"].as_array().unwrap().len(), 2, "{}", post.body);
        let image = "/api/blog/admin/images/former-1";
        assert_eq!(server.delete(Actor::Admin, image).await.status, 409);
        assert_eq!(server.delete(Actor::Admin, &format!("{image}?force=true")).await.status, 200);
        assert_eq!(storage.stored(), []);
        server.stop().await;
    }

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
