use axum::{
    Router,
    extract::{Path, Query, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{ALLOW, AUTHORIZATION, CONTENT_TYPE, ETAG, LOCATION, WWW_AUTHENTICATE},
    },
    response::{IntoResponse, Response},
    routing::{MethodRouter, any, get},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use percent_encoding::{percent_decode_str, utf8_percent_encode};
use serde::Deserialize;

use super::calendar::requested_domain;
use crate::{
    AppState,
    calendar::{
        Calendar, CalendarEvent, ParsedEvent, Subscription,
        dav::{Multistatus, Properties, Report},
        free_busy_calendar, parse_time, write_calendar,
    },
    error::{AppError, Result},
    uri::COMPONENT,
};

const MAX_ICS_BYTES: usize = 1024 * 1024;
const DEFAULT_COLLECTION: &str = "default";
const DEFAULT_NAME: &str = "My Calendar";
const EVENT_CALENDAR_NAME: &str = "Calendar";
const XML: HeaderValue = HeaderValue::from_static("application/xml; charset=utf-8");
const ICS: HeaderValue = HeaderValue::from_static("text/calendar; charset=utf-8");
const ALLOWED: HeaderValue = HeaderValue::from_static("OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, PROPPATCH, REPORT, MKCALENDAR");
const HOME_CLASSES: HeaderValue = HeaderValue::from_static("1, 2, 3, calendar-access");
const COLLECTION_CLASSES: HeaderValue = HeaderValue::from_static("1, 2, calendar-access");
const DAV: &str = "dav";

/// Properties that clients get when they do not name any.
const HOME_PROPERTIES: [&str; 7] = [
    "resourcetype",
    "current-user-principal",
    "displayname",
    "calendar-home-set",
    "getctag",
    "supported-calendar-component-set",
    "current-user-privilege-set",
];
const COLLECTION_PROPERTIES: [&str; 6] = [
    "resourcetype",
    "displayname",
    "getctag",
    "supported-calendar-component-set",
    "current-user-privilege-set",
    "sync-token",
];

/// Serves calendars to applications such as those on phones. The secret in the address takes the place of a session.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/caldav/{token}", any(home))
        .route("/caldav/{token}/", any(home))
        .route("/caldav/{token}/default", any(collection))
        .route("/caldav/{token}/default/", any(collection))
        .route("/caldav/{token}/default/{file}", any(event))
        .route("/caldav/{token}/{file}", any(event))
        .route("/caldav/{token}/{file}/", any(event))
        .route("/.well-known/caldav", get(discover).fallback(discover_unless_other))
        .route("/.well-known/caldav/", get(discover).fallback(discover_unless_other))
        .route("/principals/", discovery())
        .route("/principals/{*path}", discovery())
        .route("/calendar/dav/{*path}", discovery())
}

/// Answers clients that look for their calendar at addresses other servers use.
pub fn discovery() -> MethodRouter<AppState> {
    MethodRouter::new().fallback(discover_unless_other)
}

/// The calendar under one of its two addresses.
#[derive(Clone, Copy)]
struct Collection<'a> {
    token: &'a str,
    is_default: bool,
}

impl Collection<'_> {
    fn address(self) -> String {
        if self.is_default {
            format!("/caldav/{}/{DEFAULT_COLLECTION}/", self.token)
        } else {
            self.home()
        }
    }

    fn home(self) -> String {
        format!("/caldav/{}/", self.token)
    }

    fn event(self, uid: &str) -> String {
        format!("{}{}.ics", self.address(), uid.split('@').next().unwrap_or_default())
    }
}

fn multistatus(xml: String) -> Response {
    (StatusCode::MULTI_STATUS, [(CONTENT_TYPE, XML)], xml).into_response()
}

fn etag(event: &CalendarEvent) -> HeaderValue {
    let printable: String = event.etag().chars().filter(char::is_ascii_graphic).collect();
    HeaderValue::from_str(&format!("\"{printable}\"")).expect("printable characters are valid")
}

fn options() -> Response {
    [(DAV, HOME_CLASSES), (ALLOW.as_str(), ALLOWED)].into_response()
}

async fn home(
    State(calendar): State<Calendar>,
    Path(token): Path<String>,
    method: Method,
    headers: HeaderMap,
    body: String,
) -> Result<Response> {
    let collection = Collection {
        token: &token,
        is_default: false,
    };
    serve_collection(&calendar, collection, &method, &headers, &body).await
}

async fn collection(
    State(calendar): State<Calendar>,
    Path(token): Path<String>,
    method: Method,
    headers: HeaderMap,
    body: String,
) -> Result<Response> {
    let collection = Collection {
        token: &token,
        is_default: true,
    };
    serve_collection(&calendar, collection, &method, &headers, &body).await
}

async fn serve_collection(
    calendar: &Calendar,
    collection: Collection<'_>,
    method: &Method,
    headers: &HeaderMap,
    body: &str,
) -> Result<Response> {
    match method.as_str() {
        "OPTIONS" => return Ok(options()),
        "PROPPATCH" => return Ok(multistatus(Multistatus::accepted(&collection.address()))),
        "MKCALENDAR" => return Ok(StatusCode::CREATED.into_response()),
        "GET" | "HEAD" | "PROPFIND" | "REPORT" => {}
        _ => return Err(AppError::NotFound),
    }
    let subscription = calendar.authenticate(collection.token).await?;
    let domain = requested_domain(headers);
    match method.as_str() {
        "PROPFIND" => {
            let includes_events = headers.get("depth").is_some_and(|depth| depth == "1");
            describe(calendar, collection, &subscription, &Properties::parse(body), includes_events).await
        }
        "REPORT" => report(calendar, collection, &subscription, Report::parse(body), domain).await,
        _ => {
            let events = calendar.events(&subscription.user_id).await?;
            let name = subscription.name.as_deref().unwrap_or(DEFAULT_NAME);
            let ics = write_calendar(&events, name, domain, &subscription.timezone);
            let headers = [(CONTENT_TYPE.as_str(), ICS), (DAV, HOME_CLASSES), (ALLOW.as_str(), ALLOWED)];
            Ok((headers, ics).into_response())
        }
    }
}

async fn describe(
    calendar: &Calendar,
    collection: Collection<'_>,
    subscription: &Subscription,
    requested: &Properties,
    includes_events: bool,
) -> Result<Response> {
    let names: Vec<&str> = match requested {
        Properties::Named(names) => names.iter().map(String::as_str).collect(),
        Properties::All if collection.is_default => COLLECTION_PROPERTIES.to_vec(),
        Properties::All => HOME_PROPERTIES.to_vec(),
    };
    let mut answer = Multistatus::default();
    answer.calendar(&collection.address(), names, subscription, &collection.home());
    if includes_events {
        for event in calendar.events(&subscription.user_id).await? {
            answer.event(&collection.event(&event.uid), &event);
        }
    }
    let classes = if collection.is_default { COLLECTION_CLASSES } else { HOME_CLASSES };
    Ok(([(DAV, classes)], multistatus(answer.finish())).into_response())
}

async fn report(
    calendar: &Calendar,
    collection: Collection<'_>,
    subscription: &Subscription,
    report: Report,
    domain: &str,
) -> Result<Response> {
    let user_id = &subscription.user_id;
    let write = |event: &CalendarEvent| write_calendar(std::slice::from_ref(event), EVENT_CALENDAR_NAME, domain, &subscription.timezone);
    let mut answer = Multistatus::default();
    match report {
        Report::Events(addresses) => {
            let uids: Vec<String> = addresses.iter().map(|address| uid_of(address)).collect();
            let events = calendar
                .events_by_uid(user_id, &uids.iter().map(String::as_str).collect::<Vec<_>>())
                .await?;
            for (address, uid) in addresses.iter().zip(&uids) {
                let exact = events.iter().find(|event| event.uid == *uid);
                match exact.or_else(|| events.iter().find(|event| event.short_uid() == uid)) {
                    Some(event) => answer.event_data(address, event, &write(event)),
                    None => answer.not_found(address),
                }
            }
        }
        Report::AllEvents => {
            for event in calendar.events(user_id).await? {
                answer.event_data(&collection.event(&event.uid), &event, &write(&event));
            }
        }
        Report::Changes(since) => {
            let changes = calendar.changes_since(user_id, since.as_deref()).await?;
            for event in &changes.changed {
                answer.event(&collection.event(&event.uid), event);
            }
            for uid in &changes.deleted {
                answer.not_found(&collection.event(uid));
            }
            answer.sync_token(&subscription.ctag);
        }
        Report::BusyTimes { from, to } => {
            let parse = |time: &str| {
                parse_time(time, &subscription.timezone)
                    .ok_or_else(|| AppError::ValidationError(format!("{time} is not an iCalendar time")))
            };
            let (from, to) = (parse(&from)?, parse(&to)?);
            let periods = calendar.busy_times(user_id, from, to).await?;
            return Ok(([(CONTENT_TYPE, ICS)], free_busy_calendar(&periods, from, to)).into_response());
        }
        Report::MissingTimeRange => return Ok((StatusCode::BAD_REQUEST, "Missing time-range").into_response()),
        Report::Unknown => return Ok((StatusCode::BAD_REQUEST, "Unknown report type").into_response()),
    }
    Ok(multistatus(answer.finish()))
}

/// The identifier of the event at an address, which clients escape in different ways.
fn uid_of(address: &str) -> String {
    let file = address.rsplit('/').next().unwrap_or_default();
    let file = percent_decode_str(file).decode_utf8_lossy();
    let uid = file.trim_end_matches(".ics");
    uid.split('@').next().unwrap_or_default().to_owned()
}

async fn event(
    State(calendar): State<Calendar>,
    Path((token, file)): Path<(String, String)>,
    method: Method,
    headers: HeaderMap,
    body: String,
) -> Result<Response> {
    match method.as_str() {
        "OPTIONS" => return Ok(options()),
        "PROPPATCH" => return Ok(multistatus(Multistatus::accepted(&format!("/caldav/{token}/{file}")))),
        "MKCALENDAR" => return Ok(StatusCode::CREATED.into_response()),
        "GET" | "HEAD" | "PUT" | "DELETE" => {}
        _ => return Err(AppError::NotFound),
    }
    let subscription = calendar.authenticate(&token).await?;
    let user_id = &subscription.user_id;
    let uid = uid_of(&file);
    match method.as_str() {
        "PUT" => {
            if body.len() > MAX_ICS_BYTES {
                return Err(AppError::CalendarIcsTooLarge);
            }
            let parsed = ParsedEvent::parse(&body, &subscription.timezone).ok_or(AppError::CalendarIcsParseFailed)?;
            let uid = parsed.uid.split('@').next().unwrap_or_default();
            let (event, is_new) = calendar.put_event(user_id, uid, parsed.content).await?;
            let status = if is_new { StatusCode::CREATED } else { StatusCode::NO_CONTENT };
            Ok((status, [(ETAG, etag(&event))]).into_response())
        }
        "DELETE" => {
            calendar.delete_event(user_id, &uid).await?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        _ => {
            let event = calendar.event(user_id, &uid).await?;
            let ics = write_calendar(
                std::slice::from_ref(&event),
                EVENT_CALENDAR_NAME,
                requested_domain(&headers),
                &subscription.timezone,
            );
            Ok(([(CONTENT_TYPE, ICS), (ETAG, etag(&event))], ics).into_response())
        }
    }
}

#[derive(Deserialize)]
struct Discovery {
    token: Option<String>,
}

/// Clients that only know the domain send the secret as the password.
fn password(headers: &HeaderMap) -> Option<String> {
    let encoded = headers.get(AUTHORIZATION)?.to_str().ok()?.strip_prefix("Basic ")?;
    let decoded = String::from_utf8(BASE64_STANDARD.decode(encoded).ok()?).ok()?;
    decoded.split_once(':').map(|(_, password)| password.to_owned())
}

/// Leads a client to its calendar.
async fn discover(Query(Discovery { token }): Query<Discovery>, headers: HeaderMap) -> Response {
    let token = token.filter(|token| !token.is_empty()).or_else(|| password(&headers));
    match token {
        Some(token) => {
            let address = format!("/caldav/{}/", utf8_percent_encode(&token, COMPONENT));
            (StatusCode::MOVED_PERMANENTLY, [(LOCATION, address)]).into_response()
        }
        None => (
            StatusCode::UNAUTHORIZED,
            [(WWW_AUTHENTICATE, "Basic realm=\"CalDAV\"")],
            "Unauthorized",
        )
            .into_response(),
    }
}

async fn discover_unless_other(method: Method, query: Query<Discovery>, headers: HeaderMap) -> Response {
    if method.as_str() == "PROPFIND" {
        discover(query, headers).await
    } else {
        AppError::NotFound.into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_identifier_in_addresses() {
        for address in [
            "/caldav/t/abc.ics",
            "abc@b-calendar.ics",
            "/caldav/t/default/abc%40b-calendar.ics",
            "abc",
        ] {
            assert_eq!(uid_of(address), "abc", "{address}");
        }
    }

    #[test]
    fn reads_the_password() {
        let headers = HeaderMap::from_iter([(AUTHORIZATION, HeaderValue::from_static("Basic dXNlcjpzZTpjcmV0"))]);
        assert_eq!(password(&headers).as_deref(), Some("se:cret"));
        assert_eq!(password(&HeaderMap::new()), None);
    }
}
