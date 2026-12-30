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
use serde::{Deserialize, Serialize};

use super::{
    Auth, AuthError,
    error::Refusal,
    one_time::{CHALLENGE_LENGTH, CodeKind, challenge},
    random,
    router::{DONE, parse, set_cookies},
    session::SessionWithUser,
};
use crate::time::Timestamp;

const CODE_LENGTH: usize = 43;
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
        let grant = Grant {
            user_id: current.user.id,
            session_id: current.session.id,
            challenge,
        };
        let expires_at = self.store_code(CodeKind::App, &code, &grant).await?;
        Ok(Code { code, expires_at })
    }

    /// Returns the token of a new session. A code counts once, even if the application does not know the secret.
    async fn exchange_app_code(&self, headers: &HeaderMap, exchange: &Exchange) -> Result<String, AuthError> {
        let grant: Grant = self.use_up_code(CodeKind::App, &exchange.code).await?.ok_or(INVALID_CODE)?;
        if grant.challenge != challenge(&exchange.verifier) {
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
