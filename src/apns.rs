//! Messages for applications that are closed, as the push service of Apple takes them. Unlike browsers, applications get them unencrypted,
//! so Apple can read what is in them.

use std::time::Duration;

use garde::Validate;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    apple::Signer,
    config::AppleKey,
    extract::Reason,
    outbound::{Outbound, describe},
    time::Timestamp,
    web_push::Delivered,
};

/// The applications to which the hub may write.
const TOPICS: [&str; 1] = ["net.gumyo.memo"];
const HOST: &str = "https://api.push.apple.com";
/// For applications that came from Xcode.
const SANDBOX_HOST: &str = "https://api.sandbox.push.apple.com";
/// Apple says that nobody should count on a certain length.
const MAX_TOKEN_CHARS: usize = 512;
pub const MAX_MESSAGE_BYTES: usize = 4096;
const TIMEOUT: Duration = Duration::from_secs(15);

/// Where Apple brings what the hub has to tell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Address {
    /// In hexadecimal.
    #[garde(length(bytes, min = 1, max = MAX_TOKEN_CHARS), custom(is_hexadecimal))]
    pub token: String,
    #[garde(custom(is_known))]
    topic: String,
    #[serde(default)]
    is_sandbox: bool,
}

/// How something comes to the device.
#[derive(Clone, Copy, Debug)]
pub enum Manner<'a> {
    /// The user sees it. Of several with the same name, only the last one stays.
    Alert { name: &'a str, lifetime: Duration },
    /// Only the application hears of it, and only if the device is there now. Apple keeps one message for an application that is away, and
    /// that has to be one that the user wants to see.
    Silent,
}

pub struct Sender(Signer);

#[derive(Deserialize)]
struct Refusal {
    reason: String,
}

fn is_hexadecimal(token: &str, (): &()) -> garde::Result {
    if token.bytes().all(|letter| letter.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

fn is_known(topic: &str, (): &()) -> garde::Result {
    if TOPICS.contains(&topic) {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

impl Sender {
    pub fn new(key: AppleKey) -> Option<Self> {
        let signer = Signer::new(key, None);
        if signer.is_none() {
            tracing::error!("APPLE_PRIVATE_KEY is no key, so applications hear of nothing");
        }
        signer.map(Self)
    }

    pub async fn send(&self, outbound: &Outbound, to: &Address, message: &Value, manner: Manner<'_>) -> Delivered {
        let host = if to.is_sandbox { SANDBOX_HOST } else { HOST };
        let now = Timestamp::now();
        let request = outbound
            .request_guarded(Method::POST, format!("{host}/3/device/{}", to.token))
            .timeout(TIMEOUT)
            .bearer_auth(self.0.token(now))
            .header("apns-topic", &to.topic)
            .json(message);
        let request = match manner {
            Manner::Alert { name, lifetime } => request
                .header("apns-push-type", "alert")
                .header("apns-priority", 10)
                .header("apns-expiration", now.millis() / 1000 + lifetime.as_secs().cast_signed())
                .header("apns-collapse-id", name),
            Manner::Silent => request
                .header("apns-push-type", "background")
                .header("apns-priority", 5)
                .header("apns-expiration", 0),
        };
        let answer = match request.send().await {
            Ok(answer) => answer,
            Err(error) => return Delivered::No(describe(error)),
        };
        let status = answer.status();
        if status.is_success() {
            return Delivered::Yes;
        }
        let refusal = answer.json().await.map(|Refusal { reason }| reason);
        match (status, refusal.as_deref()) {
            (StatusCode::GONE, _) | (_, Ok("BadDeviceToken" | "DeviceTokenNotForTopic")) => Delivered::Gone,
            (_, Ok(reason)) => Delivered::No(format!("{status}: {reason}")),
            (_, Err(_)) => Delivered::No(status.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{
        Json, Router,
        http::{HeaderMap, Uri},
        routing::post,
    };
    use serde_json::json;
    use tokio::net::TcpListener;

    use super::*;
    use crate::apple::new_apple_key;

    fn address(token: &str, is_sandbox: bool) -> Address {
        serde_json::from_value(json!({ "token": token, "topic": "net.gumyo.memo", "isSandbox": is_sandbox })).unwrap()
    }

    #[test]
    fn knows_its_applications() {
        assert!(address(&"0aF".repeat(20), false).validate().is_ok());
        for (token, topic) in [
            ("", "net.gumyo.memo"),
            ("../../x", "net.gumyo.memo"),
            (&*"a".repeat(513), "net.gumyo.memo"),
            ("aa", "net.example.other"),
        ] {
            let address: Address = serde_json::from_value(json!({ "token": token, "topic": topic })).unwrap();
            assert!(address.validate().is_err(), "{token} {topic}");
        }
    }

    #[tokio::test]
    async fn writes_as_apple_wants_it() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let kept = heard.clone();
        let respond = async move |uri: Uri, headers: HeaderMap, Json(message): Json<Value>| {
            kept.lock().unwrap().push((uri.path().to_owned(), headers, message));
            let reason = |reason: &str| Json(json!({ "reason": reason }));
            match uri.path().rsplit('/').next().unwrap() {
                "01" => (StatusCode::BAD_REQUEST, reason("BadDeviceToken")),
                "02" => (StatusCode::BAD_REQUEST, reason("DeviceTokenNotForTopic")),
                "03" => (StatusCode::GONE, reason("Unregistered")),
                "04" => (StatusCode::TOO_MANY_REQUESTS, reason("TooManyRequests")),
                "05" => (StatusCode::BAD_GATEWAY, Json(json!(null))),
                _ => (StatusCode::OK, Json(json!(null))),
            }
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let outbound = Outbound::new(Some(format!("http://{}", listener.local_addr().unwrap()).parse().unwrap()));
        tokio::spawn(axum::serve(listener, Router::new().fallback(post(respond))).into_future());
        let sender = Sender::new(new_apple_key()).unwrap();
        let message = json!({ "aps": {} });
        let alert = Manner::Alert {
            name: "one",
            lifetime: Duration::from_hours(24),
        };

        assert_eq!(sender.send(&outbound, &address("aa", false), &message, alert).await, Delivered::Yes);
        let silent = sender.send(&outbound, &address("ab", true), &message, Manner::Silent).await;
        assert_eq!(silent, Delivered::Yes);
        for (token, outcome) in [
            ("01", Delivered::Gone),
            ("02", Delivered::Gone),
            ("03", Delivered::Gone),
            ("04", Delivered::No("429 Too Many Requests: TooManyRequests".to_owned())),
            ("05", Delivered::No("502 Bad Gateway".to_owned())),
        ] {
            assert_eq!(
                sender.send(&outbound, &address(token, false), &message, alert).await,
                outcome,
                "{token}"
            );
        }

        let heard = heard.lock().unwrap();
        let headers = |index: usize| {
            let names = ["apns-topic", "apns-push-type", "apns-priority", "apns-collapse-id"];
            names.map(|name| heard[index].1.get(name).map_or_default(|value| value.to_str().unwrap().to_owned()))
        };
        assert_eq!((&*heard[0].0, &heard[0].2), ("/api.push.apple.com/3/device/aa", &message));
        assert_eq!(headers(0), ["net.gumyo.memo", "alert", "10", "one"]);
        assert!(heard[0].1["authorization"].to_str().unwrap().starts_with("Bearer ey"));
        let until: i64 = heard[0].1["apns-expiration"].to_str().unwrap().parse().unwrap();
        assert!((until - Timestamp::now().millis() / 1000 - 24 * 60 * 60).abs() < 60);
        assert_eq!(heard[1].0, "/api.sandbox.push.apple.com/3/device/ab");
        assert_eq!(headers(1), ["net.gumyo.memo", "background", "5", ""]);
        assert_eq!(heard[1].1["apns-expiration"], "0");
    }
}
