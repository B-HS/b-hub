use axum::{
    extract::{OriginalUri, Request, State},
    http::{
        HeaderValue,
        header::{CACHE_CONTROL, SET_COOKIE},
    },
    middleware::Next,
    response::Response,
};

use crate::{api_token::is_api_token, auth::Auth, extract::bearer_token};

const PRIVATE: HeaderValue = HeaderValue::from_static("private, no-store");

/// Whether a path belongs to the administration, as in `/api/admin` and `/api/calendar/admin`.
fn is_administration(path: &str) -> bool {
    let segments: Vec<_> = path.split('/').skip(1).collect();
    matches!(segments[..], ["api", "admin", ..] | ["api", _, "admin", ..])
}

/// Keeps caches from storing what only one user may see, which includes the cookies of somebody who has just signed in.
/// Answers that know better, such as pictures, say so themselves.
pub async fn private_cache(State(auth): State<Auth>, OriginalUri(uri): OriginalUri, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let is_personal = auth.has_session_cookie(headers) || bearer_token(headers).is_some_and(is_api_token);
    let is_private = is_administration(uri.path()) || is_personal;
    let mut response = next.run(request).await;
    if is_private || response.headers().contains_key(SET_COOKIE) {
        response.headers_mut().entry(CACHE_CONTROL).or_insert(PRIVATE);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_the_administration() {
        for path in [
            "/api/admin",
            "/api/admin/users",
            "/api/calendar/admin/events",
            "/api/auth/admin/list-users",
        ] {
            assert!(is_administration(path), "{path}");
        }
        for path in [
            "/api/blog/posts",
            "/api/blog/posts/admin",
            "/admin/users",
            "/api/administration",
            "/api",
        ] {
            assert!(!is_administration(path), "{path}");
        }
    }
}
