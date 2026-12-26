use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::Sha256;

use crate::time::Timestamp;

/// Installed applications cannot renew a token.
const LIFETIME: TimeDelta = TimeDelta::days(30);
const HEADER: &str = r#"{"alg":"HS256","typ":"JWT"}"#;
const ALGORITHM: &str = "HS256";
const MILLIS_PER_SECOND: i64 = 1000;

#[derive(Deserialize)]
struct Header {
    alg: String,
}

/// Whom a token stands for. The names and their order are those of the former server.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    /// The number of the user at GitHub.
    pub sub: String,
    pub login: String,
    exp: i64,
}

impl Claims {
    pub fn new(sub: String, login: String, now: Timestamp) -> Self {
        Self {
            sub,
            login,
            exp: seconds(now + LIFETIME),
        }
    }
}

pub fn sign(claims: &Claims, secret: &str) -> String {
    let claims = serde_json::to_vec(claims).expect("claims consist of plain values");
    let content = format!(
        "{}.{}",
        BASE64_URL_SAFE_NO_PAD.encode(HEADER),
        BASE64_URL_SAFE_NO_PAD.encode(claims)
    );
    let signature = BASE64_URL_SAFE_NO_PAD.encode(mac(&content, secret).finalize().into_bytes());
    format!("{content}.{signature}")
}

pub fn verify(token: &str, secret: &str, now: Timestamp) -> Option<Claims> {
    let (content, signature) = token.rsplit_once('.')?;
    let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?;
    mac(content, secret).verify_slice(&signature).ok()?;
    let (header, claims) = content.split_once('.')?;
    read::<Header>(header).filter(|header| header.alg == ALGORITHM)?;
    read::<Claims>(claims).filter(|claims| claims.exp > seconds(now))
}

fn seconds(instant: Timestamp) -> i64 {
    instant.millis().div_euclid(MILLIS_PER_SECOND)
}

fn read<T: DeserializeOwned>(part: &str) -> Option<T> {
    serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(part).ok()?).ok()
}

fn mac(content: &str, secret: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::new_from_slice(secret.as_bytes()).expect("keys of any length are valid");
    mac.update(content.as_bytes());
    mac
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    const SECRET: &str = "golden-secret";

    #[test]
    fn signs_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/lazy/signed-token.json")) {
            let claims: Claims = serde_json::from_value(input).unwrap();
            assert_eq!(output, sign(&claims, SECRET));
        }
    }

    #[test]
    fn accepts_the_same_tokens_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/lazy/verified-token.json")) {
            let found = verify(input.as_str().unwrap(), SECRET, Timestamp::now());
            let found = found.map(|claims| (claims.sub, claims.login));
            let expected = output.as_object().map(|user| {
                let text = |name: &str| user[name].as_str().unwrap().to_owned();
                (text("sub"), text("login"))
            });
            assert_eq!(found, expected, "{input}");
        }
    }

    #[test]
    fn tokens_work_for_thirty_days() {
        let now = Timestamp::from_millis(1_767_225_600_999).unwrap();
        let claims = Claims::new("1".to_owned(), "octo".to_owned(), now);
        assert_eq!(claims.exp, 1_767_225_600 + 30 * 24 * 60 * 60);
        let token = sign(&claims, SECRET);
        let last = Timestamp::from_millis(claims.exp * MILLIS_PER_SECOND - 1).unwrap();
        assert_eq!(verify(&token, SECRET, last), Some(claims));
        assert_eq!(verify(&token, SECRET, last + TimeDelta::milliseconds(1)), None);
        assert_eq!(verify(&token, "another", now), None);
    }
}
