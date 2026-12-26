use std::time::Duration;

use axum::http::{HeaderName, HeaderValue, Method, header::RETRY_AFTER, request::Parts};
use tower_http::cors::{AllowHeaders, AllowOrigin, CorsLayer};
use url::Url;

use crate::{auth::is_separate_site, console::Console};

const ALLOWED_DOMAINS: [&str; 2] = ["gumyo.net", "hyns.dev"];
/// What scripts may read in addition to the headers that browsers always show them.
const EXPOSED_HEADERS: [HeaderName; 4] = [
    RETRY_AFTER,
    HeaderName::from_static("x-ratelimit-limit"),
    HeaderName::from_static("x-ratelimit-remaining"),
    HeaderName::from_static("x-ratelimit-reset"),
];
/// How long browsers remember that they may send a request, so that they do not ask before every one.
const PREFLIGHT_LIFETIME: Duration = Duration::from_mins(10);

/// Lets the sites that use the hub read its answers, and the console wherever it is.
pub fn cors(console: Console) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |origin: &HeaderValue, _: &Parts| {
            is_allowed(origin, &console)
        }))
        .allow_methods([Method::GET, Method::HEAD, Method::PUT, Method::POST, Method::DELETE, Method::PATCH])
        .allow_headers(AllowHeaders::mirror_request())
        .allow_credentials(true)
        .expose_headers(EXPOSED_HEADERS)
        .max_age(PREFLIGHT_LIFETIME)
}

fn is_allowed(origin: &HeaderValue, console: &Console) -> bool {
    let Some(origin) = origin.to_str().ok().and_then(|origin| Url::parse(origin).ok()) else {
        return false;
    };
    let Some(host) = origin.host_str() else {
        return false;
    };
    let is_owned = ALLOWED_DOMAINS.iter().any(|domain| {
        host.strip_suffix(domain)
            .is_some_and(|subdomain| subdomain.is_empty() || subdomain.ends_with('.'))
    });
    (is_owned && !is_separate_site(&origin)) || console.contains(&origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_owned_domains() {
        for origin in ["https://gumyo.net", "https://blog.gumyo.net", "http://a.b.hyns.dev:8080"] {
            assert!(is_allowed(&HeaderValue::from_static(origin), &Console::default()), "{origin}");
        }
        for origin in [
            "https://evilgumyo.net",
            "https://gumyo.net.evil.com",
            "https://trip.gumyo.net",
            "https://luck.gumyo.net",
            "http://localhost:3000",
            "null",
            "",
        ] {
            assert!(!is_allowed(&HeaderValue::from_static(origin), &Console::default()), "{origin}");
        }
    }

    #[test]
    fn allows_the_console_wherever_it_is() {
        let console = Console::new(Some("http://localhost:3400".parse().unwrap()));
        assert!(is_allowed(&HeaderValue::from_static("http://localhost:3400"), &console));
        assert!(is_allowed(&HeaderValue::from_static("https://blog.gumyo.net"), &console));
        for origin in ["http://localhost:3000", "https://localhost:3400", "http://localhost", "null"] {
            assert!(!is_allowed(&HeaderValue::from_static(origin), &console), "{origin}");
        }
    }
}
