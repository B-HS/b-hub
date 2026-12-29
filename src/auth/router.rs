use std::collections::BTreeMap;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, Request, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode, Uri,
        header::{CACHE_CONTROL, LOCATION, PRAGMA, SET_COOKIE},
    },
    middleware::{Next, from_fn_with_state},
    response::{AppendHeaders, IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use url::Url;

use super::{
    Auth, AuthError, ProviderId, Session, SessionWithUser, SignIn, SignInRequest,
    account::LinkedAccount,
    admin, app,
    error::Refusal,
    oauth::{Callback, Link},
    session::{Lookup, client_ip},
    sso, tokens,
    user::UserChanges,
};
use crate::{access, extract::may_read_json, rate_limit::client_key, time::Timestamp, uri};

const ADMIN_PREFIX: &str = "/admin/";
const NOT_JSON: Refusal = Refusal::new(
    StatusCode::UNSUPPORTED_MEDIA_TYPE,
    "UNSUPPORTED_MEDIA_TYPE",
    "The body must be sent as application/json",
);

/// The endpoints, to be mounted where the clients of better-auth expect them.
pub fn router<S: Clone + Send + Sync + 'static>(auth: Auth) -> Router<S> {
    Router::new()
        .route("/get-session", get(show_session))
        .route("/sign-in/social", post(sign_in))
        .route("/callback/{provider}", get(callback))
        .route("/sign-out", post(sign_out))
        .route("/list-accounts", get(list_accounts))
        .route("/link-social", post(link_social))
        .route("/unlink-account", post(unlink_account))
        .route("/update-user", post(update_user))
        .route("/list-sessions", get(list_sessions))
        .route("/revoke-session", post(revoke_session))
        .route("/revoke-sessions", post(revoke_sessions))
        .route("/revoke-other-sessions", post(revoke_other_sessions))
        .route("/update-session", post(update_session))
        .merge(tokens::router())
        .merge(app::router())
        .merge(admin::router())
        .route("/ok", get(async || Json(Health { ok: true })))
        .route("/error", get(explain_error))
        .layer(from_fn_with_state(auth.clone(), protect))
        // Only visitors come here, who cannot read what the clients of better-auth hear.
        .route("/sso/{site}", get(sso::hand_over))
        .with_state(auth)
}

impl Auth {
    /// Refuses a request of a client who has already sent too many of them.
    pub fn count_request(&self, headers: &HeaderMap, uri: &Uri) -> Result<(), AuthError> {
        let client = client_key(client_ip(headers).unwrap_or_default());
        self.limiter.check(&client, uri.path())
    }
}

/// Limits request rates and refuses requests that foreign sites make with the cookies of a user.
async fn protect(State(auth): State<Auth>, request: Request, next: Next) -> Result<Response, AuthError> {
    auth.count_request(request.headers(), request.uri())?;
    let path = request.uri().path();
    let is_writing = !matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if is_writing {
        auth.config.check_origin(request.headers())?;
    }
    if path.starts_with(ADMIN_PREFIX) {
        auth.config.check_manager(request.headers())?;
    }
    if is_writing && !may_read_json(&request) {
        return Err(NOT_JSON.into());
    }
    Ok(next.run(request).await)
}

#[derive(Serialize)]
struct Health {
    ok: bool,
}

#[derive(Serialize)]
pub struct Done {
    status: bool,
}

#[derive(Serialize)]
struct SignedOut {
    success: bool,
}

#[derive(Serialize)]
struct Redirect {
    url: Url,
    redirect: bool,
}

pub const DONE: Json<Done> = Json(Done { status: true });

pub fn set_cookies(cookies: impl IntoIterator<Item = HeaderValue>) -> AppendHeaders<Vec<(axum::http::HeaderName, HeaderValue)>> {
    AppendHeaders(cookies.into_iter().map(|cookie| (SET_COOKIE, cookie)).collect())
}

/// Reads a JSON body. Clients of better-auth leave it out when there is nothing to say.
pub fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, AuthError> {
    let body = if body.trim_ascii().is_empty() { b"{}" } else { body };
    serde_json::from_slice(body).map_err(|error| AuthError::InvalidInput(error.to_string()))
}

pub fn parse_query<T: DeserializeOwned>(uri: &Uri) -> Result<T, AuthError> {
    match Query::try_from_uri(uri) {
        Ok(Query(query)) => Ok(query),
        Err(rejection) => Err(AuthError::InvalidInput(rejection.body_text())),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionQuery {
    #[serde(default)]
    disable_refresh: bool,
}

/// A session with what an application needs to know to show the right things to its user.
#[derive(Serialize)]
struct ShownSession {
    #[serde(flatten)]
    current: SessionWithUser,
    permissions: BTreeMap<&'static str, Vec<&'static str>>,
    timezone: String,
}

async fn show_session(State(auth): State<Auth>, headers: HeaderMap, Query(query): Query<SessionQuery>) -> Result<Response, AuthError> {
    let uncached = [
        (CACHE_CONTROL, HeaderValue::from_static("no-store")),
        (PRAGMA, HeaderValue::from_static("no-cache")),
    ];
    let response = match auth.look_up_session(&headers, !query.disable_refresh).await? {
        Lookup::Anonymous => (uncached, Json(Value::Null)).into_response(),
        Lookup::Ended => (uncached, set_cookies(auth.expired_session_cookies()), Json(Value::Null)).into_response(),
        Lookup::Active {
            found,
            timezone,
            is_extended,
        } => {
            let token = &found.session.token;
            let cookies = is_extended.then(|| [Some(auth.session_cookie(token)), auth.renewed_host_cookie(&headers, token)]);
            let cookies = cookies.into_iter().flatten().flatten();
            let cookies = set_cookies(cookies);
            let shown = ShownSession {
                permissions: access::permissions(found.user.role.as_deref()),
                current: *found,
                timezone,
            };
            (uncached, cookies, Json(shown)).into_response()
        }
    };
    Ok(response)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignInBody {
    provider: String,
    #[serde(default)]
    disable_redirect: bool,
}

/// Reads a sign-in, telling unknown providers apart from malformed bodies.
fn parse_sign_in(body: &[u8]) -> Result<(SignInRequest, bool), AuthError> {
    let SignInBody {
        provider,
        disable_redirect,
    } = parse(body)?;
    if ProviderId::parse(&provider).is_none() {
        return Err(AuthError::ProviderNotFound);
    }
    Ok((parse(body)?, !disable_redirect))
}

fn redirect_to_provider(SignIn { url, cookie }: SignIn, should_redirect: bool) -> Response {
    let location = should_redirect.then(|| (LOCATION, url.as_str().parse().expect("addresses are valid header values")));
    let headers = AppendHeaders(location.into_iter().chain([(SET_COOKIE, cookie)]).collect::<Vec<_>>());
    (
        headers,
        Json(Redirect {
            url,
            redirect: should_redirect,
        }),
    )
        .into_response()
}

async fn sign_in(State(auth): State<Auth>, body: Bytes) -> Result<Response, AuthError> {
    let (request, should_redirect) = parse_sign_in(&body)?;
    Ok(redirect_to_provider(auth.begin_sign_in(request).await?, should_redirect))
}

async fn link_social(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Response, AuthError> {
    let current = auth.require_session(&headers).await?;
    let (request, should_redirect) = parse_sign_in(&body)?;
    let link = Link {
        email: current.user.email,
        user_id: current.user.id,
    };
    Ok(redirect_to_provider(auth.begin(request, Some(link)).await?, should_redirect))
}

async fn callback(
    State(auth): State<Auth>,
    Path(provider): Path<String>,
    Query(callback): Query<Callback>,
    headers: HeaderMap,
) -> Result<Response, AuthError> {
    let arrival = auth.finish(&provider, callback, &headers).await?;
    let location = [(LOCATION, uri::location(&arrival.location))];
    Ok((StatusCode::FOUND, location, set_cookies(arrival.cookies)).into_response())
}

async fn sign_out(State(auth): State<Auth>, headers: HeaderMap) -> Result<Response, AuthError> {
    let cookies = auth.sign_out(&headers).await?;
    Ok((set_cookies(cookies), Json(SignedOut { success: true })).into_response())
}

async fn list_accounts(State(auth): State<Auth>, headers: HeaderMap) -> Result<Json<Vec<LinkedAccount>>, AuthError> {
    let current = auth.require_session(&headers).await?;
    Ok(Json(auth.linked_accounts(&current.user.id).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnlinkBody {
    account_id: String,
}

async fn unlink_account(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Done>, AuthError> {
    let current = auth.require_fresh_session(&headers).await?;
    let body: UnlinkBody = parse(&body)?;
    auth.unlink_account(&current.user.id, &body.account_id).await?;
    Ok(DONE)
}

async fn update_user(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Response, AuthError> {
    let body: Map<String, Value> = parse(&body)?;
    let changes = UserChanges::parse(&body);
    if changes.is_err() {
        auth.require_session(&headers).await?;
    }
    let token = auth.update_user(&headers, changes?).await?;
    Ok((set_cookies([auth.session_cookie(&token)]), DONE).into_response())
}

async fn list_sessions(State(auth): State<Auth>, headers: HeaderMap) -> Result<Json<Vec<Session>>, AuthError> {
    let current = auth.require_fresh_session(&headers).await?;
    let mut sessions = auth.sessions(&current.user.id).await?;
    let now = Timestamp::now();
    sessions.retain(|session| session.impersonated_by.is_none() && session.expires_at > now);
    Ok(Json(sessions))
}

/// Sessions have no fields that clients may change.
async fn update_session(State(auth): State<Auth>, headers: HeaderMap) -> Result<(), AuthError> {
    auth.require_session(&headers).await?;
    Err(Refusal::new(StatusCode::BAD_REQUEST, "NO_FIELDS_TO_UPDATE", "No fields to update").into())
}

#[derive(Deserialize)]
struct RevokeBody {
    token: String,
}

async fn revoke_session(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Done>, AuthError> {
    let current = auth.require_session(&headers).await?;
    let body: RevokeBody = parse(&body)?;
    auth.revoke_session(&current.user.id, &body.token).await?;
    Ok(DONE)
}

async fn revoke_sessions(State(auth): State<Auth>, headers: HeaderMap) -> Result<Response, AuthError> {
    let current = auth.require_session(&headers).await?;
    auth.revoke_sessions(&current.user.id, None).await?;
    Ok((set_cookies(auth.expired_session_cookies()), DONE).into_response())
}

async fn revoke_other_sessions(State(auth): State<Auth>, headers: HeaderMap) -> Result<Json<Done>, AuthError> {
    let current = auth.require_session(&headers).await?;
    auth.revoke_sessions(&current.user.id, Some(&current.session.token)).await?;
    Ok(DONE)
}

#[derive(Deserialize)]
struct Explanation {
    error: Option<String>,
    error_description: Option<String>,
}

/// Sends users who could not sign in to the console. Without one, the start page is the only page that everyone may see.
async fn explain_error(State(auth): State<Auth>, Query(explanation): Query<Explanation>) -> Response {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("error", explanation.error.as_deref().unwrap_or("UNKNOWN"));
    if let Some(description) = &explanation.error_description {
        query.append_pair("error_description", description);
    }
    let page = auth.config.console.login().unwrap_or_else(|| "/".to_owned());
    (StatusCode::FOUND, [(LOCATION, format!("{page}?{}", query.finish()))]).into_response()
}
