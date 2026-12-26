use std::time::Instant;

use axum::{
    extract::{OriginalUri, Request, State},
    http::{Method, header::USER_AGENT},
    middleware::Next,
    response::Response,
};

use super::log_capture::mask_token;
use crate::{
    domain::Domain,
    error::ErrorReport,
    extract::{Actor, ForwardedFor, header},
    logs::{Logs, NewRequest},
    time::Timestamp,
};

const MAX_METHOD_LENGTH: usize = 10;
const MAX_PATH_LENGTH: usize = 500;
const MAX_USER_AGENT_LENGTH: usize = 512;

/// Records the requests to the API in `api_request_log`, with what they were answered.
pub async fn request_log(
    State(logs): State<Logs>,
    OriginalUri(uri): OriginalUri,
    client: ForwardedFor,
    mut request: Request,
    next: Next,
) -> Response {
    if !is_recorded(request.method(), uri.path()) {
        return next.run(request).await;
    }
    let (started_at, created_at) = (Instant::now(), Timestamp::now());
    let actor = Actor::follow(&mut request);
    let method = shorten(request.method().as_str(), MAX_METHOD_LENGTH);
    let user_agent = header(request.headers(), USER_AGENT.as_str()).map(|agent| shorten(agent, MAX_USER_AGENT_LENGTH));

    let response = next.run(request).await;
    let status = response.status();
    let is_failure = status.is_client_error() || status.is_server_error();
    let report = || {
        response
            .extensions()
            .get()
            .cloned()
            .unwrap_or_else(|| ErrorReport::for_status(status))
    };
    logs.record_request(NewRequest {
        service: Domain::of(uri.path()).service(),
        method,
        path: shorten(&mask_token(uri.path()), MAX_PATH_LENGTH),
        status: status.as_u16(),
        user_id: actor.user_id().map(str::to_owned),
        ip: client.0.is_some().then(|| client.address().to_owned()),
        user_agent,
        duration_ms: started_at.elapsed().as_millis().try_into().unwrap_or(i32::MAX),
        error_code: is_failure.then(|| report().code),
        created_at,
    });
    response
}

/// Devices and monitors send some requests all the time. Nobody would find anything else between them.
fn is_recorded(method: &Method, path: &str) -> bool {
    let segments: Vec<_> = path.split('/').filter(|segment| !segment.is_empty()).collect();
    match segments[..] {
        ["api", "health", ..]
        | ["api", "jobs", _, _]
        | ["api", "logs", "batch"]
        | ["api", "metrics", "ingest", ..]
        | ["api", "spotify", "playing", ..]
        | ["api", "lazy" | "rbms", "health"]
        | ["api", "rbms", "version"]
        | ["api", "iidx", "files", ..] => false,
        ["api", "logs"] => *method != Method::POST,
        _ => true,
    }
}

/// Clients choose these texts. One that does not fit would keep all others from being stored with it.
fn shorten(text: &str, length: usize) -> String {
    text.chars().take(length).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_what_devices_send_all_the_time() {
        for (method, path) in [
            (Method::GET, "/api/health"),
            (Method::HEAD, "/api/health"),
            (Method::GET, "/api/health/ready"),
            (Method::GET, "/api/rbms/health"),
            (Method::GET, "/api/rbms/version"),
            (Method::GET, "/api/lazy/health"),
            (Method::POST, "/api/jobs/drive/evict-r2"),
            (Method::GET, "/api/iidx/files/avatars/a.webp"),
            (Method::POST, "/api/logs"),
            (Method::POST, "/api/logs/"),
            (Method::POST, "/api/logs/batch"),
            (Method::POST, "/api/metrics/ingest"),
            (Method::POST, "/api/metrics/ingest/batch"),
            (Method::GET, "/api/spotify/playing/token"),
            (Method::GET, "/api/spotify/playing/token/widget"),
        ] {
            assert!(!is_recorded(&method, path), "{method} {path}");
        }
        for (method, path) in [
            (Method::GET, "/api/logs"),
            (Method::GET, "/api/logs/1"),
            (Method::POST, "/api/logs/resolve"),
            (Method::GET, "/api/metrics/tokens"),
            (Method::GET, "/api/spotify/now-playing"),
            (Method::GET, "/api/healthy"),
            (Method::GET, "/api/rbms/players/a"),
            (Method::GET, "/api/luck/health"),
            (Method::GET, "/api/jobs"),
            (Method::GET, "/api/blog/posts"),
            (Method::POST, "/api/auth/sign-out"),
        ] {
            assert!(is_recorded(&method, path), "{method} {path}");
        }
    }

    #[test]
    fn keeps_as_much_as_can_be_stored() {
        assert_eq!(shorten("PROPFIND", MAX_METHOD_LENGTH), "PROPFIND");
        assert_eq!(shorten(&"가".repeat(501), MAX_PATH_LENGTH).chars().count(), MAX_PATH_LENGTH);
        let path = mask_token(&format!("/api/calendar/{}.ics", "secret".repeat(100)));
        assert_eq!(shorten(&path, MAX_PATH_LENGTH), "/api/calendar/[REDACTED]");
    }
}
