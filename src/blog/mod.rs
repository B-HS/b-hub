mod edit;
mod post;
mod site;
mod text;
mod upload_token;

use sqlx::MySqlPool;

use crate::{background::Background, storage::Storage};

pub use edit::{
    ContentRevision, DeletedPost, DiscardedDraft, NewPost, PostChanges, Publication, SavedDraft, StoredDraft, UnpublishedPost, WrittenPost,
};
pub use post::{Audience, FeedPost, PostCounts, PostDetail, PostEditor, PostFilter, PostItem, PostOverview};
pub use site::{SiteLinkReplacement, SiteLinks, SiteSettings, SiteSettingsReplacement, SiteTool};
pub use upload_token::{UploadToken, UploadTokens, image_key};

/// Stores posts and the settings of the blog around them.
#[derive(Clone)]
pub struct Blog {
    database: MySqlPool,
    background: Background,
    storage: Storage,
}

impl Blog {
    pub fn new(database: MySqlPool, background: Background, storage: Storage) -> Self {
        Self {
            database,
            background,
            storage,
        }
    }
}
