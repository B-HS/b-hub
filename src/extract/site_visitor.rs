use std::marker::PhantomData;

use axum::{
    extract::{FromRequestParts, OptionalFromRequestParts},
    http::{Method, request::Parts},
    response::Response,
};

use super::Actor;
use crate::{
    AppState,
    error::AppError,
    site::{AccountApp, Refusal, SiteApp},
    site_session::{SignedIn, Visitor},
};

/// Whoever is signed in with the hub at the site of an application, as in `SiteVisitor<Iidx>`. Those who signed in with the password of
/// an account are nobody here. Use `Option` where signing in is optional.
///
/// Requests that change something only count when they come from the site itself. That is checked first, also for those of nobody.
pub struct SiteVisitor<A>(pub Visitor, pub PhantomData<A>);

/// The account of whoever is signed in at the site of an application, with the hub or with a password. It is checked like
/// [`SiteVisitor`]. Somebody who has no account yet is nobody here.
pub struct SiteAccount<A: AccountApp> {
    pub account: A::Account,
    pub signed_in: SignedIn,
}

async fn find_signed_in<A: SiteApp>(parts: &Parts, state: &AppState) -> Result<Option<SignedIn>, Response> {
    let address = state.sites.at(A::SITE).ok_or_else(|| A::answer(AppError::ServiceNotConfigured))?;
    let is_writing = !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS);
    if is_writing && !address.is_origin_of(&parts.headers, A::ALLOWS_MISSING_ORIGIN) {
        return Err(A::refuse(Refusal::ForeignOrigin));
    }
    let found = state
        .site_sessions
        .look_up(address, &parts.headers, false)
        .await
        .map_err(A::answer)?;
    if let Some(SignedIn::Hub(visitor)) = &found.signed_in {
        Actor::identify(&parts.extensions, &visitor.user);
        if is_writing && visitor.is_impersonated {
            return Err(A::refuse(Refusal::Impersonating));
        }
    }
    Ok(found.signed_in)
}

impl<A: SiteApp> OptionalFromRequestParts<AppState> for SiteVisitor<A> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Option<Self>, Response> {
        let signed_in = find_signed_in::<A>(parts, state).await?;
        Ok(signed_in.and_then(SignedIn::into_visitor).map(|visitor| Self(visitor, PhantomData)))
    }
}

impl<A: SiteApp> FromRequestParts<AppState> for SiteVisitor<A> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        <Self as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| A::refuse(Refusal::SignedOut))
    }
}

impl<A: AccountApp> OptionalFromRequestParts<AppState> for SiteAccount<A> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Option<Self>, Response> {
        let Some(signed_in) = find_signed_in::<A>(parts, state).await? else {
            return Ok(None);
        };
        let account = A::from_ref(state).account_of(&signed_in).await.map_err(A::answer)?;
        Ok(account.map(|account| Self { account, signed_in }))
    }
}

impl<A: AccountApp> FromRequestParts<AppState> for SiteAccount<A> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        <Self as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| A::refuse(Refusal::SignedOut))
    }
}
