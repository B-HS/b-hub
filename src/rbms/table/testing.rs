//! A stand-in for the site that publishes the tables.

use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::{OriginalUri, State},
    http::{HeaderMap, StatusCode, header::LOCATION},
    response::{IntoResponse, Response},
};
use futures_util::stream;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use url::Url;

use crate::{
    ai::Keys,
    outbound::Outbound,
    rbms::{Rbms, RbmsConfig, testing::GameServer},
    services::Services,
};

pub const STELLA_HEADER: &str = "/stellabms.xyz/st/header.json";
pub const STELLA_DATA: &str = "/stellabms.xyz/st/score.json";
pub const SATELLITE_HEADER: &str = "/stellabms.xyz/sl/header.json";
pub const SATELLITE_DATA: &str = "/stellabms.xyz/sl/score.json";

#[derive(Clone)]
pub enum Published {
    Content(u16, Bytes),
    Redirect,
    /// Sends so many bytes without saying how many.
    Endless(usize),
    /// Breaks off in the middle.
    Broken,
}

#[derive(Clone)]
pub struct Publisher {
    files: Arc<Mutex<HashMap<&'static str, Published>>>,
    requests: Arc<Mutex<Vec<(String, HeaderMap)>>>,
    port: u16,
}

impl Publisher {
    /// Starts with both tables.
    pub async fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let publisher = Self {
            files: Arc::default(),
            requests: Arc::default(),
            port: listener.local_addr().unwrap().port(),
        };
        let router = Router::new().fallback(answer).with_state(publisher.clone());
        tokio::spawn(axum::serve(listener, router).into_future());
        publisher.publish(STELLA_HEADER, &stella_header());
        publisher.publish(STELLA_DATA, &entries(600));
        publisher.publish(
            SATELLITE_HEADER,
            &json!({ "name": "Satellite", "symbol": "sl", "data_url": "score.json" }),
        );
        publisher.publish(SATELLITE_DATA, &entries(700));
        publisher
    }

    pub fn publish(&self, path: &'static str, content: &Value) {
        self.answer_with(path, Published::Content(200, content.to_string().into()));
    }

    pub fn answer_with(&self, path: &'static str, answer: Published) {
        self.files.lock().unwrap().insert(path, answer);
    }

    /// Returns what was asked for since the last time.
    pub fn requests(&self) -> Vec<(String, HeaderMap)> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }

    pub fn paths(&self) -> Vec<String> {
        self.requests().into_iter().map(|(path, _)| path).collect()
    }

    /// Where a server finds this in the place of every other site.
    pub fn address(&self) -> Url {
        format!("http://127.0.0.1:{}", self.port).parse().unwrap()
    }

    /// The application with the database of a server, for which this is every other site.
    pub fn application(&self, server: &GameServer) -> Rbms {
        let state = &server.server.state;
        let services = Services {
            database: server.database().clone(),
            background: state.background.clone(),
            outbound: Outbound::new(Some(self.address())),
            logs: state.logs.clone(),
            ai_keys: Keys::new(server.database().clone(), None),
        };
        Rbms::new(services, RbmsConfig::default())
    }
}

async fn answer(State(publisher): State<Publisher>, OriginalUri(uri): OriginalUri, headers: HeaderMap) -> Response {
    let path = uri.to_string();
    let file = publisher.files.lock().unwrap().get(path.as_str()).cloned();
    publisher.requests.lock().unwrap().push((path, headers));
    match file {
        Some(Published::Content(status, content)) => (StatusCode::from_u16(status).unwrap(), content).into_response(),
        Some(Published::Redirect) => (StatusCode::FOUND, [(LOCATION, SATELLITE_HEADER)]).into_response(),
        Some(Published::Endless(length)) => {
            let chunk = Bytes::from(vec![b' '; 64 * 1024]);
            let chunks = (0..length.div_ceil(chunk.len())).map(move |_| Ok::<_, std::io::Error>(chunk.clone()));
            Body::from_stream(stream::iter(chunks)).into_response()
        }
        Some(Published::Broken) => {
            let chunks = [Ok(Bytes::from_static(b"[")), Err(std::io::Error::other("gone"))];
            Body::from_stream(stream::iter(chunks)).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn md5(number: usize) -> String {
    format!("{number:032x}")
}

pub fn stella_header() -> Value {
    json!({
        "name": "Stella", "symbol": "st", "data_url": "score.json",
        "course": [[{ "name": "Stella Skill Simulator 4th st0", "constraint": ["grade_mirror"], "md5": [md5(1), md5(2)] }]],
    })
}

/// The first charts of a table with thirteen levels.
pub fn entries(count: usize) -> Value {
    (1..=count).map(|number| entry(number, &(number % 13).to_string())).collect()
}

pub fn entry(number: usize, level: &str) -> Value {
    json!({
        "id": number, "md5": md5(number), "sha256": format!("{number:a>64x}"), "title": format!("title-{number}"),
        "artist": format!("artist-{number}"), "url": format!("https://example.test/{number}"), "url_diff": "", "level": level,
    })
}
