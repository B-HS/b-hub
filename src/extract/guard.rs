use std::marker::PhantomData;

use axum::{
    extract::{FromRequestParts, OptionalFromRequestParts},
    http::request::Parts,
};
use better_auth_port::User;

use crate::{
    AppState,
    access::{self, Action, Resource, Stands},
    error::{AppError, Result},
};

/// The signed-in user. Use `Option<CurrentUser>` where signing in is optional.
///
/// Middleware that has already resolved the user hands it on through the extensions of the request.
#[derive(Clone)]
pub struct CurrentUser(pub User);

/// Proof that the request was made by somebody who may do something, as in `Permitted<resource::Post, action::Write>`.
pub struct Permitted<R, A>(PhantomData<(R, A)>);

impl CurrentUser {
    pub fn can(&self, resource: Resource, action: Action) -> bool {
        access::allows(self.0.role.as_deref(), resource, action)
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

impl<R: Stands<Resource>, A: Stands<Action>> FromRequestParts<AppState> for Permitted<R, A> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        const { assert!(R::FOR.has(A::FOR), "nobody can do this to the resource") };
        let user = <CurrentUser as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        if !user.can(R::FOR, A::FOR) {
            return Err(AppError::Forbidden);
        }
        Ok(Self(PhantomData))
    }
}
