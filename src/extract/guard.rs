use axum::{
    extract::{FromRequestParts, OptionalFromRequestParts},
    http::request::Parts,
};
use better_auth_port::User;

use crate::{
    AppState,
    error::{AppError, Result},
};

const ADMIN_ROLE: &str = "admin";

/// The signed-in user. Use `Option<CurrentUser>` where signing in is optional.
///
/// Middleware that has already resolved the user hands it on through the extensions of the request.
#[derive(Clone)]
pub struct CurrentUser(pub User);

/// Proof that the request was made by an administrator.
pub struct AdminUser;

impl CurrentUser {
    pub fn is_admin(&self) -> bool {
        self.0.role.as_deref() == Some(ADMIN_ROLE)
    }
}

impl OptionalFromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Option<Self>> {
        if let Some(user) = parts.extensions.get::<Self>() {
            return Ok(Some(user.clone()));
        }
        let session = state.auth.session(&parts.headers).await?;
        Ok(session.map(|session| Self(session.user)))
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        <Self as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state)
            .await?
            .ok_or(AppError::Unauthorized)
    }
}

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let user = <CurrentUser as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        if !user.is_admin() {
            return Err(AppError::Forbidden);
        }
        Ok(Self)
    }
}
