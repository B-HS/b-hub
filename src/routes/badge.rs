use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{RawQuery, Request, State},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::get,
};

use crate::{
    AppState,
    badge::{AvailableFonts, Badge, BadgeDescription, Badges, Defaults, Format},
    error::Result,
    extract::ForwardedFor,
    fingerprint::{etag, is_unchanged},
    rate_limit::{RateLimits, client_key},
};

/// The address describes the whole badge, so what it shows never changes.
const FOREVER: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
const PNG: HeaderValue = HeaderValue::from_static("image/png");
const SVG: HeaderValue = HeaderValue::from_static("image/svg+xml");
const CDN_CACHE_CONTROL: HeaderName = HeaderName::from_static("cdn-cache-control");
const X_CACHE: HeaderName = HeaderName::from_static("x-cache");

/// Serves `/badge`, and `/image` for the addresses of the former badge server.
pub fn router(state: &AppState) -> Router<AppState> {
    let limited = Router::new()
        .route("/badge/image", get(example))
        .route("/image", get(blank))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new().route("/badge/fonts", get(fonts)).merge(limited)
}

async fn limit(client: ForwardedFor, State(limits): State<Arc<RateLimits>>, request: Request, next: Next) -> Response {
    limits.badges.count(&client_key(client.address())).enforce(request, next).await
}

async fn example(State(badges): State<Badges>, RawQuery(query): RawQuery, headers: HeaderMap) -> Result<Response> {
    let description = BadgeDescription::from_query(&query.unwrap_or_default(), Defaults::Example)?;
    Ok(answer(badges.badge(description).await?, &headers))
}

async fn blank(State(badges): State<Badges>, RawQuery(query): RawQuery, headers: HeaderMap) -> Result<Response> {
    let description = BadgeDescription::from_query(&query.unwrap_or_default(), Defaults::Blank)?;
    Ok(answer(badges.badge(description).await?, &headers))
}

fn lifetime(badge: &Badge) -> HeaderValue {
    if badge.is_complete {
        return FOREVER;
    }
    let seconds = Badge::INCOMPLETE_LIFETIME.as_secs();
    HeaderValue::from_str(&format!("public, max-age={seconds}")).expect("numbers are valid header values")
}

fn answer(badge: Badge, headers: &HeaderMap) -> Response {
    let lifetime = lifetime(&badge);
    let caching = [
        etag(&badge.fingerprint),
        (X_CACHE, HeaderValue::from_static(if badge.is_cached { "HIT" } else { "MISS" })),
        (CACHE_CONTROL, lifetime.clone()),
        (CDN_CACHE_CONTROL, lifetime),
    ];
    if is_unchanged(headers, &badge.fingerprint) {
        return (StatusCode::NOT_MODIFIED, caching).into_response();
    }
    let content_type = match badge.format {
        Format::Png => PNG,
        Format::Svg => SVG,
    };
    (caching, [(CONTENT_TYPE, content_type)], badge.picture).into_response()
}

async fn fonts() -> Json<AvailableFonts> {
    Json(AvailableFonts::get())
}

#[cfg(test)]
mod tests {
    use axum::{
        body::to_bytes,
        http::header::{CONTENT_SECURITY_POLICY, ETAG, IF_NONE_MATCH},
    };
    use tokio::net::TcpListener;

    use super::*;
    use crate::{Config, config::AppConfigs};

    fn badge(is_complete: bool) -> Badge {
        Badge {
            picture: "picture".into(),
            format: Format::Png,
            fingerprint: "abc".into(),
            is_cached: false,
            is_complete,
        }
    }

    #[tokio::test]
    async fn tells_the_format_of_a_picture() {
        for (format, expected) in [(Format::Png, PNG), (Format::Svg, SVG)] {
            let response = answer(Badge { format, ..badge(true) }, &HeaderMap::new());
            assert_eq!(response.headers()[CONTENT_TYPE], expected);
            assert_eq!(to_bytes(response.into_body(), 100).await.unwrap(), "picture");
        }
    }

    /// Starts the whole server without a database, and returns the address of its interface.
    async fn started() -> String {
        let config = Config {
            port: 0,
            base_url: "https://api.example.test".parse().unwrap(),
            database_url: "mysql://root@127.0.0.1:1/none".to_owned(),
            auth_secret: "secret".to_owned(),
            cookie_domain: None,
            console_url: None,
            caldav_public_url: None,
            trusted_origins: Vec::new(),
            github: None,
            google: None,
            spotify: None,
            ai_encryption_key: None,
            mail_encryption_key: None,
            cron_secret: None,
            upload_server_secret: None,
            upload_server_url: String::new(),
            max_upload_bytes: 0,
            upload_directory: "/dev/null".into(),
            upload_disk_bytes: 0,
            trender_webhook_secret: None,
            google_drive_root_folder_id: String::new(),
            discord_webhook_url: None,
            kma_api_key: None,
            sentry_dsn: None,
            mongodb_uri: None,
            storage: None,
            storage_public_url: String::new(),
            font_directory: None,
            stand_in: Some("http://127.0.0.1:1".parse().unwrap()),
            domains_off: Vec::new(),
            apps: AppConfigs::default(),
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/api", listener.local_addr().unwrap());
        let router = crate::router(AppState::new(config).await.unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        address
    }

    /// Returns the width and height of a picture, and the format that it says it has.
    async fn picture(address: &str) -> Option<(u32, u32, String)> {
        let response = reqwest::get(address).await.unwrap();
        if response.status() != StatusCode::OK {
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{address}");
            return None;
        }
        assert_eq!(response.headers()[CACHE_CONTROL], FOREVER, "{address}");
        assert_eq!(
            response.headers()[CONTENT_SECURITY_POLICY],
            "default-src 'none'; img-src data:; style-src 'unsafe-inline'; frame-ancestors 'none'"
        );
        let format = response.headers()[CONTENT_TYPE].to_str().unwrap().to_owned();
        let content = response.bytes().await.unwrap();
        if let Ok(svg) = str::from_utf8(&content) {
            assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" width="250" height="50""#));
            return Some((250, 50, format));
        }
        let picture = image::load_from_memory(&content).unwrap();
        Some((picture.width(), picture.height(), format))
    }

    #[tokio::test]
    async fn answers_at_every_address() {
        let hub = started().await;
        for (path, expected) in [
            ("/badge/image", Some((800, 250, "image/png"))),
            ("/badge/image?width=250&height=50&text=", Some((250, 50, "image/png"))),
            ("/image", None),
            ("/image?width=250", None),
            ("/image?height=50", None),
            ("/image?width=250&height=50", Some((250, 50, "image/png"))),
            ("/image?width=250&height=50&scale=3", Some((750, 150, "image/png"))),
            ("/image?width=250&height=50&format=svg", Some((250, 50, "image/svg+xml"))),
            ("/image?width=250&height=50&textColor=nonsense", None),
        ] {
            let expected = expected.map(|(width, height, format)| (width, height, format.to_owned()));
            assert_eq!(picture(&format!("{hub}{path}")).await, expected, "{path}");
        }
        // Without a text there is only the icon, but the other address has an example.
        let content = async |path| reqwest::get(format!("{hub}{path}")).await.unwrap().bytes().await.unwrap();
        let blank = content("/image?width=250&height=50&icon=ts").await;
        assert_eq!(blank, content("/badge/image?width=250&height=50&icon=ts&text=").await);
        assert_ne!(blank, content("/badge/image?width=250&height=50&icon=ts").await);
    }

    #[tokio::test]
    async fn limits_every_client_on_its_own() {
        let hub = started().await;
        let client = reqwest::Client::new();
        let ask = async |client_address: &str, path: &str| {
            let request = client.get(format!("{hub}{path}")).header("x-forwarded-for", client_address);
            request.send().await.unwrap().status()
        };
        for request in 1..=300 {
            // Both addresses count together, and so do requests that are refused.
            let (path, expected) = match request % 3 {
                0 => ("/image", StatusCode::BAD_REQUEST),
                1 => ("/image?width=9&height=9", StatusCode::OK),
                _ => ("/badge/image?width=9&height=9&text=", StatusCode::OK),
            };
            assert_eq!(ask("203.0.113.1", path).await, expected, "{request}");
        }
        assert_eq!(ask("203.0.113.1", "/image?width=9&height=9").await, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(ask("203.0.113.1", "/badge/image").await, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(ask("203.0.113.2", "/image?width=9&height=9").await, StatusCode::OK);
    }

    #[test]
    fn lets_badges_that_are_not_complete_expire_soon() {
        for (is_complete, expected) in [(true, "public, max-age=31536000, immutable"), (false, "public, max-age=300")] {
            let response = answer(badge(is_complete), &HeaderMap::new());
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[CACHE_CONTROL], expected);
            assert_eq!(response.headers()[CDN_CACHE_CONTROL], expected);
        }
    }

    #[test]
    fn sends_nothing_that_a_client_already_has() {
        let etag = answer(badge(true), &HeaderMap::new()).headers()[ETAG].clone();
        let response = answer(badge(true), &HeaderMap::from_iter([(IF_NONE_MATCH, etag.clone())]));
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(response.headers()[ETAG], etag);
        assert!(response.headers().contains_key(CACHE_CONTROL));
        assert!(!response.headers().contains_key(CONTENT_TYPE));
    }
}
