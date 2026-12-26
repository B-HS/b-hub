use axum::{
    extract::{FromRef, FromRequestParts, OptionalFromRequestParts, Request, State},
    http::{
        HeaderMap, Method,
        header::{COOKIE, ORIGIN},
        request::Parts,
    },
    middleware::Next,
    response::Response,
};

use crate::{
    AppState,
    error::AppError,
    extract::CurrentSession,
    trip::{Result, Trip, TripError, answer},
};

/// Somebody who is signed in. Use `Option<Visitor>` where that is optional.
///
/// Whoever is banned here counts as nobody, as if the session had ended. That is all it does, because the hub stays open to them.
pub struct Visitor {
    pub id: String,
    has_profile: bool,
}

/// A visitor who has agreed to the terms, which is what it takes to store anything.
pub struct TripUser {
    pub id: String,
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

impl OptionalFromRequestParts<AppState> for Visitor {
    type Rejection = TripError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Option<Self>> {
        let CurrentSession(current) = match CurrentSession::from_request_parts(parts, state).await {
            Ok(current) => current,
            Err(AppError::Unauthorized) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        // Administrators who look at the site as somebody else must not do anything in their name.
        if current.session.impersonated_by.is_some() && !is_safe(&parts.method) {
            return Err(AppError::Forbidden.into());
        }
        let profile = Trip::from_ref(state).profile(&current.user.id).await?;
        if profile.is_some_and(|profile| profile.is_banned) {
            return Ok(None);
        }
        Ok(Some(Self {
            id: current.user.id,
            has_profile: profile.is_some(),
        }))
    }
}

impl FromRequestParts<AppState> for Visitor {
    type Rejection = TripError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        <Self as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| AppError::Unauthorized.into())
    }
}

impl FromRequestParts<AppState> for TripUser {
    type Rejection = TripError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let visitor = <Visitor as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        if visitor.has_profile {
            Ok(Self { id: visitor.id })
        } else {
            Err(TripError::profile_required())
        }
    }
}

/// Whether a page of another site makes a browser change something with the cookies of a visitor. The cookie of the hub is sent from every
/// site below its domain. Servers and programs do not say where a request comes from.
fn is_foreign(headers: &HeaderMap, own_origin: &str) -> bool {
    headers.contains_key(COOKIE) && headers.get(ORIGIN).is_some_and(|origin| origin.as_bytes() != own_origin.as_bytes())
}

pub async fn refuse_foreign_sites(State(trip): State<Trip>, request: Request, next: Next) -> Response {
    if !is_safe(request.method()) && is_foreign(request.headers(), trip.origin()) {
        return answer(AppError::Forbidden);
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_trusts_its_own_site_with_cookies() {
        let is_foreign = |pairs: &[(&'static str, &str)]| {
            let headers = pairs.iter().map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()));
            is_foreign(&headers.collect(), "https://trip.example.test")
        };
        assert!(!is_foreign(&[("cookie", "a=1"), ("origin", "https://trip.example.test")]));
        assert!(!is_foreign(&[("cookie", "a=1")]));
        assert!(!is_foreign(&[("origin", "https://evil.test")]));
        for origin in [
            "null",
            "",
            "https://evil.example.test",
            "http://trip.example.test",
            "https://trip.example.test:8443",
            "https://trip.example.test.evil.test",
        ] {
            assert!(is_foreign(&[("cookie", "a=1"), ("origin", origin)]), "{origin}");
        }
    }
}
