use axum::{
    extract::{FromRef, FromRequestParts},
    http::request::Parts,
};

use super::{Failure, Lazy, token};
use crate::{
    AppState,
    auth::ProviderId,
    error::AppError,
    extract::{Actor, bearer_token},
    time::Timestamp,
};

/// The user of the hub whom the token of an installed application stands for.
pub struct LazyUser {
    pub id: String,
    /// What the application knows the user by, which is their number at GitHub.
    pub github_id: String,
}

impl FromRequestParts<AppState> for LazyUser {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Failure> {
        let lazy = Lazy::from_ref(state);
        let secret = lazy.secret()?;
        let claims = bearer_token(&parts.headers).and_then(|token| token::verify(token, secret, Timestamp::now()));
        let Some(claims) = claims else {
            return Err(AppError::Unauthorized.into());
        };
        // Whether the user may still use the token is up to the hub.
        let user = state.auth.user_with_identity(ProviderId::Github, &claims.sub).await?;
        let user = user.ok_or(AppError::Unauthorized)?;
        Actor::identify(&parts.extensions, &user);
        Ok(Self {
            id: user.id,
            github_id: claims.sub,
        })
    }
}
