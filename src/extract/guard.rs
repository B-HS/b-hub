use std::marker::PhantomData;

use axum::{
    extract::{FromRequestParts, OptionalFromRequestParts},
    http::request::Parts,
};

use super::{Actor, bearer_token};
use crate::{
    AppState,
    access::{self, Action, Resource, Stands},
    auth::{SessionWithUser, User},
    error::{AppError, Result},
};

/// The signed-in user. Use `Option<CurrentUser>` where signing in is optional.
///
/// Middleware that has already resolved the user hands it on through the extensions of the request.
#[derive(Clone)]
pub struct CurrentUser(pub User);

/// The signed-in user together with the session that the request was made with.
pub struct CurrentSession(pub SessionWithUser);

/// Proof that the request was made by somebody who may do something, as in `Permitted<resource::Post, action::Write>`.
pub struct Permitted<R, A>(PhantomData<(R, A)>);

/// Proof that the request was made with an API token of somebody who may do something. Programs use this instead of [`Permitted`].
/// The cookies of the request do not count, nor do the tokens that an application gives to its own clients.
#[allow(dead_code, reason = "the applications that need this are not written yet")]
pub struct PermittedToken<R, A>(PhantomData<(R, A)>);

/// Marks requests from pages that may not see what a role adds to an answer. Whoever sent them only counts as a user.
#[derive(Clone, Copy)]
pub struct WithoutRole;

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
        let Some(SessionWithUser { mut user, .. }) = state.auth.session(&parts.headers).await? else {
            return Ok(None);
        };
        Actor::identify(&parts.extensions, &user);
        if parts.extensions.get::<WithoutRole>().is_some() {
            user.role = None;
        }
        Ok(Some(Self(user)))
    }
}

impl FromRequestParts<AppState> for CurrentSession {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let session = state.auth.session(&parts.headers).await?.ok_or(AppError::Unauthorized)?;
        Actor::identify(&parts.extensions, &session.user);
        Ok(Self(session))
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

impl<R: Stands<Resource>, A: Stands<Action>> FromRequestParts<AppState> for PermittedToken<R, A> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        const { assert!(R::FOR.has(A::FOR), "nobody can do this to the resource") };
        let token = bearer_token(&parts.headers).ok_or(AppError::Unauthorized)?;
        let user = state.api_tokens.authenticate(token).await?.ok_or(AppError::Unauthorized)?;
        Actor::identify(&parts.extensions, &user);
        if !access::allows(user.role.as_deref(), R::FOR, A::FOR) {
            return Err(AppError::Forbidden);
        }
        Ok(Self(PhantomData))
    }
}
