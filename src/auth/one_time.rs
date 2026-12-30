//! Codes that count once, for whoever gets a session from the hub without its cookie. They last just long enough for a browser to open
//! an application or a page.

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use super::{Auth, AuthError, random};
use crate::{time::Timestamp, token};

const LIFETIME: TimeDelta = TimeDelta::seconds(60);
/// How long a SHA-256 digest is in the alphabet of addresses.
pub const CHALLENGE_LENGTH: usize = 43;

/// What a code is for. One of another kind counts for nothing.
#[derive(Clone, Copy)]
pub enum CodeKind {
    App,
    Site,
}

impl CodeKind {
    /// The database only knows the digest of a code, like a password.
    fn identifier(self, code: &str) -> String {
        let kind = match self {
            Self::App => "app",
            Self::Site => "sso",
        };
        format!("{kind}:{}", token::hash(code))
    }
}

/// What somebody shows who asks for a code, to prove later with the secret that they were it.
pub fn challenge(secret: &str) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(secret))
}

impl Auth {
    /// Keeps what a code stands for, and returns until when it counts.
    pub(super) async fn store_code<T: Serialize>(&self, kind: CodeKind, code: &str, value: &T) -> Result<Timestamp, AuthError> {
        let expires_at = Timestamp::now() + LIFETIME;
        sqlx::query!(
            "INSERT INTO verification (id, identifier, value, expires_at) VALUES (?, ?, ?, ?)",
            random::id(),
            kind.identifier(code),
            serde_json::to_string(value).expect("codes stand for plain values"),
            expires_at
        )
        .execute(&self.pool)
        .await?;
        Ok(expires_at)
    }

    /// Makes sure that nobody else can use a code. Of several requests with the same code only one gets what it stands for.
    pub(super) async fn use_up_code<T: DeserializeOwned>(&self, kind: CodeKind, code: &str) -> Result<Option<T>, AuthError> {
        let found = sqlx::query!(
            "SELECT id, value, expires_at FROM verification WHERE identifier = ?",
            kind.identifier(code)
        )
        .fetch_optional(&self.pool)
        .await?;
        let Some(found) = found else { return Ok(None) };
        let deleted = sqlx::query!("DELETE FROM verification WHERE id = ?", found.id)
            .execute(&self.pool)
            .await?;
        let counts = deleted.rows_affected() == 1 && found.expires_at > Timestamp::now();
        Ok(serde_json::from_str(&found.value).ok().filter(|_| counts))
    }
}
