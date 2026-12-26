use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, header::COOKIE};
use base64::{Engine, prelude::BASE64_STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::{percent_decode_str, utf8_percent_encode};
use sha2::Sha256;

use super::{Auth, AuthConfig, session::SESSION_COOKIE};
use crate::uri::COMPONENT;

const COOKIE_PREFIX: &str = "better-auth";
const SECURE_PREFIX: &str = "__Secure-";
const HOST_PREFIX: &str = "__Host-";

/// A cookie that belongs to one host alone.
pub struct HostCookie {
    name: &'static str,
    /// Browsers only accept the prefix over HTTPS.
    is_secure: bool,
}

impl HostCookie {
    pub const fn new(name: &'static str, is_secure: bool) -> Self {
        Self { name, is_secure }
    }

    pub fn read(&self, headers: &HeaderMap) -> Option<String> {
        find_cookie(headers, &self.full_name())
    }

    /// Creates a `Set-Cookie` value.
    pub fn set(&self, value: &str, lifetime: Duration) -> HeaderValue {
        let (name, value) = (self.full_name(), utf8_percent_encode(value, COMPONENT));
        let secure = if self.is_secure { "; Secure" } else { "" };
        format!(
            "{name}={value}; Max-Age={}; Path=/; HttpOnly{secure}; SameSite=Lax",
            lifetime.as_secs()
        )
        .parse()
        .expect("cookies consist of visible characters")
    }

    /// Creates a `Set-Cookie` value that makes browsers forget the cookie.
    pub fn expire(&self) -> HeaderValue {
        self.set("", Duration::ZERO)
    }

    fn full_name(&self) -> String {
        let prefix = if self.is_secure { HOST_PREFIX } else { "" };
        format!("{prefix}{}", self.name)
    }
}

impl AuthConfig {
    /// Returns the value of a signed cookie when its signature is valid.
    pub fn signed_cookie(&self, headers: &HeaderMap, name: &str) -> Option<String> {
        self.verified(&find_cookie(headers, &self.cookie_name(name))?)
    }

    /// Returns the value of a signed cookie that belongs to this host alone.
    pub fn signed_host_cookie(&self, headers: &HeaderMap, name: &'static str) -> Option<String> {
        self.verified(&self.host_cookie(name).read(headers)?)
    }

    /// Creates a `Set-Cookie` value for a cookie that stays on this host.
    pub fn signed_host_cookie_header(&self, name: &'static str, value: &str, lifetime: Duration) -> HeaderValue {
        self.host_cookie(name).set(&self.signed(value), lifetime)
    }

    pub fn host_cookie(&self, name: &'static str) -> HostCookie {
        HostCookie::new(name, self.uses_https())
    }

    fn verified(&self, signed: &str) -> Option<String> {
        let (value, signature) = signed.rsplit_once('.')?;
        let signature = BASE64_STANDARD.decode(signature).ok()?;
        self.mac(value).verify_slice(&signature).ok()?;
        Some(value.to_owned())
    }

    fn signed(&self, value: &str) -> String {
        let signature = BASE64_STANDARD.encode(self.mac(value).finalize().into_bytes());
        format!("{value}.{signature}")
    }

    /// Creates a `Set-Cookie` value. Without a lifetime the cookie ends with the browser session.
    pub fn signed_cookie_header(&self, name: &str, value: &str, lifetime: Option<Duration>) -> HeaderValue {
        self.cookie_header(name, &utf8_percent_encode(&self.signed(value), COMPONENT).to_string(), lifetime)
    }

    /// Creates a `Set-Cookie` value that makes browsers forget the cookie.
    pub fn expired_cookie_header(&self, name: &str) -> HeaderValue {
        self.cookie_header(name, "", Some(Duration::ZERO))
    }

    fn cookie_name(&self, name: &str) -> String {
        let secure_prefix = if self.uses_https() { SECURE_PREFIX } else { "" };
        format!("{secure_prefix}{COOKIE_PREFIX}.{name}")
    }

    fn cookie_header(&self, name: &str, value: &str, lifetime: Option<Duration>) -> HeaderValue {
        let name = self.cookie_name(name);
        let max_age = lifetime.map_or(String::new(), |lifetime| format!("; Max-Age={}", lifetime.as_secs()));
        let domain = self
            .cookie_domain
            .as_ref()
            .map_or(String::new(), |domain| format!("; Domain={domain}"));
        let secure = if self.uses_https() { "; Secure" } else { "" };
        format!("{name}={value}{max_age}{domain}; Path=/; HttpOnly{secure}; SameSite=Lax")
            .parse()
            .expect("cookies consist of visible characters")
    }

    fn mac(&self, value: &str) -> Hmac<Sha256> {
        Hmac::<Sha256>::new_from_slice(self.secret.as_bytes())
            .expect("keys may have any length")
            .chain_update(value)
    }
}

impl Auth {
    /// Whether a request claims to be from somebody who is signed in, without looking up the session.
    pub fn has_session_cookie(&self, headers: &HeaderMap) -> bool {
        self.config.signed_cookie(headers, SESSION_COOKIE).is_some()
    }
}

fn find_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let value = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| (key.trim() == name).then_some(value))?;
    let decoded = percent_decode_str(value.trim().trim_matches('"')).decode_utf8().ok()?;
    Some(decoded.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::config::tests::config;

    const SIGNED_BY_BETTER_AUTH: &str = "token-1.z6Q6o7%2B3LOuJwFYbE2adCa92l8eK4cPKIBGm1lF3fqU%3D";

    fn headers(cookie: &str) -> HeaderMap {
        HeaderMap::from_iter([(COOKIE, cookie.parse().unwrap())])
    }

    #[test]
    fn reads_a_cookie_signed_by_better_auth() {
        let cookie = format!("theme=dark; __Secure-better-auth.session_token={SIGNED_BY_BETTER_AUTH}; other=1");
        assert_eq!(
            config().signed_cookie(&headers(&cookie), "session_token").as_deref(),
            Some("token-1")
        );
    }

    #[test]
    fn writes_the_cookie_better_auth_would_write() {
        let header = config().signed_cookie_header("session_token", "token-1", Some(Duration::from_secs(60)));
        assert_eq!(
            header.to_str().unwrap(),
            format!(
                "__Secure-better-auth.session_token={SIGNED_BY_BETTER_AUTH}; Max-Age=60; Domain=.example.test; Path=/; HttpOnly; Secure; SameSite=Lax"
            )
        );
    }

    #[test]
    fn rejects_tampered_or_unsigned_values() {
        let tampered = SIGNED_BY_BETTER_AUTH.replace("token-1", "token-2");
        for value in [tampered.as_str(), "token-1", "token-1.", "token-1.not-base64", ""] {
            let cookie = format!("__Secure-better-auth.session_token={value}");
            assert_eq!(config().signed_cookie(&headers(&cookie), "session_token"), None, "{value}");
        }
    }

    #[test]
    fn keeps_cookies_of_the_host_apart_from_shared_ones() {
        let config = config();
        let header = config.signed_host_cookie_header("hub.session", "token-1", Duration::from_secs(60));
        let header = header.to_str().unwrap();
        assert_eq!(
            header,
            format!("__Host-hub.session={SIGNED_BY_BETTER_AUTH}; Max-Age=60; Path=/; HttpOnly; Secure; SameSite=Lax")
        );
        let read = |cookie: &str| config.signed_host_cookie(&headers(cookie), "hub.session");
        assert_eq!(read(header.split(';').next().unwrap()).as_deref(), Some("token-1"));
        for cookie in [
            format!("__Secure-better-auth.session_token={SIGNED_BY_BETTER_AUTH}"),
            format!("hub.session={SIGNED_BY_BETTER_AUTH}"),
            "__Host-hub.session=token-1".to_owned(),
        ] {
            assert_eq!(read(&cookie), None, "{cookie}");
        }
    }

    #[test]
    fn uses_plain_names_without_https() {
        let mut config = config();
        config.base_url = "http://localhost:9999".parse().unwrap();
        let cookie = format!("better-auth.session_token={SIGNED_BY_BETTER_AUTH}");
        assert_eq!(config.signed_cookie(&headers(&cookie), "session_token").as_deref(), Some("token-1"));
        assert!(!config.expired_cookie_header("session_token").to_str().unwrap().contains("Secure"));
    }
}
