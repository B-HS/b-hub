use serde::Serialize;

use super::{Iidx, board::ListedPost, error::Result, profile::ListedProfile};

/// How many posts and profiles search engines hear about.
const MAX_ENTRIES: u32 = 2000;

/// What the site tells search engines about, besides its own pages.
#[derive(Debug, Serialize)]
pub struct Sitemap {
    posts: Vec<ListedPost>,
    profiles: Vec<ListedProfile>,
}

impl Iidx {
    pub async fn sitemap(&self) -> Result<Sitemap> {
        Ok(Sitemap {
            posts: self.listed_posts(MAX_ENTRIES).await?,
            profiles: self.listed_profiles(MAX_ENTRIES).await?,
        })
    }
}
