//! What every site needs to sign its visitors in with the hub. An application adds these handlers to its own routes.
//!
//! | Path | Handler |
//! | --- | --- |
//! | `GET /auth/start` | [`start`] |
//! | `GET /auth/callback` | [`callback`], unless the site shares the session of the hub |
//! | `GET /auth/get-session` | [`show_session`] |
//! | `POST /auth/sign-out` | [`sign_out`] |

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, header::CACHE_CONTROL},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    auth::{Departure, Return, STATE_MISMATCH, SsoFailure, redirect, set_cookies, with_error},
    error::{AppError, Result},
    site::{Refusal, SiteAddress, SiteApp},
    site_session::{SignedIn, Visitor},
    time::Timestamp,
};

const PRIVATE: [(axum::http::HeaderName, HeaderValue); 1] = [(CACHE_CONTROL, HeaderValue::from_static("private, no-store"))];
const SESSION_ENDED: &str = "session_ended";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionQuery {
    #[serde(default)]
    disable_refresh: bool,
}

#[derive(Serialize)]
struct ShownSession<U> {
    session: SessionDates,
    user: U,
}

/// The token is not for scripts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionDates {
    expires_at: Timestamp,
}

#[derive(Serialize)]
struct SignedOut {
    success: bool,
}

fn address<A: SiteApp>(state: &AppState) -> Result<&SiteAddress> {
    state.sites.at(A::SITE).ok_or(AppError::ServiceNotConfigured)
}

/// Sends a visitor to the hub to sign in.
#[allow(clippy::unused_async, reason = "handlers are asynchronous")]
pub async fn start<A: SiteApp>(State(state): State<AppState>, Query(departure): Query<Departure>, headers: HeaderMap) -> Response {
    match address::<A>(&state) {
        Ok(address) => {
            let (url, cookie) = state.auth.depart(address, &departure, &headers);
            redirect(url.as_str(), cookie)
        }
        Err(error) => A::answer(error),
    }
}

/// Signs in a visitor whom the hub sent back.
pub async fn callback<A: SiteApp>(State(state): State<AppState>, Query(visitor): Query<Return>, headers: HeaderMap) -> Response {
    receive::<A>(&state, &visitor, &headers).await.unwrap_or_else(A::answer)
}

async fn receive<A: SiteApp>(state: &AppState, visitor: &Return, headers: &HeaderMap) -> Result<Response> {
    let address = address::<A>(state)?;
    let arrived = match state.auth.arrive(address, visitor, headers).await? {
        Ok(arrived) => arrived,
        Err(failure) => return explain(state, address, failure, headers).await,
    };
    // Applications keep what belongs to a user with a profile of their own, so that has to be there before the session.
    let visitor = Visitor::from(arrived.current.clone());
    let first_page = A::from_ref(state).welcome(&visitor).await?;
    let page = match first_page {
        Some(first) => address.page_before(first, &arrived.next),
        None => address.page(Some(&arrived.next)),
    };
    let Some(cookie) = state.site_sessions.create(address, &arrived, headers).await? else {
        let failure = with_error(address.failure_page(Some(&arrived.next)), SESSION_ENDED);
        return Ok(redirect(failure.as_str(), [address.forget_pending()]));
    };
    Ok(redirect(page.as_str(), [cookie, address.forget_pending()]))
}

async fn explain(state: &AppState, address: &SiteAddress, failure: SsoFailure, headers: &HeaderMap) -> Result<Response> {
    let SsoFailure { code, next } = failure;
    // Somebody who opens an old address again while signed in has nothing to worry about.
    if next.is_none() && state.site_sessions.look_up(address, headers, false).await?.signed_in.is_some() {
        return Ok(redirect(address.page(None).as_str(), []));
    }
    let page = with_error(address.failure_page(next.as_deref()), &code);
    // Another tab may still be on its way.
    let cookie = (code != STATE_MISMATCH && next.is_some()).then(|| address.forget_pending());
    Ok(redirect(page.as_str(), cookie))
}

/// Tells a site who is signed in, and extends the session unless the answer does not reach the browser.
pub async fn show_session<A: SiteApp>(State(state): State<AppState>, Query(query): Query<SessionQuery>, headers: HeaderMap) -> Response {
    show::<A>(&state, !query.disable_refresh, &headers).await.unwrap_or_else(A::answer)
}

async fn show<A: SiteApp>(state: &AppState, may_extend: bool, headers: &HeaderMap) -> Result<Response> {
    let found = state.site_sessions.look_up(address::<A>(state)?, headers, may_extend).await?;
    let shown = match &found.signed_in {
        Some(signed_in) => show_user::<A>(state, signed_in).await?,
        None => None,
    };
    Ok((PRIVATE, set_cookies(found.cookies), Json(shown)).into_response())
}

async fn show_user<A: SiteApp>(state: &AppState, signed_in: &SignedIn) -> Result<Option<ShownSession<A::Shown>>> {
    let expires_at = signed_in.expires_at();
    let user = A::from_ref(state).show(signed_in).await?;
    Ok(user.map(|user| ShownSession {
        session: SessionDates { expires_at },
        user,
    }))
}

/// Signs somebody out here. A user of the hub is signed out there as well, and at all sites that the same browser was handed over to.
pub async fn sign_out<A: SiteApp>(State(state): State<AppState>, headers: HeaderMap) -> Response {
    end::<A>(&state, &headers).await.unwrap_or_else(A::answer)
}

async fn end<A: SiteApp>(state: &AppState, headers: &HeaderMap) -> Result<Response> {
    let address = address::<A>(state)?;
    if !address.is_origin_of(headers, A::ALLOWS_MISSING_ORIGIN) {
        return Ok(A::refuse(Refusal::ForeignOrigin));
    }
    let cookies = state.site_sessions.sign_out(address, headers).await?;
    Ok((PRIVATE, set_cookies(cookies), Json(SignedOut { success: true })).into_response())
}

#[cfg(test)]
mod tests;
