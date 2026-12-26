//! The addresses and answers that applications rely on which are installed already and not updated by themselves.

use axum::{
    Router,
    extract::{Query, Request, State},
    http::HeaderMap,
    response::Response,
    routing::get,
};
use serde::Serialize;

use crate::{
    AppState,
    auth::{Departure, ProviderId, Return, redirect},
    error::{AppError, Result},
    extract::read_body,
    jobs::Job,
    lazy::{Catalog, Failure, Lazy, LazyUser, Profile, Replacement, SignInFailure, address_of_app, answer},
    response::Success,
    site::{Site, SiteAddress},
};

/// Whether every address is there. Until then the application cannot be switched on, because clients take a missing one for an answer.
pub const IS_COMPLETE: bool = true;

/// Work that is started at certain times.
pub const JOBS: [Job; 0] = [];

/// Remembered instead of a page by browsers whose user has been sent to GitHub although the hub knew them.
const SECOND_ATTEMPT: &str = "/auth/github";

pub fn router(_state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/health", get(show_health))
        .route("/catalog", get(show_catalog))
        .route("/profile", get(show_profile).put(replace_profile))
        .route("/auth/github", get(start_sign_in))
        .route("/auth/github/callback", get(finish_sign_in))
        .fallback(async || answer(AppError::NotFound))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

async fn show_health() -> Success<Health> {
    Success(Health { status: "ok" })
}

async fn show_catalog() -> Success<Catalog> {
    Success(Catalog::read())
}

async fn show_profile(State(lazy): State<Lazy>, user: LazyUser) -> Result<Success<Profile>, Failure> {
    Ok(Success(lazy.profile(&user).await?))
}

async fn replace_profile(State(lazy): State<Lazy>, user: LazyUser, request: Request) -> Result<Success<Profile>, Failure> {
    let new = Replacement::read(read_body(request, &()).await?).await?;
    Ok(Success(lazy.replace_profile(&user, &new).await?))
}

fn address(state: &AppState) -> Result<&SiteAddress> {
    state.sites.at(Site::Lazy).ok_or(AppError::ServiceNotConfigured)
}

fn departure() -> Departure {
    Departure {
        provider: Some(ProviderId::Github.as_str().to_owned()),
        ..Departure::default()
    }
}

/// Sends the window that an application opened to the hub.
async fn start_sign_in(State(state): State<AppState>, State(lazy): State<Lazy>, headers: HeaderMap) -> Result<Response, Failure> {
    lazy.secret()?;
    let (url, cookie) = state.auth.depart(address(&state)?, &departure(), &headers);
    Ok(redirect(url.as_str(), cookie))
}

/// Leads the window back to the application, whatever happened. An answer of any other kind would stay in the window.
async fn finish_sign_in(
    State(state): State<AppState>,
    State(lazy): State<Lazy>,
    Query(parameters): Query<Vec<(String, String)>>,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let address = address(&state)?;
    let find = |name: &str| {
        let found = parameters.iter().find(|(candidate, _)| candidate == name);
        found.map(|(_, value)| value.clone()).filter(|value| !value.is_empty())
    };
    let visitor = Return {
        code: find("code"),
        state: find("state"),
        error: find("error"),
    };
    let outcome = receive(&state, &lazy, address, &visitor, &headers).await;
    let outcome = outcome.unwrap_or_else(|error| {
        Err(if matches!(error, AppError::ServiceNotConfigured) {
            SignInFailure::ServiceNotConfigured
        } else {
            tracing::error!(error = &error as &dyn std::error::Error, "signing in failed");
            SignInFailure::InternalError
        })
    });
    Ok(match outcome {
        Ok(response) => response,
        Err(failure) => redirect(&failure.address(), [address.forget_pending()]),
    })
}

async fn receive(
    state: &AppState,
    lazy: &Lazy,
    address: &SiteAddress,
    visitor: &Return,
    headers: &HeaderMap,
) -> Result<Result<Response, SignInFailure>> {
    if visitor.code.is_none() && visitor.error.is_none() {
        return Ok(Err(SignInFailure::OauthCodeMissing));
    }
    let arrived = match state.auth.arrive(address, visitor, headers).await? {
        Ok(arrived) => arrived,
        Err(failure) => return Ok(Err(SignInFailure::of_hub(&failure.code))),
    };
    let user = arrived.current.user;
    let Some(github_id) = state.auth.identity_at(ProviderId::Github, &user.id).await? else {
        if arrived.next == SECOND_ATTEMPT {
            return Ok(Err(SignInFailure::OauthProfileFailed));
        }
        // Whoever is signed in with Google only may have an account at GitHub too.
        let again = Departure {
            next: Some(SECOND_ATTEMPT.to_owned()),
            fresh: Some("1".to_owned()),
            ..departure()
        };
        // This browser began here and came back from the hub. Its headers name that as another site, which may not begin anything.
        let (url, cookie) = state.auth.depart(address, &again, &HeaderMap::new());
        return Ok(Ok(redirect(url.as_str(), cookie)));
    };
    let token = lazy.sign_token(github_id, &user.name)?;
    Ok(Ok(redirect(&address_of_app(&token, &user.name), [address.forget_pending()])))
}

#[cfg(test)]
mod tests;
