use axum::http::{
    HeaderMap,
    header::{COOKIE, ORIGIN, REFERER},
};
use url::Url;

use crate::{AuthConfig, AuthError};

impl AuthConfig {
    /// Protects requests that carry cookies from being made by foreign sites.
    pub(crate) fn check_origin(&self, headers: &HeaderMap) -> Result<(), AuthError> {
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

    /// Makes sure that users are only ever sent to trusted sites. `field` names the parameter in the error.
    pub(crate) fn check_redirect(&self, target: Option<&str>, field: &'static str) -> Result<(), AuthError> {
        match target {
            Some(target) if !is_local_path(target) && !self.is_trusted_url(target) => Err(AuthError::InvalidRedirect(field)),
            _ => Ok(()),
        }
    }

    fn is_trusted_url(&self, url: &str) -> bool {
        let Ok(url) = Url::parse(url) else {
            return false;
        };
        if !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        let is_subdomain = |domain: &String| {
            url.host_str()
                .and_then(|host| host.strip_suffix(domain.as_str()))
                .is_some_and(|subdomain| subdomain.ends_with('.'))
        };
        url.origin() == self.base_url.origin()
            || self.trusted_origins.iter().any(|trusted| trusted.origin() == url.origin())
            || self.trusted_domains.iter().any(is_subdomain)
    }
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
    use crate::config::tests::config;

    #[test]
    fn trusts_only_configured_sites() {
        for url in [
            "https://api.example.test/x",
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
        let headers = |pairs: &[(&'static str, &str)]| -> HeaderMap {
            pairs
                .iter()
                .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
                .collect()
        };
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
