use axum::{
    extract::State,
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, HOST},
    },
    response::{IntoResponse, Response},
};

use crate::{
    calendar::{Calendar, write_calendar},
    error::Result,
    extract::Id,
    filename,
    fingerprint::{etag, fingerprint, is_unchanged},
};

const DEFAULT_NAME: &str = "My Calendar";
const DEFAULT_DOMAIN: &str = "b-calendar";
const NEVER_STORE: HeaderValue = HeaderValue::from_static("no-cache, no-store, must-revalidate");
const ICS: HeaderValue = HeaderValue::from_static("text/calendar; charset=utf-8");

/// The domain under which a client reached this server, without the port.
pub fn requested_domain(headers: &HeaderMap) -> &str {
    let host = headers.get(HOST).and_then(|host| host.to_str().ok()).unwrap_or_default();
    host.split(':').next().filter(|domain| !domain.is_empty()).unwrap_or(DEFAULT_DOMAIN)
}

/// Leaves out the time at which a calendar was written.
fn without_stamps(ics: &str) -> String {
    let content: Vec<_> = ics.split("\r\n").filter(|line| !line.starts_with("DTSTAMP:")).collect();
    content.join("\r\n")
}

/// Names that cannot be written in a header as they are get escaped.
fn disposition(name: &str) -> HeaderValue {
    let file = format!("{}.ics", name.replace('"', ""));
    HeaderValue::from_str(&format!("attachment; filename=\"{file}\"")).unwrap_or_else(|_| filename::attachment(&file))
}

/// Serves a calendar to applications that subscribe to it by its secret address.
pub async fn feed(State(calendar): State<Calendar>, Id(token): Id<String>, headers: HeaderMap) -> Result<Response> {
    let subscription = calendar.authenticate_reader(token.trim_end_matches(".ics")).await?;
    let events = calendar.events(&subscription.user_id).await?;
    let name = subscription.name.as_deref().unwrap_or(DEFAULT_NAME);
    let ics = write_calendar(&events, name, requested_domain(&headers), &subscription.timezone);

    let fingerprint = fingerprint(without_stamps(&ics));
    let caching = [etag(&fingerprint), (CACHE_CONTROL, NEVER_STORE)];
    if is_unchanged(&headers, &fingerprint) {
        return Ok((StatusCode::NOT_MODIFIED, caching).into_response());
    }
    let content = [(CONTENT_TYPE, ICS), (CONTENT_DISPOSITION, disposition(name))];
    Ok((caching, content, ics).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_when_a_calendar_was_written() {
        let ics = |stamp| format!("BEGIN:VCALENDAR\r\nDTSTAMP:{stamp}\r\nEND:VCALENDAR");
        assert_eq!(without_stamps(&ics("1")), without_stamps(&ics("2")));
        assert_eq!(without_stamps("a\r\nb"), "a\r\nb");
    }

    #[test]
    fn escapes_only_unusual_names() {
        assert_eq!(disposition("My Calendar"), "attachment; filename=\"My Calendar.ics\"");
        assert_eq!(disposition("달\"력"), "attachment; filename=\"%EB%8B%AC%EB%A0%A5.ics\"");
    }

    #[test]
    fn drops_the_port_of_the_domain() {
        let headers = HeaderMap::from_iter([(HOST, HeaderValue::from_static("api.example.test:9999"))]);
        assert_eq!(requested_domain(&headers), "api.example.test");
        assert_eq!(requested_domain(&HeaderMap::new()), DEFAULT_DOMAIN);
    }
}
