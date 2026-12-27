use axum::{
    extract::{FromRef, FromRequestParts, OptionalFromRequestParts},
    http::request::Parts,
    response::{IntoResponse, Response},
};

use crate::{
    AppState,
    access::{Action, Resource},
    error::AppError,
    extract::SiteVisitor,
    site::{Refusal, SiteApp},
    trip::{Trip, TripError, answer},
};

/// Somebody who is signed in. Use `Option<Visitor>` where that is optional.
///
/// Whoever is banned here counts as nobody, as if the session had ended. That is all it does, because the hub stays open to them.
pub struct Visitor {
    pub id: String,
    /// Whether they manage the application.
    pub is_admin: bool,
    has_profile: bool,
    has_agreed: bool,
}

/// A visitor who has agreed to the current terms, which is what it takes to store anything.
pub struct TripUser {
    pub id: String,
    pub is_admin: bool,
}

/// A user who manages the application.
pub struct TripAdmin {
    pub id: String,
}

/// Makes sure that a request comes from a page of the site itself. The usual requests may also come from its server, which names no origin.
pub struct FromOwnPage;

impl Visitor {
    fn into_user(self) -> Result<TripUser, TripError> {
        if !self.has_profile {
            return Err(TripError::profile_required());
        }
        if !self.has_agreed {
            return Err(TripError::consent_required());
        }
        Ok(TripUser {
            id: self.id,
            is_admin: self.is_admin,
        })
    }
}

impl OptionalFromRequestParts<AppState> for Visitor {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Option<Self>, Response> {
        let visitor = <SiteVisitor<Trip> as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        let Some(SiteVisitor(visitor, _)) = visitor else {
            return Ok(None);
        };
        let profile = Trip::from_ref(state).profile(&visitor.user.id).await;
        let profile = profile.map_err(|error| answer(error.into()))?;
        if profile.as_ref().is_some_and(|profile| profile.is_banned) {
            return Ok(None);
        }
        Ok(Some(Self {
            is_admin: visitor.can(Resource::Trip, Action::Write),
            id: visitor.user.id,
            has_profile: profile.is_some(),
            has_agreed: profile.is_some_and(|profile| profile.has_agreed),
        }))
    }
}

impl FromRequestParts<AppState> for Visitor {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        <Self as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| Trip::refuse(Refusal::SignedOut))
    }
}

impl FromRequestParts<AppState> for TripUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let visitor = <Visitor as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        visitor.into_user().map_err(IntoResponse::into_response)
    }
}

impl FromRequestParts<AppState> for TripAdmin {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let visitor = <Visitor as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        if !visitor.is_admin {
            return Err(answer(AppError::Forbidden));
        }
        // What administrators do is recorded under their profile.
        let user = visitor.into_user().map_err(IntoResponse::into_response)?;
        Ok(Self { id: user.id })
    }
}

impl FromRequestParts<AppState> for FromOwnPage {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let address = state.sites.at(Trip::SITE).ok_or_else(|| answer(AppError::ServiceNotConfigured))?;
        if address.is_origin_of(&parts.headers, false) {
            Ok(Self)
        } else {
            Err(Trip::refuse(Refusal::ForeignOrigin))
        }
    }
}
