use axum::http::{
    HeaderMap,
    header::{COOKIE, ORIGIN, REFERER},
};
use url::Url;

use super::{Auth, AuthConfig, AuthError};

/// Sites below a trusted domain whose pages do not use the hub. Their own servers do that for them.
const SEPARATE_SITES: [&str; 2] = ["luck.gumyo.net", "trip.gumyo.net"];

impl AuthConfig {
    /// Protects requests that carry cookies from being made by foreign sites.
    pub fn check_origin(&self, headers: &HeaderMap) -> Result<(), AuthError> {
        if !headers.contains_key(COOKIE) {
            return Ok(());
        }
        let origin = headers
            .get(ORIGIN)
            .or_else(|| headers.get(REFERER))
            .and_then(|origin| origin.to_str().ok());
        match origin {
            None | Some("" | "null") => Err(AuthError::MissingOrigin),
            Some(origin) if self.is_trusted_url(origin) => Ok(()),
            Some(_) => Err(AuthError::InvalidOrigin),
        }
    }

    /// Lets only the pages for managing the hub manage users. Reading is protected as well, because the answers are personal.
    /// Servers do not send an origin.
    pub fn check_manager(&self, headers: &HeaderMap) -> Result<(), AuthError> {
        match headers.get(ORIGIN) {
            Some(origin) if headers.contains_key(COOKIE) && !origin.to_str().is_ok_and(|origin| self.may_manage(origin, &[])) => {
                Err(AuthError::InvalidOrigin)
            }
            _ => Ok(()),
        }
    }

    /// Whether the pages of an origin may manage the hub. `sites` names those next to the console that manage a part of it.
    ///
    /// Without a shared domain, as while developing, such a site is one of the additional origins, which never manage the rest.
    /// Everywhere else the users of those only get at what is their own.
    fn may_manage(&self, origin: &str, sites: &[&str]) -> bool {
        let Ok(url) = Url::parse(origin) else {
            return false;
        };
        if self.console.contains(&url) {
            return true;
        }
        let Some(domain) = self.cookie_domain.as_deref() else {
            return url.origin() == self.base_url.origin() || (!sites.is_empty() && self.is_additional_origin(&url));
        };
        let domain = domain.trim_start_matches('.');
        let is_managing = |host: &str| {
            let site = host.strip_suffix(domain).and_then(|rest| rest.strip_suffix('.'));
            host == domain || site.is_some_and(|site| sites.contains(&site))
        };
        url.scheme() == "https" && url.port().is_none() && url.host_str().is_some_and(is_managing)
    }

    /// Makes sure that users are only ever sent to trusted sites. `field` names the parameter in the error.
    pub fn check_redirect(&self, target: Option<&str>, field: &'static str) -> Result<(), AuthError> {
        match target {
            Some(target) if !is_local_path(target) && !self.is_trusted_url(target) => Err(AuthError::InvalidRedirect(field)),
            _ => Ok(()),
        }
    }

    fn is_additional_origin(&self, url: &Url) -> bool {
        self.trusted_origins.iter().any(|trusted| trusted.origin() == url.origin())
    }

    fn is_trusted_url(&self, url: &str) -> bool {
        let Ok(url) = Url::parse(url) else {
            return false;
        };
        if !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        let is_within = |domain: &String| url.host_str().is_some_and(|host| is_at_or_below(host, domain));
        url.origin() == self.base_url.origin()
            || self.console.contains(&url)
            || self.is_additional_origin(&url)
            || (!is_separate_site(&url) && self.trusted_domains.iter().any(is_within))
    }
}

impl Auth {
    /// Whether the pages of an origin may send requests with the cookies of a user.
    pub fn trusts(&self, origin: &str) -> bool {
        self.config.is_trusted_url(origin)
    }

    /// Whether the pages of an origin may manage the hub, including those of the sites that manage a part of it.
    pub fn may_manage(&self, origin: &str, sites: &[&str]) -> bool {
        self.config.may_manage(origin, sites)
    }
}

/// Whether an address belongs to one of the sites whose pages do not use the hub.
pub fn is_separate_site(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|host| SEPARATE_SITES.iter().any(|site| is_at_or_below(host, site)))
}

fn is_at_or_below(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|subdomain| subdomain.is_empty() || subdomain.ends_with('.'))
}

/// Accepts paths on this server. Browsers read `//host` and `/\host` as other servers.
fn is_local_path(target: &str) -> bool {
    let Some(rest) = target.strip_prefix('/') else {
        return false;
    };
    let is_plain = |character: char| character.is_ascii_alphanumeric() || "_-.+/@?=&%".contains(character);
    let lowercase = rest.to_ascii_lowercase();
    rest.chars().all(is_plain) && !["/", "%2f", "%5c"].iter().any(|prefix| lowercase.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{auth::config::tests::config, console::Console};

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
            .collect()
    }

    #[test]
    fn lets_only_the_console_manage_users() {
        let check = |origin: &str| config().check_manager(&headers(&[("cookie", "a=1"), ("origin", origin)]));
        assert!(check("https://example.test").is_ok());
        for origin in [
            "https://blog.example.test",
            "https://api.example.test",
            "http://example.test",
            "https://example.test:8443",
            "https://evilexample.test",
            "https://example.test.evil.test",
            "http://localhost:3000",
            "null",
            "",
        ] {
            assert!(matches!(check(origin), Err(AuthError::InvalidOrigin)), "{origin}");
        }
        assert!(config().check_manager(&headers(&[("cookie", "a=1")])).is_ok());
        assert!(config().check_manager(&headers(&[("origin", "https://evil.test")])).is_ok());
    }

    #[test]
    fn lets_named_sites_manage_a_part() {
        assert!(config().may_manage("https://blog.example.test", &["blog"]));
        for origin in ["https://mail.example.test", "https://a.blog.example.test", "https://blog.evil.test"] {
            assert!(!config().may_manage(origin, &["blog"]), "{origin}");
        }
    }

    #[test]
    fn lets_additional_origins_manage_what_sites_manage_without_a_shared_domain() {
        let mut config = config();
        config.cookie_domain = None;
        assert!(config.may_manage("http://localhost:3000", &["blog"]));
        assert!(!config.may_manage("http://localhost:3000", &[]));
        for origin in ["http://localhost:4000", "https://localhost:3000", "http://localhost"] {
            assert!(!config.may_manage(origin, &["blog"]), "{origin}");
        }
    }

    #[test]
    fn lets_additional_origins_manage_nothing_next_to_a_shared_domain() {
        let mut config = config();
        config.trusted_origins.push("https://mail.example.test".parse().unwrap());
        for origin in ["http://localhost:3000", "https://mail.example.test"] {
            assert!(config.is_trusted_url(origin), "{origin}");
            for sites in [&["blog"][..], &[]] {
                assert!(!config.may_manage(origin, sites), "{origin} {sites:?}");
            }
        }
    }

    #[test]
    fn finds_the_console_where_it_is_configured() {
        let mut config = config();
        config.console = Console::new(Some("http://localhost:3400".parse().unwrap()));
        assert!(config.may_manage("http://localhost:3400", &[]));
        assert!(config.is_trusted_url("http://localhost:3400/manage"));
        assert!(!config.may_manage("http://localhost:3000", &[]));
        config.cookie_domain = None;
        assert!(config.may_manage("https://api.example.test", &[]));
        assert!(!config.may_manage("https://example.test", &[]));
    }

    #[test]
    fn trusts_only_configured_sites() {
        for url in [
            "https://api.example.test/x",
            "https://example.test",
            "https://blog.example.test/done?a=1",
            "http://localhost:3000/",
        ] {
            assert!(config().is_trusted_url(url), "{url}");
        }
        for url in [
            "https://evil.test",
            "https://evilexample.test",
            "https://example.test.evil.test",
            "https://blog.example.test@evil.test",
            "javascript:alert(1)//.example.test",
            "http://localhost:4000",
        ] {
            assert!(!config().is_trusted_url(url), "{url}");
        }
    }

    #[test]
    fn leaves_out_the_separate_sites() {
        let mut config = config();
        config.trusted_domains.push("gumyo.net".to_owned());
        for url in ["https://gumyo.net", "https://blog.gumyo.net/a", "https://roundtrip.gumyo.net"] {
            assert!(config.is_trusted_url(url), "{url}");
        }
        for url in [
            "https://trip.gumyo.net/a",
            "https://luck.gumyo.net",
            "http://a.trip.gumyo.net:8080",
            "https://TRIP.gumyo.net",
        ] {
            assert!(!config.is_trusted_url(url), "{url}");
        }
    }

    #[test]
    fn accepts_only_paths_on_this_server() {
        for path in ["/", "/admin", "/admin/login?next=%2Fadmin&x=1"] {
            assert!(is_local_path(path), "{path}");
        }
        for path in [
            "",
            "admin",
            "//evil.test",
            "/\\evil.test",
            "/%2Fevil.test",
            "/%5cevil.test",
            "/a\nb",
        ] {
            assert!(!is_local_path(path), "{path}");
        }
    }

    #[test]
    fn requires_a_trusted_origin_only_with_cookies() {
        assert!(config().check_origin(&headers(&[("origin", "https://evil.test")])).is_ok());
        assert!(
            config()
                .check_origin(&headers(&[("cookie", "a=1"), ("origin", "https://blog.example.test")]))
                .is_ok()
        );
        assert!(
            config()
                .check_origin(&headers(&[("cookie", "a=1"), ("referer", "https://blog.example.test/x")]))
                .is_ok()
        );
        assert!(matches!(
            config().check_origin(&headers(&[("cookie", "a=1"), ("origin", "https://evil.test")])),
            Err(AuthError::InvalidOrigin)
        ));
        assert!(matches!(
            config().check_origin(&headers(&[("cookie", "a=1")])),
            Err(AuthError::MissingOrigin)
        ));
        assert!(matches!(
            config().check_origin(&headers(&[("cookie", "a=1"), ("origin", "null")])),
            Err(AuthError::MissingOrigin)
        ));
    }
}
