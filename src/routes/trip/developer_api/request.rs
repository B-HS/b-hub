use axum::{
    Extension, Json,
    extract::{FromRef, FromRequestParts, OriginalUri, Request},
    http::{
        HeaderMap, HeaderName, HeaderValue, Method, StatusCode,
        header::{AUTHORIZATION, CONTENT_LENGTH, ETAG, IF_MATCH, RETRY_AFTER},
        request::Parts,
    },
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{Value, json};
use url::Url;

use crate::{
    AppState,
    error::{AppError, ErrorReport},
    extract::{Actor, BYTE_ORDER_MARK},
    javascript::text,
    rate_limit::Usage,
    response::Success,
    time::Timestamp,
    trip::{Action, Authorized, Conditions, Mutation, Result, Scope, Trip, TripError, fingerprint},
};

const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_KEY_LENGTH: usize = 255;
const MILLIS_PER_SECOND: i64 = 1000;
/// Where the hub has what the site shows below its root.
const HUB_PREFIX: &str = "/api/trip/";
const PUBLIC_PREFIX: &str = "/api/";

const LIMIT: HeaderName = HeaderName::from_static("x-ratelimit-limit");
const REMAINING: HeaderName = HeaderName::from_static("x-ratelimit-remaining");
const RESET: HeaderName = HeaderName::from_static("x-ratelimit-reset");
const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");
const CONFIRMATION: HeaderName = HeaderName::from_static("x-trip-confirm");

/// A program with a token that works and requests left. Taking it from a request counts that, whatever becomes of it.
pub struct Program {
    pub access: Authorized,
    usage: Usage,
}

/// A request for a change, before it is clear what it changes.
pub struct Order {
    key: String,
    method: Method,
    public_path: String,
    conditions: Conditions,
    body: Value,
}

impl FromRequestParts<AppState> for Program {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let trip = Trip::from_ref(state);
        let authorization = read_header(&parts.headers, &AUTHORIZATION);
        let access = trip.authorize_program(authorization.as_deref()).await;
        let access = access.map_err(IntoResponse::into_response)?;
        Actor::identify_by_id(&parts.extensions, &access.user_id);
        let is_reading = matches!(parts.method, Method::GET | Method::HEAD);
        let usage = trip.count_program_request(&access.token.id, is_reading);
        if usage.is_exceeded() {
            Err(refuse(usage))
        } else {
            Ok(Self { access, usage })
        }
    }
}

fn refuse(usage: Usage) -> Response {
    let retry_after = usage.seconds_left(Timestamp::now());
    let code = "RATE_LIMITED";
    let report = ErrorReport {
        code,
        ..AppError::RateLimitExceeded.report()
    };
    let details = json!({ "retryAfter": retry_after, "limit": usage.limit(), "reset": reset(usage) });
    let error = json!({ "code": code, "message": "error.rateLimited", "details": details });
    let body = json!({ "success": false, "error": error });
    let headers = [(RETRY_AFTER, HeaderValue::from(retry_after))];
    (
        StatusCode::TOO_MANY_REQUESTS,
        rate_headers(usage),
        headers,
        Extension(report),
        Json(body),
    )
        .into_response()
}

/// When counting begins anew, in seconds since the epoch. The other addresses of the hub tell it in milliseconds.
fn reset(usage: Usage) -> i64 {
    (usage.resets_at().millis() + MILLIS_PER_SECOND - 1).div_euclid(MILLIS_PER_SECOND)
}

fn rate_headers(usage: Usage) -> [(HeaderName, HeaderValue); 3] {
    [
        (LIMIT, usage.limit().into()),
        (REMAINING, usage.remaining().into()),
        (RESET, reset(usage).into()),
    ]
}

impl Program {
    pub fn require(&self, scope: Scope) -> Result<()> {
        self.access.require(scope)
    }

    pub fn show(&self, data: impl Serialize) -> Response {
        self.answer(200, None, data)
    }

    /// Failures do not say how many requests are left, so only this does.
    pub fn answer(&self, status: u16, etag: Option<&str>, data: impl Serialize) -> Response {
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
        let etag = etag.and_then(|etag| HeaderValue::from_str(etag).ok());
        let mut response = (status, rate_headers(self.usage), Success(data)).into_response();
        response.headers_mut().extend(etag.map(|etag| (ETAG, etag)));
        response
    }

    pub async fn carry_out(&self, trip: &Trip, key: &str, mutation: &Mutation) -> Result<Response> {
        let Authorized { token, user_id } = &self.access;
        let outcome = trip.change_once(user_id, &token.id, key, mutation).await?;
        Ok(self.answer(outcome.status, outcome.etag.as_deref(), outcome.data))
    }
}

impl Order {
    /// What the body holds does not matter to such a request, so it is not read.
    pub fn without_body(request: &Request) -> Result<Self> {
        let headers = request.headers();
        Ok(Self {
            key: read_key(headers)?,
            method: request.method().clone(),
            public_path: public_path(request),
            conditions: Conditions {
                confirmation: read_header(headers, &CONFIRMATION),
                if_match: read_header(headers, &IF_MATCH),
            },
            body: Value::Null,
        })
    }

    pub async fn with_body(request: Request) -> Result<Self> {
        let order = Self::without_body(&request)?;
        let body = read_json(request).await?;
        Ok(Self { body, ..order })
    }

    pub fn into_mutation(self, to_action: impl FnOnce(Conditions, Value) -> Action) -> (String, Mutation) {
        let mutation = Mutation {
            fingerprint: fingerprint(self.method.as_str(), &self.public_path, &self.body),
            action: to_action(self.conditions, self.body),
        };
        (self.key, mutation)
    }
}

/// Reads a header like the original, which took each byte for a character. Several headers of one name are one.
fn read_header(headers: &HeaderMap, name: &HeaderName) -> Option<String> {
    let values = headers.get_all(name).iter();
    let values: Vec<String> = values
        .map(|value| value.as_bytes().iter().copied().map(char::from).collect())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

fn read_key(headers: &HeaderMap) -> Result<String> {
    let key = read_header(headers, &IDEMPOTENCY_KEY).unwrap_or_default();
    let key = text::trim(&key);
    if key.is_empty() || text::length(key) > MAX_KEY_LENGTH {
        return Err(TripError::invalid("error.idempotencyKeyRequired"));
    }
    Ok(key.to_owned())
}

/// The path that the program has asked the site for.
fn public_path(request: &Request) -> String {
    let uri = request
        .extensions()
        .get::<OriginalUri>()
        .map_or(request.uri(), |OriginalUri(uri)| uri);
    let path = match uri.path().strip_prefix(HUB_PREFIX) {
        Some(rest) => format!("{PUBLIC_PREFIX}{rest}"),
        None => uri.path().to_owned(),
    };
    Url::parse(&format!("https://localhost{path}")).map_or(path, |url| url.path().to_owned())
}

/// Reads a JSON body, which may be shorter or longer than it claims to be.
pub async fn read_json(request: Request) -> Result<Value> {
    let claimed = request
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse().ok());
    if claimed.is_some_and(|length: u64| length > MAX_BODY_BYTES as u64) {
        return Err(AppError::PayloadTooLarge.into());
    }
    let malformed = || TripError::invalid("error.invalidJson");
    let mut chunks = request.into_body().into_data_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|_| malformed())?;
        if bytes.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(AppError::PayloadTooLarge.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = bytes.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&bytes);
    serde_json::from_slice(text).map_err(|_| malformed())
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, Bytes};

    use super::*;

    #[test]
    fn reads_keys_like_the_original() {
        let read = |values: &[&[u8]]| {
            let headers = values
                .iter()
                .map(|value| (IDEMPOTENCY_KEY, HeaderValue::from_bytes(value).unwrap()));
            let mut all = HeaderMap::new();
            for (name, value) in headers {
                all.append(name, value);
            }
            read_key(&all).map_err(|error| error.message())
        };
        assert_eq!(read(&[b" a "]).as_deref(), Ok("a"));
        assert_eq!(read(&[b"a", b"b"]).as_deref(), Ok("a, b"));
        assert_eq!(read(&["키".as_bytes()]).as_deref(), Ok("\u{ed}\u{82}\u{a4}"));
        assert!(read(&[&[b'a'; 255]]).is_ok());
        for refused in [&[][..], &[&b""[..]], &[&b"  "[..]], &[&[b'a'; 256][..]]] {
            assert_eq!(read(refused), Err("error.idempotencyKeyRequired"));
        }
    }

    #[test]
    fn knows_the_address_that_the_program_has_used() {
        for (path, public) in [
            ("/api/trip/v1/trips", "/api/v1/trips"),
            ("/api/trip/v1/trips?page=1", "/api/v1/trips"),
            ("/api/trip/v1/trips/%ED%95%9C", "/api/v1/trips/%ED%95%9C"),
            ("/api/v1/trips", "/api/v1/trips"),
        ] {
            let request = Request::builder().uri(path).body(Body::empty()).unwrap();
            assert_eq!(public_path(&request), public);
        }
    }

    #[tokio::test]
    async fn reads_up_to_the_limit() {
        let read = async |body: Body| read_json(Request::new(body)).await.map_err(|error| error.message());
        let text = |length: usize| format!("\"{}\"", "x".repeat(length - 2));
        let chunked = |text: String| {
            let chunks: Vec<_> = text
                .as_bytes()
                .chunks(100_000)
                .map(|chunk| Ok::<_, AppError>(Bytes::copy_from_slice(chunk)))
                .collect();
            Body::from_stream(futures_util::stream::iter(chunks))
        };
        assert!(read(text(MAX_BODY_BYTES).into()).await.is_ok());
        assert!(read(chunked(text(MAX_BODY_BYTES))).await.is_ok());
        assert_eq!(read(chunked(text(MAX_BODY_BYTES + 1))).await, Err("error.requestTooLarge"));
        assert_eq!(read("\u{feff}{\"a\":1}".into()).await, Ok(json!({ "a": 1 })));
        for body in [&b""[..], b"{", b"\"\xff\"", b"{} x"] {
            assert_eq!(read(Body::from(body)).await, Err("error.invalidJson"));
        }
    }
}
