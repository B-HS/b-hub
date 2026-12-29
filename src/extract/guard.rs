use std::{marker::PhantomData, sync::Arc};

use axum::{
    extract::{FromRequestParts, OptionalFromRequestParts},
    http::request::Parts,
};

use super::Actor;
use crate::{
    AppState,
    access::{self, Action, Permission, Reach, Resource, Stands},
    api_token::Program,
    auth::{SessionWithUser, User},
    error::{AppError, Result},
};

/// Whoever a request is from: the signed-in user, or a program with a token of theirs. Use `Option<Requester>` where that is optional.
/// Only this one knows what somebody may do, because programs may do less than their users.
///
/// Middleware that has already resolved it hands it on through the extensions of the request.
#[derive(Clone)]
pub struct Requester {
    pub user: User,
    /// What the token permits. Users who are signed in may do everything that their roles permit.
    granted: Option<Arc<[Permission]>>,
    /// What the user has called the token.
    program: Option<Arc<str>>,
}

/// The user of the [`Requester`], for what everybody may do with their own things.
#[derive(Clone)]
pub struct CurrentUser(pub User);

/// The signed-in user together with the session that the request was made with.
pub struct CurrentSession(pub SessionWithUser);

/// Proof that the request was made by somebody who may do something, as in `Permitted<resource::Post, action::Write>`.
pub struct Permitted<R, A>(PhantomData<(R, A)>);

/// Marks requests from pages that may not see what a role adds to an answer. Whoever sent them only counts as a user.
#[derive(Clone, Copy)]
pub struct WithoutRole;

impl From<Program> for Requester {
    fn from(program: Program) -> Self {
        Self {
            user: program.user,
            granted: Some(program.permissions.into()),
            program: program.name.map(Into::into),
        }
    }
}

impl Requester {
    /// Whether the roles of the user permit something, and the token as well if a program asks.
    pub fn can(&self, resource: Resource, action: Action) -> bool {
        let is_asked_for = |permission: &Permission| {
            *permission
                == Permission {
                    reach: Reach::All,
                    resource,
                    action,
                }
        };
        access::allows(self.user.role.as_deref(), resource, action)
            && self.granted.as_ref().is_none_or(|granted| granted.iter().any(is_asked_for))
    }

    /// Whether this is a program with a token.
    pub fn is_program(&self) -> bool {
        self.granted.is_some()
    }

    /// The name of the token, if this is a program. It is empty when the user has not given it one.
    pub fn program(&self) -> Option<&str> {
        self.granted.as_ref().map(|_| self.program.as_deref().unwrap_or_default())
    }

    /// Refuses a program whose token lacks a permission, or whose user has lost the role for it.
    pub fn require(&self, permission: Permission) -> Result<()> {
        if self.granted.as_ref().is_some_and(|granted| !granted.contains(&permission)) {
            Err(AppError::ApiTokenPermissionMissing(permission))
        } else if permission.is_within(self.user.role.as_deref()) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }
}

impl OptionalFromRequestParts<AppState> for Requester {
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
        Ok(Some(Self {
            user,
            granted: None,
            program: None,
        }))
    }
}

impl FromRequestParts<AppState> for Requester {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        <Self as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state)
            .await?
            .ok_or(AppError::Unauthorized)
    }
}

impl OptionalFromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Option<Self>> {
        let requester = <Requester as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        Ok(requester.map(|requester| Self(requester.user)))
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
        let requester = <Requester as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        Ok(Self(requester.user))
    }
}

impl<R: Stands<Resource>, A: Stands<Action>> FromRequestParts<AppState> for Permitted<R, A> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        const { assert!(R::FOR.has(A::FOR), "nobody can do this to the resource") };
        let requester = <Requester as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        if !requester.can(R::FOR, A::FOR) {
            return Err(AppError::Forbidden);
        }
        Ok(Self(PhantomData))
    }
}
