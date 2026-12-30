//! A server with players, and requests the way the game and the pages send them.

use axum::{
    body::to_bytes,
    http::{
        HeaderMap, HeaderValue, Method,
        header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, ORIGIN},
        request::Parts,
    },
    response::IntoResponse,
};
use reqwest::redirect::Policy;
use serde_json::Value;
use sqlx::{MySqlPool, raw_sql};
use url::Url;

use super::{Rbms, RbmsConfig, address, ticket};
use crate::{config::AppConfigs, testing::TestServer};

const SEED: &str = include_str!("seed.sql");
pub const PUBLIC_URL: &str = "https://game.example.test";
pub const OWNER_TOKEN: &str = "rbms_compare-token-of-the-owner";
pub const FREE_TOKEN: &str = "rbms_token-of-the-free";
/// The password of `owner` and `admin`.
pub const PASSWORD: &str = "correct horse battery";
/// The password of `Kuro_neko`, who is linked to nobody.
pub const FREE_PASSWORD: &str = "비밀번호 1234";

pub use super::ticket::tests::read as read_ticket;

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Answer {
    pub fn code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or_default()
    }

    /// The session that the answer makes the browser remember.
    pub fn session(&self) -> String {
        session_of(&self.headers["set-cookie"])
    }
}

fn session_of(cookie: &HeaderValue) -> String {
    let value = cookie.to_str().unwrap().strip_prefix("__Host-rbms.session=").unwrap();
    value.split(';').next().unwrap().to_owned()
}

/// Reads what a handler would answer with.
pub async fn read(response: impl IntoResponse) -> Answer {
    let response = response.into_response();
    Answer {
        status: response.status().as_u16(),
        headers: response.headers().clone(),
        body: serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap(),
    }
}

/// A request to a path of this application.
#[derive(Clone)]
pub struct Request {
    method: Method,
    path: String,
    headers: HeaderMap,
    body: String,
}

impl Request {
    pub fn new(method: Method, path: &str) -> Self {
        Self {
            method,
            path: path.to_owned(),
            headers: HeaderMap::new(),
            body: String::new(),
        }
    }

    pub fn get(path: &str) -> Self {
        Self::new(Method::GET, path)
    }

    pub fn post(path: &str) -> Self {
        Self::new(Method::POST, path)
    }

    pub fn put(path: &str) -> Self {
        Self::new(Method::PUT, path)
    }

    pub fn patch(path: &str) -> Self {
        Self::new(Method::PATCH, path)
    }

    pub fn delete(path: &str) -> Self {
        Self::new(Method::DELETE, path)
    }

    pub fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.insert(name, HeaderValue::from_str(value).unwrap());
        self
    }

    /// Sends the token that the game keeps.
    pub fn token(self, token: &str) -> Self {
        self.header(AUTHORIZATION.as_str(), &format!("Bearer {token}"))
    }

    /// Sends the cookie of a page.
    pub fn session(self, token: &str) -> Self {
        self.header(COOKIE.as_str(), &format!("__Host-rbms.session={token}"))
    }

    /// Comes from a page of this application.
    pub fn on_page(self) -> Self {
        self.header(ORIGIN.as_str(), PUBLIC_URL)
    }

    pub fn of_client(self, address: &str) -> Self {
        self.header("x-forwarded-for", address)
    }

    /// The request without its body, for trying an extractor alone.
    pub fn parts(self) -> Parts {
        let mut request = axum::extract::Request::new(axum::body::Body::empty());
        *request.method_mut() = self.method;
        *request.headers_mut() = self.headers;
        request.into_parts().0
    }

    #[allow(clippy::needless_pass_by_value, reason = "callers write the body in place")]
    pub fn json(mut self, body: Value) -> Self {
        self.body = body.to_string();
        self.header(CONTENT_TYPE.as_str(), "application/json")
    }

    pub fn text(mut self, body: &str) -> Self {
        body.clone_into(&mut self.body);
        self
    }
}

pub struct GameServer {
    pub server: Box<TestServer>,
    client: reqwest::Client,
}

impl GameServer {
    /// Starts a server with players, on which this application is switched on.
    pub async fn start(name: &str) -> Self {
        let config = RbmsConfig {
            public_url: Some(PUBLIC_URL.parse().unwrap()),
            rules_version: Some("rules-1".to_owned()),
            ..ticket::tests::config("wss://match.example.test")
        };
        Box::pin(Self::start_with(name, config, None)).await
    }

    /// Starts a server that finds something else in the place of all other services. It can keep keys for some of them.
    pub async fn start_with_services(name: &str, stand_in: Url, ai_credential_keks: Option<String>) -> Self {
        let config = RbmsConfig {
            public_url: Some(PUBLIC_URL.parse().unwrap()),
            ai_credential_kek_current: ai_credential_keks.as_ref().map(|_| "v1".to_owned()),
            ai_credential_keks,
            ..RbmsConfig::default()
        };
        Box::pin(Self::start_with(name, config, Some(stand_in))).await
    }

    /// Starts a server on which nothing is set up.
    pub async fn start_unconfigured(name: &str) -> Self {
        Box::pin(Self::start_with(name, RbmsConfig::default(), None)).await
    }

    async fn start_with(name: &str, rbms: RbmsConfig, stand_in: Option<Url>) -> Self {
        let ai_encryption_key = rbms.ai_credential_keks.as_ref().map(|_| "only-for-tests".to_owned());
        let apps = AppConfigs {
            rbms: Ok(rbms),
            ..AppConfigs::default()
        };
        let server = TestServer::start_configured(name, |config| {
            config.apps = apps;
            config.ai_encryption_key = ai_encryption_key;
            config.stand_in = stand_in.or(config.stand_in.take());
        })
        .await;
        server.switch("rbms", "on").await;
        raw_sql(SEED).execute(&server.database).await.unwrap();
        // Users of the sample data have keys for language models already.
        raw_sql("DELETE FROM ai_providers").execute(&server.database).await.unwrap();
        Self {
            server: Box::new(server),
            client: reqwest::Client::builder().redirect(Policy::none()).build().unwrap(),
        }
    }

    pub fn rbms(&self) -> &Rbms {
        &self.server.state.apps.rbms
    }

    pub fn database(&self) -> &MySqlPool {
        &self.server.database
    }

    /// Signs somebody in to the pages as if they had sent the password of an account, and returns the session.
    pub async fn sign_in(&self, account_id: &str) -> String {
        let state = &self.server.state;
        let headers = HeaderMap::new();
        let created = state
            .site_sessions
            .create_for_account(address(state).unwrap(), account_id, &headers);
        session_of(&created.await.ok().unwrap())
    }

    pub async fn send(&self, request: &Request) -> Answer {
        self.send_streaming(request, request.body.clone().into()).await
    }

    /// Sends another body than that of the request, which may take its time.
    pub async fn send_streaming(&self, request: &Request, body: reqwest::Body) -> Answer {
        let url = format!("http://{}/api/rbms{}", self.server.address, request.path);
        let sent = self.client.request(request.method.clone(), url).headers(request.headers.clone());
        let response = sent.body(body).send().await.unwrap();
        let (status, headers) = (response.status().as_u16(), response.headers().clone());
        let body = response.bytes().await.unwrap();
        Answer {
            status,
            headers,
            body: if body.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&body).unwrap()
            },
        }
    }

    pub async fn stop(self) {
        Box::pin(self.server.stop()).await;
    }
}
