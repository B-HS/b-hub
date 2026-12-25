use chrono::TimeDelta;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use super::Trender;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// How far the clock of the collector may be off. A request that somebody copied works no longer than this.
const MAX_CLOCK_DIFFERENCE: TimeDelta = TimeDelta::minutes(5);
const DIGEST_BYTES: usize = 32;

/// The headers that show who sent a request, as they were received. A missing one is empty.
pub struct SignedHeaders<'a> {
    /// When the request was sent, in milliseconds since the epoch.
    pub timestamp: &'a str,
    pub content_hash: &'a str,
    /// Covers the other two, so that the body does not have to be read to check it.
    pub signature: &'a str,
}

/// The SHA-256 hash that the body of a signed request must have.
#[derive(Debug, PartialEq, Eq)]
pub struct ContentHash([u8; DIGEST_BYTES]);

/// Digests are always written in lowercase.
fn read_digest(text: &str) -> Option<[u8; DIGEST_BYTES]> {
    let mut digest = [0; DIGEST_BYTES];
    hex::decode_to_slice(text, &mut digest).ok()?;
    (hex::encode(digest) == text).then_some(digest)
}

impl SignedHeaders<'_> {
    fn verify(&self, secret: &str, now: Timestamp) -> Option<ContentHash> {
        let sent_at = Timestamp::from_millis(self.timestamp.parse().ok()?)?;
        if (now - sent_at).abs() > MAX_CLOCK_DIFFERENCE {
            return None;
        }
        let content_hash = read_digest(self.content_hash)?;
        let signature = read_digest(self.signature)?;
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("keys of any length are valid");
        mac.update(format!("{}.{}", self.timestamp, self.content_hash).as_bytes());
        mac.verify_slice(&signature).ok()?;
        Some(ContentHash(content_hash))
    }
}

impl ContentHash {
    pub fn check(&self, body: &[u8]) -> Result<()> {
        if Sha256::digest(body).as_slice() == self.0 {
            Ok(())
        } else {
            Err(AppError::TrenderSignatureInvalid)
        }
    }
}

impl Trender {
    /// Checks that a request comes from the collector. The body still has to match the returned hash.
    pub fn verify_sender(&self, headers: &SignedHeaders, now: Timestamp) -> Result<ContentHash> {
        let secret = self.webhook_secret.as_deref().ok_or(AppError::ServiceNotConfigured)?;
        headers.verify(secret, now).ok_or(AppError::TrenderSignatureInvalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "test-secret";
    const BODY: &[u8] = br#"{"providerId":"openai","items":[]}"#;
    /// Calculated with OpenSSL, as the collector would.
    const HEADERS: SignedHeaders = SignedHeaders {
        timestamp: "1798156800000",
        content_hash: "80bc87190a1a600d3c1cd0d909e2a074162cfcd901d6881a4fee9deb003a1887",
        signature: "323c986e56c91ca8dd43d71d1426a178b109ff63d342dc8c466a4d7cf23edb40",
    };

    fn sent_at() -> Timestamp {
        Timestamp::from_millis(1_798_156_800_000).unwrap()
    }

    #[test]
    fn accepts_the_signature_of_the_collector() {
        let hash = HEADERS.verify(SECRET, sent_at()).unwrap();
        assert!(hash.check(BODY).is_ok());
        for body in [b"".as_slice(), br#"{"providerId":"openai","items":[ ]}"#, &BODY[1..]] {
            assert!(matches!(hash.check(body), Err(AppError::TrenderSignatureInvalid)));
        }
    }

    #[test]
    fn rejects_everything_that_was_not_signed() {
        let other_hash = hex::encode(Sha256::digest("other"));
        let uppercase_hash = HEADERS.content_hash.to_uppercase();
        let uppercase_signature = HEADERS.signature.to_uppercase();
        for headers in [
            SignedHeaders { timestamp: "", ..HEADERS },
            SignedHeaders {
                timestamp: "1798156800001",
                ..HEADERS
            },
            SignedHeaders {
                timestamp: "01798156800000",
                ..HEADERS
            },
            SignedHeaders {
                timestamp: "1798156800000.0",
                ..HEADERS
            },
            SignedHeaders {
                timestamp: "1798156800",
                ..HEADERS
            },
            SignedHeaders {
                timestamp: "9223372036854775807",
                ..HEADERS
            },
            SignedHeaders {
                timestamp: "2026-12-25T00:00:00Z",
                ..HEADERS
            },
            SignedHeaders {
                content_hash: "",
                ..HEADERS
            },
            SignedHeaders {
                content_hash: &other_hash,
                ..HEADERS
            },
            SignedHeaders {
                content_hash: &uppercase_hash,
                ..HEADERS
            },
            SignedHeaders { signature: "", ..HEADERS },
            SignedHeaders {
                signature: HEADERS.content_hash,
                ..HEADERS
            },
            SignedHeaders {
                signature: &HEADERS.signature[..62],
                ..HEADERS
            },
            SignedHeaders {
                signature: &uppercase_signature,
                ..HEADERS
            },
        ] {
            let SignedHeaders {
                timestamp,
                content_hash,
                signature,
            } = headers;
            assert_eq!(headers.verify(SECRET, sent_at()), None, "{timestamp} {content_hash} {signature}");
        }
        for secret in ["", "test-secreT", "test-secret "] {
            assert_eq!(HEADERS.verify(secret, sent_at()), None, "{secret}");
        }
    }

    #[test]
    fn allows_the_clocks_to_differ_by_five_minutes() {
        for (difference, is_accepted) in [
            (TimeDelta::seconds(299), true),
            (TimeDelta::seconds(300), true),
            (TimeDelta::milliseconds(300_001), false),
            (TimeDelta::seconds(301), false),
            (TimeDelta::hours(9), false),
        ] {
            for now in [sent_at() + difference, sent_at() - difference] {
                assert_eq!(HEADERS.verify(SECRET, now).is_some(), is_accepted, "{now}");
            }
        }
    }
}
