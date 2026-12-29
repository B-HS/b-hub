//! Signing in to an application. Providers refuse to sign anybody in inside of one, so the user does that in a browser, and the browser
//! gives the application a code that it exchanges for a session of its own.

use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    Auth, AuthError,
    error::Refusal,
    random,
    router::{DONE, parse, set_cookies},
    session::SessionWithUser,
};
use crate::time::Timestamp;

/// Just enough for the browser to open the application.
const LIFETIME: TimeDelta = TimeDelta::seconds(60);
const CODE_LENGTH: usize = 43;
/// How long a SHA-256 digest is in the alphabet of addresses.
const CHALLENGE_LENGTH: usize = 43;
const INVALID_CODE: Refusal = Refusal::new(StatusCode::BAD_REQUEST, "INVALID_CODE", "The code is wrong, used or too old");
const IMPERSONATING: Refusal = Refusal::new(
    StatusCode::FORBIDDEN,
    "CANNOT_SIGN_IN_AS_SOMEBODY_ELSE",
    "Applications only get sessions of your own",
);

pub fn router() -> Router<Auth> {
    Router::new()
        .route("/app/start", post(start))
        .route("/app/exchange", post(exchange))
}

#[derive(Deserialize)]
struct Start {
    /// The digest of the secret that only the application knows.
    challenge: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Code {
    code: String,
    expires_at: Timestamp,
}

#[derive(Deserialize)]
struct Exchange {
    code: String,
    verifier: String,
}

/// Who gets a session for a code, as long as the session is still there in which they asked for it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Grant {
    user_id: String,
    session_id: String,
    challenge: String,
}

fn digest(text: &str) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(text))
}

/// The database only knows the digest of a code, like a password.
fn identifier(code: &str) -> String {
    format!("app:{}", digest(code))
}

impl Auth {
    async fn create_code(&self, current: SessionWithUser, challenge: String) -> Result<Code, AuthError> {
        // It would last much longer than what administrators get to look at the site as somebody else.
        if current.session.impersonated_by.is_some() {
            return Err(IMPERSONATING.into());
        }
        if challenge.len() != CHALLENGE_LENGTH || BASE64_URL_SAFE_NO_PAD.decode(&challenge).is_err() {
            return Err(AuthError::InvalidInput(
                "The challenge must be a SHA-256 digest in base64url".to_owned(),
            ));
        }
        let code = random::url_safe(CODE_LENGTH);
        let expires_at = Timestamp::now() + LIFETIME;
        let grant = Grant {
            user_id: current.user.id,
            session_id: current.session.id,
            challenge,
        };
        sqlx::query!(
            "INSERT INTO verification (id, identifier, value, expires_at) VALUES (?, ?, ?, ?)",
            random::id(),
            identifier(&code),
            serde_json::to_string(&grant).expect("a grant consists of plain values"),
            expires_at
        )
        .execute(&self.pool)
        .await?;
        Ok(Code { code, expires_at })
    }

    /// Returns the token of a new session. A code counts once, even if the application does not know the secret.
    async fn exchange_app_code(&self, headers: &HeaderMap, exchange: &Exchange) -> Result<String, AuthError> {
        let identifier = identifier(&exchange.code);
        let found = sqlx::query!("SELECT id, value, expires_at FROM verification WHERE identifier = ?", identifier)
            .fetch_optional(&self.pool)
            .await?;
        let found = found.ok_or(INVALID_CODE)?;
        let deleted = sqlx::query!("DELETE FROM verification WHERE id = ?", found.id)
            .execute(&self.pool)
            .await?;
        let grant: Grant = serde_json::from_str(&found.value).map_err(|_| INVALID_CODE)?;
        if deleted.rows_affected() == 0 || found.expires_at < Timestamp::now() || grant.challenge != digest(&exchange.verifier) {
            return Err(INVALID_CODE.into());
        }
        // Whoever was banned or has signed out everywhere in the meantime does not come back this way.
        if self.session_of(&grant.user_id, &grant.session_id).await?.is_none() {
            return Err(INVALID_CODE.into());
        }
        self.create_session(&grant.user_id, headers).await
    }
}

async fn start(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Code>, AuthError> {
    let current = auth.require_session(&headers).await?;
    let Start { challenge } = parse(&body)?;
    auth.create_code(current, challenge).await.map(Json)
}

async fn exchange(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Response, AuthError> {
    let token = auth.exchange_app_code(&headers, &parse(&body)?).await?;
    Ok((set_cookies([auth.session_cookie(&token)]), DONE).into_response())
}
