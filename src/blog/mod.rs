mod cover;
mod edit;
mod facets;
mod post;
mod site;
mod text;
mod tool;
mod upload_token;

use std::time::Duration;

use axum::body::Bytes;
use moka::{future::Cache, sync};
use sqlx::MySqlPool;

use crate::{background::Background, storage::Storage};
use cover::Cover;

pub use edit::{
    BasedOn, DeletedPost, DiscardedDraft, EditedContent, NewPost, PostChanges, PostContent, PostFlag, Publication, StoredDraft,
    UnpublishedPost, WrittenPost,
};
pub use facets::PostFacets;
pub use post::{
    Audience, FeedPost, FoundPost, PostCounts, PostDetail, PostEditor, PostFilter, PostItem, PostOverview, PostStatus, format_revision,
};
pub use site::{EditableSettings, SiteLinkReplacement, SiteLinks, SiteProfileReplacement, SiteSettings, SiteTool, trimmed};
pub use tool::{Direction, ToolContent, ToolRow};
pub use upload_token::{ExpectedImages, UploadToken, UploadTokens, image_key};

const MAX_COVERS: u64 = 20;
const COVER_LIFETIME: Duration = Duration::from_hours(1);
const MAX_VISITS: u64 = 100_000;
/// Visitors who come back to a post within this time are not counted again.
const VISIT_LIFETIME: Duration = Duration::from_mins(30);

/// Stores posts and the settings of the blog around them.
#[derive(Clone)]
pub struct Blog {
    database: MySqlPool,
    background: Background,
    storage: Storage,
    covers: Cache<Cover, Bytes>,
    /// Who has just been to which post.
    visits: sync::Cache<(i32, String), ()>,
}

impl Blog {
    pub fn new(database: MySqlPool, background: Background, storage: Storage) -> Self {
        Self {
            database,
            background,
            storage,
            covers: Cache::builder().max_capacity(MAX_COVERS).time_to_live(COVER_LIFETIME).build(),
            visits: sync::Cache::builder().max_capacity(MAX_VISITS).time_to_live(VISIT_LIFETIME).build(),
        }
    }
}
