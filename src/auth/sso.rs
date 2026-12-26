//! Hands users who are signed in here over to the sites on other domains, which cookies of the hub do not reach. A site gets a code that
//! works once and only in the browser that asked for it.

use axum::{
    extract::{Path, Query, State},
    http::{
        HeaderMap, HeaderValue, StatusCode, Uri,
        header::{CACHE_CONTROL, LOCATION, REFERRER_POLICY},
    },
    response::{IntoResponse, Response},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::{Position, Url};

use super::{Auth, AuthError, ProviderId, SessionWithUser, SignIn, error::Refusal, random, router::set_cookies};
use crate::{
    site::{HOME, PendingSignIn, Site, SiteAddress, without_error},
    time::Timestamp,
    token, uri,
};

const CODE_LIFETIME: TimeDelta = TimeDelta::seconds(60);
const YES: &str = "1";
/// A site makes both of these, so anything longer is not from there.
const MAX_STATE_LENGTH: usize = 128;
const CHALLENGE_LENGTH: usize = 43;
/// Browsers do not keep larger cookies, and nobody would be signed in then.
const MAX_NEXT_LENGTH: usize = 1000;
const MAX_ERROR_LENGTH: usize = 64;
/// Where a browser says that a visit came from.
const SEC_FETCH_SITE: &str = "sec-fetch-site";
const FOREIGN_SITES: [&[u8]; 2] = [b"cross-site", b"same-site"];
pub const STATE_MISMATCH: &str = "state_mismatch";
pub const TOO_MANY_REQUESTS: &str = "too_many_requests";
pub const INTERNAL_ERROR: &str = "internal_error";

const UNKNOWN_SITE: Refusal = Refusal::new(StatusCode::NOT_FOUND, "SITE_NOT_FOUND", "Site not found");
const UNAVAILABLE_SITE: Refusal = Refusal::new(
    StatusCode::SERVICE_UNAVAILABLE,
    "SITE_NOT_CONFIGURED",
    "The settings of the site cannot be read",
);

/// What a site asks for when it sends a visitor here.
#[derive(Deserialize)]
pub struct Request {
    provider: Option<String>,
    /// Only for sites that share the session of the hub.
    next: Option<String>,
    state: Option<String>,
    challenge: Option<String>,
    fresh: Option<String>,
    /// Says that the visitor has been to the provider.
    returned: Option<String>,
}

/// What visitors ask for when they begin to sign in at a site.
#[derive(Default, Deserialize)]
pub struct Departure {
    pub provider: Option<String>,
    pub next: Option<String>,
    /// Asks for a new session, although there may be one already.
    pub fresh: Option<String>,
}

/// What visitors bring back to the site.
#[derive(Default, Deserialize)]
pub struct Return {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
}

/// What is stored under the hash of a code.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Handover {
    site: String,
    user_id: String,
    hub_session_id: String,
    challenge: String,
}

/// A visitor who has proved to a site who they are.
pub struct HandedOver {
    pub current: SessionWithUser,
    pub next: String,
}

/// Why nobody was signed in at a site.
#[derive(Debug, PartialEq, Eq)]
pub struct SsoFailure {
    pub code: String,
    /// The path that the visitor asked for, if this browser asked for one.
    pub next: Option<String>,
}

impl SsoFailure {
    fn new(code: impl Into<String>, pending: Option<PendingSignIn>) -> Self {
        Self {
            code: code.into(),
            next: pending.map(|pending| pending.next),
        }
    }
}

/// Sends a visitor on. Neither the address of this step nor the answer to it may be kept anywhere.
pub fn redirect(location: &str, cookies: impl IntoIterator<Item = HeaderValue>) -> Response {
    let headers = [
        (LOCATION, uri::location(location)),
        (CACHE_CONTROL, HeaderValue::from_static("no-store")),
        (REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
    ];
    (StatusCode::FOUND, headers, set_cookies(cookies)).into_response()
}

/// Adds the reason why nobody was signed in to an address, instead of an earlier one.
pub fn with_error(address: Url, code: &str) -> Url {
    let mut address = without_error(address);
    address.query_pairs_mut().append_pair("error", code);
    address
}

/// Shows a site who is signed in here, after a visit to a provider if nobody is. Whoever cannot be handed over reads why at the site.
/// Only an address that belongs to none is answered here.
pub async fn hand_over(
    State(auth): State<Auth>,
    Path(site): Path<String>,
    Query(request): Query<Request>,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Response, AuthError> {
    let counted = auth.count_request(&headers, &uri);
    let Ok(site) = site.parse::<Site>() else {
        return Err(counted.err().unwrap_or_else(|| UNKNOWN_SITE.into()));
    };
    let address = auth.config.sites.at(site).ok_or(UNAVAILABLE_SITE)?;
    let sent = async {
        counted?;
        auth.send_on(address, &request, &headers).await
    };
    Ok(sent.await.unwrap_or_else(|error| {
        error.log();
        let code = match error {
            AuthError::TooManyRequests { .. } => TOO_MANY_REQUESTS,
            _ => INTERNAL_ERROR,
        };
        redirect(with_error(request.failure_url(address), code).as_str(), [])
    }))
}

/// Where a visitor who wants to sign in at a site goes next.
enum Destination {
    /// Somebody who is signed in keeps the cookie of this host for longer.
    Site {
        url: Url,
        cookie: Option<HeaderValue>,
    },
    Provider {
        return_url: Url,
        error_url: Url,
    },
}

impl Destination {
    fn failure(callback: Url, code: &str) -> Self {
        Self::Site {
            url: with_error(callback, code),
            cookie: None,
        }
    }
}

impl Request {
    /// What the site needs back to recognize the browser. Without it the visitor did not come from there.
    fn proof(&self) -> Option<(&str, &str)> {
        let is_plain = |text: &str| text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        let state = self.state.as_deref().filter(|state| (1..=MAX_STATE_LENGTH).contains(&state.len()));
        let challenge = self.challenge.as_deref().filter(|challenge| challenge.len() == CHALLENGE_LENGTH);
        state
            .zip(challenge)
            .filter(|(state, challenge)| is_plain(state) && is_plain(challenge))
    }

    fn is_fresh(&self) -> bool {
        is_yes(self.fresh.as_deref())
    }

    /// Where the visitor reads why nobody was signed in.
    fn failure_url(&self, address: &SiteAddress) -> Url {
        if address.site.shares_hub_session() {
            return address.failure_page_before(self.next.as_deref());
        }
        let mut callback = address.callback();
        if let Some((state, _)) = self.proof() {
            callback.query_pairs_mut().append_pair("state", state);
        }
        callback
    }
}

impl Auth {
    async fn send_on(&self, address: &SiteAddress, request: &Request, headers: &HeaderMap) -> Result<Response, AuthError> {
        let destination = if address.site.shares_hub_session() {
            self.shared_session(address, request, headers).await?
        } else {
            self.session_by_code(address, request, headers).await?
        };
        match destination {
            Destination::Site { url, cookie } => Ok(redirect(url.as_str(), cookie)),
            Destination::Provider { return_url, error_url } => {
                // Whoever comes back without a session has a browser that did not keep the cookie. Another visit would end the same way.
                if is_yes(request.returned.as_deref()) {
                    return Ok(redirect(with_error(error_url, "cookies_blocked").as_str(), []));
                }
                self.send_to_provider(address.site, request.provider.as_deref(), return_url, error_url)
                    .await
            }
        }
    }

    /// Browsers send the session of the hub to the site by themselves, so there only has to be one.
    async fn shared_session(&self, address: &SiteAddress, request: &Request, headers: &HeaderMap) -> Result<Destination, AuthError> {
        let page = address.page(request.next.as_deref());
        if !request.is_fresh()
            && let Some(found) = self.session(headers).await?
        {
            return Ok(Destination::Site {
                url: page,
                cookie: self.renewed_host_cookie(headers, &found.session.token),
            });
        }
        let mut return_url = self.handover_url(address.site);
        let next = &page[Position::BeforePath..Position::AfterQuery];
        return_url.query_pairs_mut().append_pair("next", next).append_pair("returned", YES);
        Ok(Destination::Provider {
            return_url,
            error_url: request.failure_url(address),
        })
    }

    async fn session_by_code(&self, address: &SiteAddress, request: &Request, headers: &HeaderMap) -> Result<Destination, AuthError> {
        let mut callback = request.failure_url(address);
        let Some((state, challenge)) = request.proof() else {
            return Ok(Destination::failure(callback, "invalid_request"));
        };
        let found = if request.is_fresh() {
            None
        } else {
            self.host_session(headers).await?
        };
        if let Some(found) = found {
            if found.session.impersonated_by.is_some() {
                return Ok(Destination::failure(callback, "impersonating"));
            }
            let code = self.issue_code(address.site, &found, challenge).await?;
            callback.query_pairs_mut().append_pair("code", &code);
            return Ok(Destination::Site {
                url: callback,
                cookie: Some(self.host_session_cookie(&found.session.token)),
            });
        }
        let mut return_url = self.handover_url(address.site);
        return_url
            .query_pairs_mut()
            .append_pair("state", state)
            .append_pair("challenge", challenge)
            .append_pair("returned", YES);
        Ok(Destination::Provider {
            return_url,
            error_url: callback,
        })
    }

    async fn send_to_provider(&self, site: Site, provider: Option<&str>, return_url: Url, error_url: Url) -> Result<Response, AuthError> {
        let started = match provider.and_then(ProviderId::parse) {
            Some(provider) => self.begin_handover(site, provider, &return_url, &error_url).await,
            None => Err(AuthError::ProviderNotFound),
        };
        match started {
            Ok(SignIn { url, cookie }) => Ok(redirect(url.as_str(), [cookie])),
            Err(AuthError::ProviderNotFound) => Ok(redirect(with_error(error_url, "provider_not_found").as_str(), [])),
            Err(error) => Err(error),
        }
    }

    fn handover_url(&self, site: Site) -> Url {
        self.config.endpoint(&format!("/sso/{}", site.name()))
    }

    /// Creates a code that shows a session to a site. Only its hash is stored.
    async fn issue_code(&self, site: Site, found: &SessionWithUser, challenge: &str) -> Result<String, AuthError> {
        let code = token::generate();
        let handover = Handover {
            site: site.name().to_owned(),
            user_id: found.user.id.clone(),
            hub_session_id: found.session.id.clone(),
            challenge: challenge.to_owned(),
        };
        sqlx::query!(
            "INSERT INTO verification (id, identifier, value, expires_at) VALUES (?, ?, ?, ?)",
            random::id(),
            code_identifier(&code),
            serde_json::to_string(&handover).expect("the handover consists of plain values"),
            Timestamp::now() + CODE_LIFETIME
        )
        .execute(&self.pool)
        .await?;
        Ok(code)
    }

    /// Makes sure that nobody else can use a code. Of several requests with the same code only one gets what it stands for.
    async fn use_up_code(&self, code: &str) -> Result<Option<Handover>, AuthError> {
        let identifier = code_identifier(code);
        let value = sqlx::query_scalar!("SELECT value FROM verification WHERE identifier = ?", identifier)
            .fetch_optional(&self.pool)
            .await?;
        let Some(value) = value else { return Ok(None) };
        let deleted = sqlx::query!(
            "DELETE FROM verification WHERE identifier = ? AND expires_at > ?",
            identifier,
            Timestamp::now()
        )
        .execute(&self.pool)
        .await?;
        Ok(serde_json::from_str(&value).ok().filter(|_| deleted.rows_affected() == 1))
    }

    /// Where a site sends a visitor who wants to sign in, and the cookie that the browser has to come back with. Only pages of the site
    /// itself and the address bar begin that. Everybody else gets to the first page.
    pub fn depart(&self, address: &SiteAddress, departure: &Departure, headers: &HeaderMap) -> (Url, Option<HeaderValue>) {
        if headers
            .get(SEC_FETCH_SITE)
            .is_some_and(|from| FOREIGN_SITES.contains(&from.as_bytes()))
        {
            return (address.page(None), None);
        }
        let mut url = self.handover_url(address.site);
        let page = address.page(departure.next.as_deref());
        let next = Some(&page[Position::BeforePath..Position::AfterQuery]);
        let next = next.filter(|next| next.len() <= MAX_NEXT_LENGTH).unwrap_or(HOME);
        let mut query = url.query_pairs_mut();
        if let Some(provider) = &departure.provider {
            query.append_pair("provider", provider);
        }
        if is_yes(departure.fresh.as_deref()) {
            query.append_pair("fresh", YES);
        }
        if address.site.shares_hub_session() {
            query.append_pair("next", next);
            drop(query);
            return (url, None);
        }
        let pending = PendingSignIn {
            state: token::generate(),
            verifier: token::generate(),
            next: next.to_owned(),
        };
        query
            .append_pair("state", &pending.state)
            .append_pair("challenge", &challenge(&pending.verifier));
        drop(query);
        let cookie = address.remember(&pending);
        (url, Some(cookie))
    }

    /// Finds out who a visitor is that comes back to a site.
    pub async fn arrive(
        &self,
        address: &SiteAddress,
        visitor: &Return,
        headers: &HeaderMap,
    ) -> Result<Result<HandedOver, SsoFailure>, AuthError> {
        // Whatever is wrong with the rest, whoever sees the address of this request must not be able to use the code later.
        let handover = match &visitor.code {
            Some(code) => self.use_up_code(code).await?,
            None => None,
        };
        let Some(pending) = address.pending(headers) else {
            return Ok(Err(SsoFailure::new(STATE_MISMATCH, None)));
        };
        if !visitor
            .state
            .as_deref()
            .is_some_and(|state| token::is_same_secret(state, &pending.state))
        {
            return Ok(Err(SsoFailure::new(STATE_MISMATCH, Some(pending))));
        }
        if let Some(error) = &visitor.error {
            return Ok(Err(SsoFailure::new(readable_error(error), Some(pending))));
        }
        let is_for_this_browser = |handover: &Handover| {
            handover.site == address.site.name() && token::is_same_secret(&challenge(&pending.verifier), &handover.challenge)
        };
        let Some(handover) = handover.filter(is_for_this_browser) else {
            return Ok(Err(SsoFailure::new("invalid_code", Some(pending))));
        };
        // Bans end all sessions, so this only finds users who may still sign in.
        let current = self.session_of(&handover.user_id, &handover.hub_session_id).await?;
        let Some(current) = current.filter(|current| current.session.impersonated_by.is_none()) else {
            return Ok(Err(SsoFailure::new("session_ended", Some(pending))));
        };
        if self.is_banned(&current.user.id).await? {
            return Ok(Err(SsoFailure::new("BANNED_USER", Some(pending))));
        }
        Ok(Ok(HandedOver {
            current,
            next: pending.next,
        }))
    }
}

fn is_yes(value: Option<&str>) -> bool {
    value == Some(YES)
}

fn code_identifier(code: &str) -> String {
    format!("sso:{}", token::hash(code))
}

fn challenge(verifier: &str) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier))
}

/// Passes on the codes that the hub writes. The value comes from the address bar, so it could say anything.
fn readable_error(error: &str) -> &str {
    let is_code =
        !error.is_empty() && error.len() <= MAX_ERROR_LENGTH && error.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    if is_code { error } else { "oauth_error" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_challenges_of_the_length_that_is_checked() {
        // The example of RFC 7636.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(challenge("a").len(), CHALLENGE_LENGTH);
    }

    #[test]
    fn only_passes_on_codes() {
        assert_eq!(readable_error("account_not_linked"), "account_not_linked");
        for error in ["", "<b>", "call this number", &"a".repeat(65)] {
            assert_eq!(readable_error(error), "oauth_error", "{error}");
        }
    }
}
