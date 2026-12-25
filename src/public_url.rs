use std::sync::Arc;

use url::Url;

/// The address under which clients reach this server.
#[derive(Clone)]
pub struct PublicUrl(Arc<str>);

/// The address under which calendar applications reach this server. Devices keep it for years, so it may differ from the other.
#[derive(Clone)]
pub struct CaldavUrl(PublicUrl);

impl PublicUrl {
    pub fn new(url: &Url) -> Self {
        Self(url.as_str().trim_end_matches('/').into())
    }

    pub fn to(&self, path: &str) -> String {
        format!("{}{path}", self.0)
    }
}

impl CaldavUrl {
    pub fn new(url: &Url) -> Self {
        Self(PublicUrl::new(url))
    }

    /// The address of the calendar that a token opens.
    pub fn calendar(&self, token: &str) -> String {
        self.0.to(&format!("/caldav/{token}/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_addresses_and_paths() {
        let url: Url = "https://api.example.test/".parse().unwrap();
        assert_eq!(PublicUrl::new(&url).to("/a"), "https://api.example.test/a");
        assert_eq!(CaldavUrl::new(&url).calendar("t"), "https://api.example.test/caldav/t/");
    }
}
