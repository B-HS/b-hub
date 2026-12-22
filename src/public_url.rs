use std::sync::Arc;

use url::Url;

/// The address under which clients reach this server.
#[derive(Clone)]
pub struct PublicUrl(Arc<str>);

impl PublicUrl {
    pub fn new(url: &Url) -> Self {
        Self(url.as_str().trim_end_matches('/').into())
    }

    pub fn to(&self, path: &str) -> String {
        format!("{}{path}", self.0)
    }
}
