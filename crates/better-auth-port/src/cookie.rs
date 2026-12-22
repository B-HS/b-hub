use base64::{Engine, prelude::BASE64_STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use http::{HeaderMap, header::COOKIE};
use percent_encoding::percent_decode_str;
use sha2::Sha256;

use crate::AuthConfig;

const COOKIE_PREFIX: &str = "better-auth";
const SECURE_PREFIX: &str = "__Secure-";

impl AuthConfig {
    fn cookie_name(&self, name: &str) -> String {
        let secure_prefix = if self.use_secure_cookies { SECURE_PREFIX } else { "" };
        format!("{secure_prefix}{COOKIE_PREFIX}.{name}")
    }

    /// Returns the value of a signed cookie when its signature is valid.
    pub(crate) fn signed_cookie(&self, headers: &HeaderMap, name: &str) -> Option<String> {
        let cookie = find_cookie(headers, &self.cookie_name(name))?;
        let (value, signature) = cookie.rsplit_once('.')?;
        let signature = BASE64_STANDARD.decode(signature).ok()?;
        let mac = Hmac::<Sha256>::new_from_slice(self.secret.as_bytes()).ok()?;
        mac.chain_update(value).verify_slice(&signature).ok()?;
        Some(value.to_owned())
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

    const SIGNED_BY_BETTER_AUTH: &str = "token-1.z6Q6o7%2B3LOuJwFYbE2adCa92l8eK4cPKIBGm1lF3fqU%3D";

    fn config() -> AuthConfig {
        AuthConfig {
            secret: "test-secret".to_owned(),
            use_secure_cookies: true,
        }
    }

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
    fn rejects_tampered_or_unsigned_values() {
        let tampered = SIGNED_BY_BETTER_AUTH.replace("token-1", "token-2");
        for value in [tampered.as_str(), "token-1", "token-1.", "token-1.not-base64", ""] {
            let cookie = format!("__Secure-better-auth.session_token={value}");
            assert_eq!(config().signed_cookie(&headers(&cookie), "session_token"), None, "{value}");
        }
    }

    #[test]
    fn ignores_the_insecure_name_when_secure_cookies_are_used() {
        let cookie = format!("better-auth.session_token={SIGNED_BY_BETTER_AUTH}");
        assert_eq!(config().signed_cookie(&headers(&cookie), "session_token"), None);
    }
}
