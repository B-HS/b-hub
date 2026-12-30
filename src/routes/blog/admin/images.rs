use std::collections::HashMap;

use axum::{
    Router,
    extract::State,
    routing::{delete, get},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlPool};

use super::super::images::{DeletedImage, Image, ImageKeys, ImageRow, delete_image, posts_with_images};
use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::{Id, Permitted, ValidQuery},
    listing::{Listing, MAX_LIMIT, Paging, default_limit, first_page},
    response::{Page, Success},
    storage::Storage,
};

const IS_IN_MESSAGE: &str = "EXISTS (SELECT 1 FROM message_images WHERE message_images.imageId = image_assets.id)";
const IS_IN_NO_MESSAGE: &str = "NOT EXISTS (SELECT 1 FROM message_images WHERE message_images.imageId = image_assets.id)";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/images", get(images))
        .route("/images/{id}", delete(remove_image))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Usage {
    #[default]
    All,
    Post,
    Message,
    Unused,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct ImageFilter {
    q: Option<String>,
    #[serde(default)]
    usage: Usage,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct Removal {
    /// Deletes the image even if something shows it.
    #[serde(default)]
    force: bool,
}

#[derive(FromRow)]
struct StoredImage {
    #[sqlx(flatten)]
    image: ImageRow,
    bucket: String,
    uploaded_by: Option<String>,
    uploader_email: Option<String>,
    message_count: i64,
}

#[derive(Serialize)]
struct Uploader {
    id: String,
    email: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PostUse {
    post_id: i32,
    title: String,
    /// Only the changes that are not published yet show the image.
    is_draft: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Uses {
    posts: Vec<PostUse>,
    /// Includes deleted messages, because they can be restored.
    message_count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ImageItem {
    #[serde(flatten)]
    image: Image,
    bucket: String,
    uploaded_by: Option<Uploader>,
    used_by: Uses,
}

/// Finds the keys of all images that a post shows.
async fn keys_in_posts(database: &MySqlPool) -> sqlx::Result<Vec<String>> {
    let mut connection = database.acquire().await?;
    let keys = sqlx::query_as!(ImageKeys, "SELECT r2_key, former_key FROM image_assets")
        .fetch_all(&mut *connection)
        .await?;
    let uses = posts_with_images(&mut connection, &keys).await?;
    Ok(uses.into_iter().map(|found| found.r2_key).collect())
}

async fn images(
    _: Permitted<resource::Image, action::Read>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    ValidQuery(filter): ValidQuery<ImageFilter>,
) -> Result<Page<ImageItem>> {
    let listing = Listing {
        columns: "image_assets.id, image_assets.r2_key, image_assets.former_key, image_assets.bucket, image_assets.mime_type, image_assets.size_bytes, \
                  image_assets.width, image_assets.height, image_assets.uploaded_by, user.email AS uploader_email, \
                  image_assets.created_at, \
                  (SELECT COUNT(*) FROM message_images WHERE message_images.imageId = image_assets.id) AS message_count",
        from: "image_assets LEFT JOIN user ON user.id = image_assets.uploaded_by",
        order: "image_assets.created_at DESC, image_assets.id DESC",
    };
    // The database cannot escape keys as addresses do, so the images in posts are found before the page is.
    let in_posts = match filter.usage {
        Usage::All | Usage::Message => None,
        Usage::Post => Some((keys_in_posts(&database).await?, true)),
        Usage::Unused => Some((keys_in_posts(&database).await?, false)),
    };
    let page = listing.page::<StoredImage>(&database, Paging::new(filter.page, filter.limit), |conditions| {
        conditions.contains(&["image_assets.r2_key", "image_assets.former_key"], filter.q.as_deref());
        if let Some((keys, is_in_post)) = &in_posts {
            conditions.among("image_assets.r2_key", keys, *is_in_post);
        }
        conditions.when(filter.usage == Usage::Message, IS_IN_MESSAGE);
        conditions.when(filter.usage == Usage::Unused, IS_IN_NO_MESSAGE);
    });
    let page = page.await?;

    let mut posts = HashMap::<String, Vec<PostUse>>::new();
    let keys: Vec<_> = page.items.iter().map(|item| item.image.keys()).collect();
    for found in posts_with_images(&mut *database.acquire().await?, &keys).await? {
        posts.entry(found.r2_key).or_default().push(PostUse {
            post_id: found.post_id,
            title: found.title,
            is_draft: found.is_draft,
        });
    }
    let items = page.items.into_iter().map(|item| ImageItem {
        used_by: Uses {
            posts: posts.remove(&item.image.r2_key).unwrap_or_default(),
            message_count: item.message_count,
        },
        image: item.image.describe(&storage),
        bucket: item.bucket,
        uploaded_by: item.uploaded_by.map(|id| Uploader {
            id,
            email: item.uploader_email,
        }),
    });
    Ok(Page {
        items: items.collect(),
        page: page.page,
        limit: page.limit,
        total: page.total,
    })
}

async fn remove_image(
    _: Permitted<resource::Image, action::Delete>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    Id(id): Id<String>,
    ValidQuery(Removal { force }): ValidQuery<Removal>,
) -> Result<Success<DeletedImage>> {
    delete_image(&database, &storage, &id, force).await?;
    Ok(Success(DeletedImage { id }))
}
