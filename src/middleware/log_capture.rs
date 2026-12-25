use std::time::Instant;

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
};
use serde_json::json;

use crate::{
    error::ErrorReport,
    extract::ForwardedFor,
    logs::{Logs, NewLogEvent, Severity},
};

const LOG_API_PREFIX: &str = "/api/logs";
const MASK: &str = "[REDACTED]";
const CALENDAR_PREFIX: &str = "/api/calendar/";
const CALENDAR_RESOURCES: [&str; 3] = ["events", "groups", "subscription"];
const TOKEN_PREFIXES: [&str; 2] = ["/api/spotify/playing/", "/caldav/"];

/// Records every failed request in `log_events`.
pub async fn log_capture(State(logs): State<Logs>, ForwardedFor(client_ip): ForwardedFor, request: Request, next: Next) -> Response {
    let started_at = Instant::now();
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let correlation_id = request
        .headers()
        .get("x-correlation-id")
        .and_then(|id| id.to_str().ok())
        .map(str::to_owned);

    let response = next.run(request).await;
    let status = response.status();
    if !(status.is_client_error() || status.is_server_error()) || path.starts_with(LOG_API_PREFIX) {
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
    let event = NewLogEvent {
        service: service_name(&path).to_owned(),
        error_code: report.code.to_owned(),
        error_description: Some(report.description),
        severity: severity as i16,
        source: Some("server".to_owned()),
        correlation_id,
        ingest_ip: client_ip,
        details: Some(json!({
            "path": mask_token(&path),
            "method": method.as_str(),
            "status": status.as_u16(),
            "durationMs": started_at.elapsed().as_millis(),
        })),
        ..NewLogEvent::default()
    };
    logs.record_later(event);
    response
}

fn service_name(path: &str) -> &'static str {
    let mut segments = path.split('/').skip(1);
    match (segments.next(), segments.next()) {
        (Some("api"), Some("weather")) => "b-hub-weather",
        (Some("api"), Some("mail")) => "b-hub-mail",
        (Some("api"), Some("spotify")) => "b-hub-spotify",
        (Some("api"), Some("calendar")) => "b-hub-calendar",
        (Some("api"), Some("drive")) => "b-hub-drive",
        (Some("api"), Some("blog")) => "b-hub-blog",
        (Some("api"), Some("resume")) => "b-hub-resume",
        (Some("api"), Some("badge" | "image")) => "b-hub-badge",
        (Some("api"), Some("auth")) => "b-hub-auth",
        (Some("api"), Some("ai")) => "b-hub-ai",
        (Some("caldav" | ".well-known"), _) => "b-hub-caldav",
        (Some("api"), _) => "b-hub-api",
        _ => "b-hub-web",
    }
}

/// Hides the credential in paths that carry one, such as calendar feeds.
fn mask_token(path: &str) -> String {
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
    use super::*;

    #[test]
    fn names_the_service_of_every_badge_address() {
        for path in ["/api/badge/image", "/api/badge/fonts", "/api/image"] {
            assert_eq!(service_name(path), "b-hub-badge", "{path}");
        }
        assert_eq!(service_name("/api/health"), "b-hub-api");
    }

    #[test]
    fn masks_only_credential_segments() {
        assert_eq!(mask_token("/caldav/secret/calendar/a.ics"), "/caldav/[REDACTED]/calendar/a.ics");
        assert_eq!(mask_token("/api/spotify/playing/secret"), "/api/spotify/playing/[REDACTED]");
        assert_eq!(mask_token("/api/calendar/secret.ics"), "/api/calendar/[REDACTED]");
        assert_eq!(mask_token("/api/calendar/events/1"), "/api/calendar/events/1");
        assert_eq!(mask_token("/api/blog/posts/1"), "/api/blog/posts/1");
    }
}
