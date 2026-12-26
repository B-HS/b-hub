use std::{sync::Arc, time::Duration};

use axum::{
    body::HttpBody,
    extract::{Request, State},
    http::{HeaderMap, header::CONTENT_TYPE},
    middleware::Next,
    response::{IntoResponse, Response},
};
use moka::sync::Cache;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::timeout,
};

use crate::{error::AppError, extract::ForwardedFor, rate_limit::client_key};

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;
/// Bodies up to this size take no room. So many of them that they matter would keep the server from answering anyway.
const SMALL: usize = 64 * KIB;
/// How much the bodies of all requests may take together.
const ROOM: usize = 48 * MIB;
/// How much of it one client may take, so that nobody keeps the others from sending something.
const ROOM_OF_CLIENT: usize = 32 * MIB;
/// Files are collected in memory that doubles whenever it is full.
const GROWTH_OF_FILES: usize = 2;
/// The values of a JSON text take several times as much memory as the text.
const GROWTH_OF_TEXT: usize = 8;
/// How long a request waits for room. Nothing of its body is read meanwhile. Somebody who sends several files at once over a slow
/// connection waits for each of them.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });
/// When whoever was sent away may ask again.
const RETRY_AFTER: Duration = Duration::from_secs(3);
const MAX_TRACKED_CLIENTS: u64 = 10_000;
const FORM: &str = "multipart/form-data";

/// Room for the bodies of requests, which handlers keep in memory as a whole. Without a limit, a few dozen large ones at once would
/// take more memory than there is.
#[derive(Clone)]
pub struct BodyRoom {
    all: Arc<Semaphore>,
    clients: Cache<String, Arc<Semaphore>>,
}

type Place = [OwnedSemaphorePermit; 2];

impl Default for BodyRoom {
    fn default() -> Self {
        Self {
            all: room(ROOM),
            clients: Cache::builder()
                .max_capacity(MAX_TRACKED_CLIENTS)
                .time_to_idle(Duration::from_hours(1))
                .build(),
        }
    }
}

fn room(bytes: usize) -> Arc<Semaphore> {
    Arc::new(Semaphore::new(bytes / KIB))
}

/// How many KiB the body of a request may take while it is read, unless that is little. A body of unknown length counts as a large one.
fn size_of(request: &Request) -> Option<u32> {
    let length = request
        .body()
        .size_hint()
        .upper()
        .map_or(ROOM_OF_CLIENT, |length| usize::try_from(length).unwrap_or(ROOM_OF_CLIENT));
    let growth = if is_form(request.headers()) {
        GROWTH_OF_FILES
    } else {
        GROWTH_OF_TEXT
    };
    let size = length.saturating_mul(growth).min(ROOM_OF_CLIENT).div_ceil(KIB);
    (length > SMALL).then(|| u32::try_from(size).expect("the room is small"))
}

fn is_form(headers: &HeaderMap) -> bool {
    let content_type = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
    content_type.get(..FORM.len()).is_some_and(|start| start.eq_ignore_ascii_case(FORM))
}

impl BodyRoom {
    /// Waits for the room of the client first, so that a request that waits for it does not hold what others need.
    async fn take(&self, client: &str, size: u32) -> Place {
        let own = self.clients.get_with_by_ref(client, || room(ROOM_OF_CLIENT));
        [acquire(own, size).await, acquire(self.all.clone(), size).await]
    }
}

async fn acquire(room: Arc<Semaphore>, size: u32) -> OwnedSemaphorePermit {
    room.acquire_many_owned(size).await.expect("nothing closes this")
}

/// Lets requests with a large body in only while there is room for it. The room is free again when the request is answered.
pub async fn hold_body(State(room): State<BodyRoom>, request: Request, next: Next) -> Response {
    let Some(size) = size_of(&request) else {
        return next.run(request).await;
    };
    let client = client_key(ForwardedFor::from_headers(request.headers()).address());
    let Ok(_place) = timeout(PATIENCE, room.take(&client, size)).await else {
        tracing::warn!("there was no room for the body of a request");
        return AppError::ServiceUnavailable(RETRY_AFTER).into_response();
    };
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        http::{HeaderValue, Method, header::RETRY_AFTER},
    };
    use futures_util::{FutureExt, future::join_all};
    use serde_json::json;
    use tokio::{io::AsyncWriteExt, net::TcpStream, time::sleep};

    use super::*;
    use crate::testing::{Actor, Answer, TestServer};

    const LARGE: usize = 4 * MIB;

    #[test]
    fn counts_what_a_body_takes_in_memory() {
        let size = |length: usize, content_type: &str| {
            let mut request = Request::new(Body::from(vec![b' '; length]));
            request.headers_mut().insert(CONTENT_TYPE, content_type.parse().unwrap());
            size_of(&request)
        };
        for (length, content_type, expected) in [
            (0, "application/json", None),
            (SMALL, "application/json", None),
            (SMALL + 1, "application/json", Some(513)),
            (MIB, "application/json", Some(8 * 1024)),
            (5 * MIB, "application/json", Some(32 * 1024)),
            (MIB, "Multipart/Form-Data; boundary=a", Some(2 * 1024)),
            (25 * MIB, "multipart/form-data", Some(32 * 1024)),
        ] {
            assert_eq!(size(length, content_type), expected, "{length} {content_type}");
        }
        let endless = Body::from_stream(futures_util::stream::pending::<Result<Vec<u8>, std::io::Error>>());
        assert_eq!(size_of(&Request::new(endless)), Some(32 * 1024));
    }

    #[tokio::test]
    async fn leaves_room_for_other_clients() {
        let room = BodyRoom::default();
        let [most, rest] = [ROOM_OF_CLIENT, ROOM - ROOM_OF_CLIENT].map(|bytes| u32::try_from(bytes / KIB).unwrap());
        let place = room.take("a", most).await;
        assert!(room.take("a", 1).now_or_never().is_none());
        assert!(room.take("b", rest).now_or_never().is_some());
        drop(place);
        assert!(room.take("a", most).now_or_never().is_some());
    }

    /// Begins to send a large body, and never finishes it.
    async fn begin(server: &TestServer, client: &str, length: usize) -> TcpStream {
        let mut connection = TcpStream::connect(server.address).await.unwrap();
        let head = format!(
            "POST /api/auth/sign-in/social HTTP/1.1\r\nhost: hub\r\nx-forwarded-for: {client}\r\ncontent-type: application/json\r\ncontent-length: {length}\r\n\r\n{{"
        );
        connection.write_all(head.as_bytes()).await.unwrap();
        connection
    }

    async fn send(server: &TestServer, path: &str, length: usize) -> Answer {
        let headers = [
            ("content-type", HeaderValue::from_static("application/json")),
            ("x-forwarded-for", HeaderValue::from_static("203.0.113.3")),
        ];
        let headers = headers.into_iter().map(|(name, value)| (name.parse().unwrap(), value)).collect();
        server
            .request_with(Method::POST, Actor::Nobody, path, headers, vec![b' '; length])
            .await
    }

    async fn wait_for(server: &TestServer, free: usize) {
        let is_reached = async {
            while server.state.bodies.all.available_permits() != free {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(Duration::from_secs(20), is_reached).await.expect("the room changes soon");
    }

    #[tokio::test]
    async fn sends_large_bodies_away_while_there_is_no_room() {
        const PATHS: [&str; 3] = ["/api/auth/sign-in/social", "/api/trip/trips", "/api/iidx/records"];
        let server = TestServer::start("body_room").await;
        for app in ["trip", "iidx", "rbms"] {
            server.switch(app, "on").await;
        }
        let senders = [
            begin(&server, "203.0.113.1", LARGE).await,
            begin(&server, "203.0.113.2", LARGE / 2).await,
        ];
        wait_for(&server, 0).await;

        for answer in join_all(PATHS.map(|path| send(&server, path, LARGE))).await {
            assert_eq!(
                (answer.status.as_u16(), &answer.headers[RETRY_AFTER]),
                (503, &HeaderValue::from_static("3"))
            );
            assert_eq!(answer.body["error"]["code"], json!("SERVICE_UNAVAILABLE"));
        }
        // Small bodies need no room, and the game server has rooms of its own.
        for (path, length) in [(PATHS[0], 2), ("/api/rbms/auth/login", LARGE)] {
            assert_ne!(send(&server, path, length).await.status, 503, "{path}");
        }

        drop(senders);
        wait_for(&server, ROOM / KIB).await;
        assert_ne!(send(&server, PATHS[0], LARGE).await.status, 503);
        server.stop().await;
    }
}
