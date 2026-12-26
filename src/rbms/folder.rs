//! The folders in which players collect charts. Bundle S8 writes this.

use serde::Serialize;

use super::{
    Rbms,
    error::{RbmsError, Result},
};

/// A chart that somebody puts into a folder. What is empty is filled in from what the server knows about the chart.
#[derive(Clone, Debug, Default)]
pub struct NewFolderItem {
    pub md5: String,
    pub sha256: Option<String>,
    pub title: String,
    pub artist: String,
    pub note: String,
}

/// What has become of a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FolderChange {
    pub added: usize,
    pub removed: usize,
    /// Charts that were there already.
    pub skipped: usize,
    pub item_count: i32,
    /// In milliseconds. The game only reads a folder again when this has grown.
    pub updated_at: i64,
}

impl Rbms {
    /// Creates a folder and returns its id. Fails when the name is taken or the player has too many folders.
    #[allow(clippy::unused_async, reason = "bundle S8 reads the database here")]
    pub async fn create_folder(&self, _account_id: &str, _name: &str, _description: &str) -> Result<String> {
        Err(RbmsError::unwritten())
    }

    /// Adds charts at the end of a folder, unless they are in it already. All of them fit or none is added.
    #[allow(clippy::unused_async, reason = "bundle S8 reads the database here")]
    pub async fn add_to_folder(&self, _account_id: &str, _folder_id: &str, _items: Vec<NewFolderItem>) -> Result<FolderChange> {
        Err(RbmsError::unwritten())
    }
}
