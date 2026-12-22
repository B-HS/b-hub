use axum::http::{HeaderValue, Method, request::Parts};
use tower_http::cors::{AllowHeaders, AllowOrigin, CorsLayer};
use url::Url;

const ALLOWED_DOMAINS: [&str; 2] = ["gumyo.net", "hyns.dev"];

pub fn cors() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin: &HeaderValue, _: &Parts| is_allowed(origin)))
        .allow_methods([Method::GET, Method::HEAD, Method::PUT, Method::POST, Method::DELETE, Method::PATCH])
        .allow_headers(AllowHeaders::mirror_request())
        .allow_credentials(true)
}

fn is_allowed(origin: &HeaderValue) -> bool {
    let Some(origin) = origin.to_str().ok().and_then(|origin| Url::parse(origin).ok()) else {
        return false;
    };
    let Some(host) = origin.host_str() else {
        return false;
    };
    ALLOWED_DOMAINS.iter().any(|domain| {
        host.strip_suffix(domain)
            .is_some_and(|subdomain| subdomain.is_empty() || subdomain.ends_with('.'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_owned_domains() {
        for origin in ["https://gumyo.net", "https://blog.gumyo.net", "http://a.b.hyns.dev:8080"] {
            assert!(is_allowed(&HeaderValue::from_static(origin)), "{origin}");
        }
        for origin in [
            "https://evilgumyo.net",
            "https://gumyo.net.evil.com",
            "http://localhost:3000",
            "null",
            "",
        ] {
            assert!(!is_allowed(&HeaderValue::from_static(origin)), "{origin}");
        }
    }
}
