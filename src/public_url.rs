use std::sync::Arc;

use url::Url;

/// The domains of the sites that use the hub.
const DOMAINS: [&str; 2] = ["gumyo.net", "hyns.dev"];

/// The address under which clients reach this server.
#[derive(Clone)]
pub struct PublicUrl(Arc<str>);

/// The address under which calendar applications reach this server. Devices keep it for years, so it may differ from the other.
#[derive(Clone)]
pub struct CaldavUrl(PublicUrl);

/// Whether an address belongs to one of the sites that use the hub.
pub fn is_own(url: &Url) -> bool {
    let is_below = |host: &str, domain: &str| host.strip_suffix(domain).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    url.host_str()
        .is_some_and(|host| DOMAINS.iter().any(|domain| is_below(host, domain)))
}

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
    fn knows_its_domains() {
        for (address, is_known) in [
            ("https://gumyo.net", true),
            ("http://a.b.hyns.dev:8080/x", true),
            ("https://evilgumyo.net", false),
            ("https://gumyo.net.evil.test", false),
            ("mailto:a@gumyo.net", false),
        ] {
            assert_eq!(is_own(&address.parse().unwrap()), is_known, "{address}");
        }
    }

    #[test]
    fn joins_addresses_and_paths() {
        let url: Url = "https://api.example.test/".parse().unwrap();
        assert_eq!(PublicUrl::new(&url).to("/a"), "https://api.example.test/a");
        assert_eq!(CaldavUrl::new(&url).calendar("t"), "https://api.example.test/caldav/t/");
    }
}
