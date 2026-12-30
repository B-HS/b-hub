use axum::{
    extract::{OriginalUri, Request, State},
    http::{
        Method,
        header::{COOKIE, ORIGIN},
    },
    middleware::Next,
    response::Response,
};

use crate::{
    auth::Auth,
    error::{AppError, Result},
    extract::WithoutRole,
};

/// Whose pages may send a request with the cookies of a user.
#[derive(Debug, PartialEq, Eq)]
enum Senders {
    /// Those for managing the hub, and the named sites that manage a part of it themselves.
    Managers(&'static [&'static str]),
    /// Every site that users of the hub sign in to.
    TrustedSites,
    /// The same sites, because visitors write there as well. Only the managers get what the role of a user adds, such as
    /// writing below posts that are not public.
    Writers(&'static [&'static str]),
    /// Everybody, because nothing changes. Only the managers get what the role of a user adds, such as drafts.
    Readers(&'static [&'static str]),
    /// Everybody, because nothing changes and other sites cannot read the answer.
    Anyone,
}

impl Senders {
    fn of(method: &Method, path: &str) -> Self {
        let segments: Vec<_> = path.split('/').skip(1).collect();
        match segments[..] {
            ["api", "blog", "admin", "users", ..] => Self::Managers(&[]),
            ["api", "blog", "admin" | "images", ..] => Self::Managers(&["blog"]),
            ["api", "blog", "posts" | "categories" | "tags" | "messages", ..] if !method.is_safe() => Self::Managers(&["blog"]),
            ["api", "blog", "comments", ..] if !method.is_safe() => Self::Writers(&["blog"]),
            ["api", "blog", ..] if method.is_safe() => Self::Readers(&["blog"]),
            ["api", "health", "ready"] => Self::Readers(&[]),
            ["api", "resume", "web"] if method == Method::PATCH => Self::Managers(&["resume"]),
            ["api", "memo", "pages", _, "blog-draft"] => Self::Managers(&["memo"]),
            ["api", "admin" | "jobs" | "logs", ..]
            | ["api", _, "admin", ..]
            | ["api", "metrics", "tokens" | "devices" | "logs" | "series", ..]
            | ["api", "trender", "sources", "status"]
            | ["api", "memo", "rag", "model" | "work" | "results"]
            | ["api", "weather", "keys", _, "limit"] => Self::Managers(&[]),
            _ if method.is_safe() => Self::Anyone,
            _ => Self::TrustedSites,
        }
    }
}

/// Refuses requests that foreign pages make with the cookies of a user.
///
/// Servers, devices and scheduled jobs do not send an origin. Whatever comes without cookies identifies itself in another way.
pub async fn origin_guard(State(auth): State<Auth>, OriginalUri(uri): OriginalUri, mut request: Request, next: Next) -> Result<Response> {
    let headers = request.headers();
    if let Some(origin) = headers.get(ORIGIN)
        && headers.contains_key(COOKIE)
    {
        let origin = origin.to_str().unwrap_or_default();
        let (is_welcome, keeps_role) = match Senders::of(request.method(), uri.path()) {
            Senders::Managers(sites) => (auth.may_manage(origin, sites), true),
            Senders::TrustedSites => (auth.trusts(origin), true),
            Senders::Writers(sites) => (auth.trusts(origin), auth.may_manage(origin, sites)),
            Senders::Readers(sites) => (true, auth.may_manage(origin, sites)),
            Senders::Anyone => (true, true),
        };
        if !is_welcome {
            return Err(AppError::Forbidden);
        }
        if !keeps_role {
            request.extensions_mut().insert(WithoutRole);
        }
    }
    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_administration_to_its_managers() {
        for path in [
            "/api/admin/users",
            "/api/calendar/admin/events",
            "/api/mail/admin",
            "/api/jobs",
            "/api/logs",
            "/api/logs/1/resolve",
            "/api/logs/device-keys",
            "/api/metrics/tokens/1",
            "/api/metrics/series",
            "/api/trender/sources/status",
            "/api/memo/rag/model",
            "/api/memo/rag/work",
            "/api/memo/rag/results",
            "/api/weather/keys/1/limit",
            "/api/blog/admin/users",
            "/api/blog/admin/users/1",
        ] {
            for method in [Method::GET, Method::PATCH] {
                assert_eq!(Senders::of(&method, path), Senders::Managers(&[]), "{method} {path}");
            }
        }
    }

    #[test]
    fn lets_sites_manage_their_own_part() {
        for (method, path) in [
            (Method::GET, "/api/blog/admin/posts"),
            (Method::POST, "/api/blog/posts"),
            (Method::PUT, "/api/blog/posts/1/draft"),
            (Method::POST, "/api/blog/categories"),
            (Method::POST, "/api/blog/tags"),
            (Method::DELETE, "/api/blog/messages/1"),
            (Method::GET, "/api/blog/images"),
            (Method::POST, "/api/blog/images/prepare"),
            (Method::DELETE, "/api/blog/admin/images/1"),
        ] {
            assert_eq!(Senders::of(&method, path), Senders::Managers(&["blog"]), "{method} {path}");
        }
        assert_eq!(Senders::of(&Method::PATCH, "/api/resume/web"), Senders::Managers(&["resume"]));
        assert_eq!(
            Senders::of(&Method::POST, "/api/memo/pages/1/blog-draft"),
            Senders::Managers(&["memo"])
        );
    }

    #[test]
    fn lets_everybody_read_the_blog_without_a_role() {
        for path in ["posts", "posts/1/thumbnail", "categories", "tags", "messages/user/1", "comments"] {
            let path = format!("/api/blog/{path}");
            assert_eq!(Senders::of(&Method::GET, &path), Senders::Readers(&["blog"]), "{path}");
        }
    }

    #[test]
    fn tells_only_managers_how_the_server_does() {
        assert_eq!(Senders::of(&Method::GET, "/api/health/ready"), Senders::Readers(&[]));
        assert_eq!(Senders::of(&Method::GET, "/api/health"), Senders::Anyone);
    }

    #[test]
    fn lets_trusted_sites_write_comments_without_a_role() {
        for (method, path) in [
            (Method::POST, "/api/blog/comments"),
            (Method::PATCH, "/api/blog/comments/1"),
            (Method::DELETE, "/api/blog/comments/1"),
        ] {
            assert_eq!(Senders::of(&method, path), Senders::Writers(&["blog"]), "{method} {path}");
        }
    }

    #[test]
    fn lets_trusted_sites_change_the_rest() {
        for path in [
            "/api/auth/token",
            "/api/metrics/ingest",
            "/api/weather/keys/1",
            "/api/resume/1",
            "/api/memo/rag/settings",
            "/api/administration",
        ] {
            assert_eq!(Senders::of(&Method::POST, path), Senders::TrustedSites, "{path}");
            assert_eq!(Senders::of(&Method::GET, path), Senders::Anyone, "{path}");
        }
    }
}
