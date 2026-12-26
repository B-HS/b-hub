//! A server that stands in for the services that answer questions.

use std::{
    collections::{BTreeMap, VecDeque},
    net::Ipv4Addr,
    sync::{Arc, Mutex, PoisonError},
};

use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, Method, StatusCode, Uri, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::json;
use tokio::{net::TcpListener, sync::Semaphore};
use url::Url;

/// The headers that the services look at.
const SENT_HEADERS: [&str; 5] = ["authorization", "x-api-key", "anthropic-version", "anthropic-beta", "content-type"];
const MANY: usize = 1000;

/// A request as the service would have got it.
#[derive(Clone, Debug, Serialize)]
pub struct Asked {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
}

struct Shared {
    asked: Mutex<Vec<Asked>>,
    /// What to say next to questions, and to those who want to know the models.
    answers: Mutex<VecDeque<(u16, String)>>,
    lists: Mutex<VecDeque<(u16, String)>>,
    /// Questions wait here, so that something else can happen in the meantime.
    gate: Semaphore,
}

pub struct StandIn {
    pub url: Url,
    shared: Arc<Shared>,
}

impl StandIn {
    pub async fn start() -> Self {
        let shared = Arc::new(Shared {
            asked: Mutex::default(),
            answers: Mutex::default(),
            lists: Mutex::default(),
            gate: Semaphore::new(MANY),
        });
        let service = {
            let shared = shared.clone();
            Router::new().fallback(async move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
                shared.answer(&method, &uri, &headers, &body).await
            })
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        tokio::spawn(axum::serve(listener, service).into_future());
        Self { url, shared }
    }

    /// Says what the next question gets. Without this, every question gets the usual answer.
    pub fn answer_next(&self, status: u16, body: impl Into<String>) {
        let mut answers = self.shared.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.push_back((status, body.into()));
    }

    /// Like [`Self::answer_next`] for the next request for the models.
    pub fn list_next(&self, status: u16, body: impl Into<String>) {
        let mut lists = self.shared.lists.lock().unwrap_or_else(PoisonError::into_inner);
        lists.push_back((status, body.into()));
    }

    /// Makes a model write this next.
    pub fn write_next(&self, text: &str) {
        self.answer_next(200, written(text));
    }

    /// Lets questions wait from now on.
    pub fn hold(&self) {
        self.shared.gate.forget_permits(MANY);
    }

    pub fn let_go(&self) {
        self.shared.gate.add_permits(MANY);
    }

    /// The requests since the last time.
    pub fn take_asked(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.shared.asked.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn count_questions(&self) -> usize {
        let asked = self.shared.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.iter().filter(|asked| asked.method == "POST").count()
    }
}

impl Shared {
    async fn answer(&self, method: &Method, uri: &Uri, headers: &HeaderMap, body: &Bytes) -> Response {
        let sent = SENT_HEADERS.iter().filter_map(|name| {
            let value = headers.get(*name)?;
            Some(((*name).to_owned(), String::from_utf8_lossy(value.as_bytes()).into_owned()))
        });
        let asked = Asked {
            method: method.to_string(),
            url: format!("https:/{uri}"),
            headers: sent.collect(),
            body: String::from_utf8(body.to_vec()).unwrap(),
        };
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).push(asked);
        if method == Method::POST {
            self.gate.acquire().await.unwrap().forget();
            self.gate.add_permits(1);
        }
        let answers = if method == Method::POST { &self.answers } else { &self.lists };
        let next = answers.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
        let (status, body) = next.unwrap_or_else(|| {
            let models = json!({ "data": [{ "id": "gpt-5" }, { "id": "gpt-4o" }] });
            (
                200,
                if method == Method::POST {
                    written("답")
                } else {
                    models.to_string()
                },
            )
        });
        (StatusCode::from_u16(status).unwrap(), [(CONTENT_TYPE, "application/json")], body).into_response()
    }
}

/// An answer of `OpenAI` with this text.
fn written(text: &str) -> String {
    let content = json!([{ "type": "output_text", "text": text, "annotations": [] }]);
    let message = json!({ "type": "message", "role": "assistant", "id": "message", "content": content });
    json!({ "output": [message], "usage": { "input_tokens": 3, "output_tokens": 4 } }).to_string()
}
