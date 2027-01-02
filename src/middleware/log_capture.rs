use std::time::Instant;

use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue},
    middleware::Next,
    response::Response,
};
use sentry::{Hub, SentryFutureExt};
use serde_json::json;
use tracing::{Instrument, info_span};
use uuid::Uuid;

use super::isolate::Unrecorded;
use crate::{
    domain::Domain,
    error::ErrorReport,
    extract::{Actor, ForwardedFor},
    logs::{Logs, NewLogEvent, Severity},
    telemetry,
};

const CORRELATION_ID: &str = "x-correlation-id";
const LOG_API_PREFIX: &str = "/api/logs";
const MAX_CORRELATION_ID_LENGTH: usize = 36;
const MASK: &str = "[REDACTED]";
const CALENDAR_PREFIX: &str = "/api/calendar/";
const CALENDAR_RESOURCES: [&str; 4] = ["admin", "events", "groups", "subscription"];
const TOKEN_PREFIXES: [&str; 4] = [
    "/api/rbms/training/",
    "/api/rbms/fe/me/ai/training-charts/",
    "/caldav/",
    "/api/memo/app/manifest/",
];

/// Records every failed request in `log_events`. Whatever is logged meanwhile names the part of the server and the number of the
/// request, which the answer has as well.
pub async fn log_capture(State(logs): State<Logs>, ForwardedFor(client_ip): ForwardedFor, mut request: Request, next: Next) -> Response {
    let started_at = Instant::now();
    let actor = Actor::follow(&mut request);
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let service = Domain::of(&path).service();
    let request_id = correlation_id(request.headers()).unwrap_or_else(|| Uuid::new_v4().to_string());

    let span = info_span!("request", otel.kind = "server", service, %method, path = mask_token(&path), request_id);
    telemetry::follow_trace(&span, &request);
    let hub = Hub::new_from_top(Hub::current());
    hub.configure_scope(|scope| {
        scope.set_tag("service", &service);
        scope.set_tag("request_id", &request_id);
    });
    let mut response = next.run(request).instrument(span.clone()).bind_hub(hub).await;
    if let Ok(id) = HeaderValue::from_str(&request_id) {
        response.headers_mut().insert(CORRELATION_ID, id);
    }
    let status = response.status();
    telemetry::end_trace(&span, status);
    let is_failure = status.is_client_error() || status.is_server_error();
    if !is_failure || path.starts_with(LOG_API_PREFIX) || response.extensions().get::<Unrecorded>().is_some() {
        return response;
    }

    let report = response
        .extensions()
        .get()
        .cloned()
        .unwrap_or_else(|| ErrorReport::for_status(status));
    let severity = if status.is_server_error() {
        Severity::Error
    } else {
        Severity::Warn
    };
    let mut details = json!({
        "path": mask_token(&path),
        "method": method.as_str(),
        "status": status.as_u16(),
        "durationMs": started_at.elapsed().as_millis(),
    });
    if let Some(user_id) = actor.user_id() {
        details["userId"] = user_id.into();
    }
    let event = NewLogEvent {
        service,
        error_code: report.code.to_owned(),
        error_description: Some(report.description),
        severity: severity as i16,
        source: Some("server".to_owned()),
        correlation_id: Some(request_id),
        ingest_ip: client_ip,
        details: Some(details),
        ..NewLogEvent::default()
    };
    span.in_scope(|| logs.record_later(event));
    response
}

/// Whoever sends the request may choose its number, to find it in the records. One that cannot be stored is replaced, so that a
/// failure is still recorded.
fn correlation_id(headers: &HeaderMap) -> Option<String> {
    let id = headers.get(CORRELATION_ID)?.to_str().ok()?;
    (!id.is_empty() && id.len() <= MAX_CORRELATION_ID_LENGTH).then(|| id.to_owned())
}

/// Hides the credential in paths that carry one, such as calendar feeds.
pub(super) fn mask_token(path: &str) -> String {
    let is_feed = |rest: &str| {
        let segment = rest.split('/').next().unwrap_or_default();
        !segment.is_empty() && !CALENDAR_RESOURCES.contains(&segment)
    };
    let prefix = TOKEN_PREFIXES.into_iter().find(|prefix| path.starts_with(prefix)).or_else(|| {
        path.strip_prefix(CALENDAR_PREFIX)
            .filter(|rest| is_feed(rest))
            .map(|_| CALENDAR_PREFIX)
    });

    let Some(prefix) = prefix else {
        return path.to_owned();
    };
    let suffix = path[prefix.len()..]
        .split_once('/')
        .map_or(String::new(), |(_, rest)| format!("/{rest}"));
    format!("{prefix}{MASK}{suffix}")
}

#[cfg(test)]
mod tests {
    use axum::{Router, http::HeaderValue, middleware::from_fn_with_state, routing::get};
    use sentry::{Level, capture_message, test::with_captured_events};
    use tokio::runtime;

    use super::*;
    use crate::{AppState, testing::config};

    #[test]
    fn numbers_every_request() {
        let number = |value: &'static [u8]| {
            let headers = HeaderMap::from_iter([(
                axum::http::HeaderName::from_static(CORRELATION_ID),
                HeaderValue::from_bytes(value).unwrap(),
            )]);
            correlation_id(&headers)
        };
        assert_eq!(number(b"chosen").as_deref(), Some("chosen"));
        assert_eq!(number(&[b'a'; 36]).unwrap().len(), 36);
        for unusable in [&b""[..], &[b'a'; 37], "번호".as_bytes()] {
            assert_eq!(number(unusable), None);
        }
        assert_eq!(correlation_id(&HeaderMap::new()), None);
    }

    /// Requests take turns on the same threads, so what one of them says about itself must not reach the reports of another.
    #[test]
    fn reports_name_the_request_but_none_of_its_secrets() {
        let events = with_captured_events(|| {
            // Reports are only collected on this thread.
            let runtime = runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async {
                let state = AppState::new(config("mysql://root@127.0.0.1:1/none".to_owned())).unwrap();
                let handler = async || {
                    tokio::task::yield_now().await;
                    capture_message("trouble", Level::Error);
                };
                let router = Router::new()
                    .route("/{*path}", get(handler))
                    .layer(from_fn_with_state(state.clone(), log_capture))
                    .with_state(state);
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = format!("http://{}", listener.local_addr().unwrap());
                tokio::spawn(axum::serve(listener, router).into_future());
                let client = reqwest::Client::new();
                let ask = |path: &str, id: &str| {
                    let request = client.get(format!("{address}{path}?token=secret-query")).header(CORRELATION_ID, id);
                    request.header("cookie", "secret-cookie").bearer_auth("secret-key").send()
                };
                let (first, second) = tokio::join!(ask("/api/rbms/a", "1"), ask("/api/mail/b", "2"));
                assert_eq!(first.unwrap().headers()[CORRELATION_ID], "1");
                assert_eq!(second.unwrap().headers()[CORRELATION_ID], "2");
            });
        });
        let mut tags: Vec<_> = events
            .iter()
            .map(|event| (event.tags["request_id"].as_str(), event.tags["service"].as_str()))
            .collect();
        tags.sort_unstable();
        assert_eq!(tags, [("1", "b-hub-rbms"), ("2", "b-hub-mail")]);
        assert!(!format!("{events:?}").contains("secret"));
    }

    #[test]
    fn masks_only_credential_segments() {
        assert_eq!(mask_token("/caldav/secret/calendar/a.ics"), "/caldav/[REDACTED]/calendar/a.ics");
        assert_eq!(
            mask_token("/api/rbms/training/secret/chart.zip"),
            "/api/rbms/training/[REDACTED]/chart.zip"
        );
        for rest in ["", "/removal"] {
            let path = |id: &str| format!("/api/rbms/fe/me/ai/training-charts/{id}{rest}");
            assert_eq!(mask_token(&path("secret")), path(MASK));
        }
        assert_eq!(
            mask_token("/api/rbms/fe/me/ai/training-charts"),
            "/api/rbms/fe/me/ai/training-charts"
        );
        assert_eq!(mask_token("/api/calendar/secret.ics"), "/api/calendar/[REDACTED]");
        assert_eq!(mask_token("/api/calendar/events/1"), "/api/calendar/events/1");
        assert_eq!(mask_token("/api/calendar/admin/events"), "/api/calendar/admin/events");
        assert_eq!(mask_token("/api/blog/posts/1"), "/api/blog/posts/1");
    }
}
