use axum::{
    extract::Request,
    http::{
        HeaderValue,
        header::{
            CONTENT_SECURITY_POLICY, HeaderName, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
        },
    },
    middleware::Next,
    response::Response,
};

const API_POLICY: HeaderValue = HeaderValue::from_static(
    "default-src 'none'; script-src 'none'; style-src 'none'; img-src 'self' https: data:; connect-src 'self'; frame-ancestors 'none'",
);
const PAGE_POLICY: HeaderValue = HeaderValue::from_static(
    "default-src 'none'; script-src 'sha256-d/h63esA6Zy4JDK7V/PydEU0eF9eucbYR8fZvugUP80='; style-src 'self' 'unsafe-inline'; img-src 'self' https: data:; font-src 'self' data:; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
);
/// GitHub shows pictures under the same rules. The styles in a badge make parts of it transparent.
const BADGE_POLICY: HeaderValue =
    HeaderValue::from_static("default-src 'none'; img-src data:; style-src 'unsafe-inline'; frame-ancestors 'none'");
const PERMISSIONS_POLICY: HeaderName = HeaderName::from_static("permissions-policy");

const EMBEDDABLE_PATHS: [&str; 2] = ["/", "/policy"];
const EMBEDDABLE_PREFIXES: [&str; 3] = ["/api/spotify/playing", "/caldav/", "/.well-known/caldav"];
const PAGE_PREFIXES: [&str; 2] = ["/admin", "/manage"];
const BADGE_PATHS: [&str; 2] = ["/api/badge/image", "/api/image"];

pub async fn security_headers(request: Request, next: Next) -> Response {
    let policy = content_security_policy(request.uri().path());
    let mut response = next.run(request).await;

    let headers = response.headers_mut();
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000; includeSubDomains"),
    );
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("strict-origin-when-cross-origin"));
    headers.insert(
        PERMISSIONS_POLICY,
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=()"),
    );
    if let Some(policy) = policy {
        headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        headers.insert(CONTENT_SECURITY_POLICY, policy);
    }
    response
}

fn content_security_policy(path: &str) -> Option<HeaderValue> {
    let starts_with_any = |prefixes: &[&str]| prefixes.iter().any(|prefix| path.starts_with(prefix));
    if EMBEDDABLE_PATHS.contains(&path) || starts_with_any(&EMBEDDABLE_PREFIXES) {
        return None;
    }
    if BADGE_PATHS.contains(&path) {
        return Some(BADGE_POLICY);
    }
    Some(if starts_with_any(&PAGE_PREFIXES) { PAGE_POLICY } else { API_POLICY })
}
