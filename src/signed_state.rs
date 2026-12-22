use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::Sha256;
use url::Url;

use crate::time::Timestamp;

const LIFETIME: TimeDelta = TimeDelta::minutes(10);
/// Sites that users may be sent back to after they connected an account.
const REDIRECT_DOMAINS: [&str; 2] = ["gumyo.net", "hyns.dev"];

/// Data that a provider hands back unchanged when it sends the user back.
#[derive(Serialize, Deserialize)]
struct Payload<T> {
    #[serde(flatten)]
    data: T,
    exp: i64,
}

/// Signs data, so that nobody but this server can have written it.
pub fn sign<T: Serialize>(data: T, secret: &str) -> String {
    let payload = Payload {
        data,
        exp: (Timestamp::now() + LIFETIME).millis(),
    };
    let json = serde_json::to_vec(&payload).expect("states contain nothing that cannot be written as JSON");
    let payload = BASE64_URL_SAFE_NO_PAD.encode(json);
    let signature = BASE64_URL_SAFE_NO_PAD.encode(mac(&payload, secret).finalize().into_bytes());
    format!("{payload}.{signature}")
}

/// Reads data that this server signed a few minutes ago at most.
pub fn verify<T: DeserializeOwned>(state: &str, secret: &str) -> Option<T> {
    let (payload, signature) = state.split_once('.')?;
    let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?;
    mac(payload, secret).verify_slice(&signature).ok()?;
    let payload: Payload<T> = read(payload)?;
    (Timestamp::now().millis() <= payload.exp).then_some(payload.data)
}

/// Reads data without checking who wrote it. Only use it for values that are harmless when forged.
pub fn peek<T: DeserializeOwned>(state: &str) -> Option<T> {
    read(state.split('.').next()?)
}

fn read<T: DeserializeOwned>(payload: &str) -> Option<T> {
    serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}

fn mac(payload: &str, secret: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::new_from_slice(secret.as_bytes()).expect("keys of any length are valid");
    mac.update(payload.as_bytes());
    mac
}

/// Whether users may be sent to an address that came from a request.
/// Paths must not contain control characters, because browsers ignore them and might read the rest as another host.
pub fn is_allowed_redirect(address: &str) -> bool {
    if let Some(path) = address.strip_prefix('/') {
        return !path.starts_with(['/', '\\']) && !path.contains(|char: char| char.is_ascii_control());
    }
    let Ok(url) = Url::parse(address) else {
        return false;
    };
    let is_own = |host: &str| {
        REDIRECT_DOMAINS
            .iter()
            .any(|domain| host == *domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.')))
    };
    matches!(url.scheme(), "https" | "http") && url.host_str().is_some_and(is_own)
}

/// Adds a parameter to an address.
pub fn with_parameter(address: &str, name: &str, value: &str) -> String {
    let separator = if address.contains('?') { '&' } else { '?' };
    let value = percent_encoding::utf8_percent_encode(value, crate::uri::COMPONENT);
    format!("{address}{separator}{name}={value}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct State {
        user_id: String,
    }

    #[test]
    fn accepts_only_what_it_signed() {
        let state = || State {
            user_id: "사용자".to_owned(),
        };
        let signed = sign(state(), "secret");
        assert_eq!(verify(&signed, "secret"), Some(state()));
        assert_eq!(verify::<State>(&signed, "other"), None);
        assert_eq!(verify::<State>(&signed[1..], "secret"), None);
        assert_eq!(verify::<State>("", "secret"), None);
        assert_eq!(peek(&signed), Some(state()));
    }

    #[test]
    fn refuses_expired_states() {
        let payload = BASE64_URL_SAFE_NO_PAD.encode(r#"{"userId":"a","exp":1}"#);
        let signature = BASE64_URL_SAFE_NO_PAD.encode(mac(&payload, "secret").finalize().into_bytes());
        assert_eq!(verify::<State>(&format!("{payload}.{signature}"), "secret"), None);
    }

    #[test]
    fn sends_users_only_to_own_sites() {
        assert!(is_allowed_redirect("https://hub.gumyo.net/a?b=c"));
        assert!(is_allowed_redirect("https://hyns.dev"));
        assert!(is_allowed_redirect("/manage/spotify?tab=1"));
        for address in [
            "//evil.test",
            "/\\evil.test",
            "/\t/evil.test",
            "https://gumyo.net.evil.test",
            "https://evilgumyo.net",
            "javascript:alert(1)",
            "",
        ] {
            assert!(!is_allowed_redirect(address), "{address}");
        }
    }

    #[test]
    fn appends_parameters() {
        assert_eq!(with_parameter("https://a.test", "error", "a b"), "https://a.test?error=a%20b");
        assert_eq!(with_parameter("https://a.test?x=1", "y", "2"), "https://a.test?x=1&y=2");
    }
}
