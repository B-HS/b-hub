//! A server with accounts, and requests the way the pages send them.

use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use axum::{
    Router,
    body::{Bytes, to_bytes},
    extract::{DefaultBodyLimit, FromRequestParts, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode, Uri,
        header::{CONTENT_TYPE, COOKIE, ORIGIN},
        request::Parts,
    },
    response::{IntoResponse, Response},
};
use reqwest::redirect::Policy;
use serde_json::Value;
use sqlx::{AssertSqlSafe, MySqlPool, query_scalar, raw_sql};
use tokio::net::TcpListener;
use url::Url;

use super::{Iidx, IidxConfig};
use crate::{
    AppState,
    config::AppConfigs,
    site::{Site, SiteAddress},
    storage::StorageConfig,
    testing::TestServer,
};

const SEED: &str = include_str!("seed.sql");
const PUBLIC_URL: &str = "https://iidx.example.test";
const BOUNDARY: &str = "----boundary";
/// A browser extension that may hand records over itself.
pub const EXTENSION: &str = "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The account of `compare-user-normal`.
pub const OWNER: &str = "0a000000-0000-4000-8000-000000000001";
/// An account that is linked to nobody.
pub const FREE: &str = "0a000000-0000-4000-8000-000000000002";
/// The account of `compare-user-admin`.
pub const ADMIN: &str = "0a000000-0000-4000-8000-000000000003";
/// An account that nobody can sign in to, linked to nobody.
pub const SOCIAL: &str = "0a000000-0000-4000-8000-000000000004";
/// The password of the accounts that are linked.
pub const PASSWORD: &str = "correct horse battery";
pub const FREE_PASSWORD: &str = "비밀번호 1234";

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Answer {
    /// The code of a failure, in the envelope of the application or in that of better-auth.
    pub fn code(&self) -> &str {
        let error = self.body.get("error").unwrap_or(&self.body);
        error["code"].as_str().unwrap_or_default()
    }

    /// The session that the answer makes the browser remember.
    pub fn session(&self) -> String {
        session_of(&self.headers["set-cookie"])
    }
}

fn session_of(cookie: &HeaderValue) -> String {
    let value = cookie.to_str().unwrap().strip_prefix("__Host-iidx.session=").unwrap();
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
#[derive(Clone, Debug)]
pub struct Request {
    method: Method,
    path: String,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Request {
    pub fn new(method: Method, path: &str) -> Self {
        Self {
            method,
            path: path.to_owned(),
            headers: HeaderMap::new(),
            body: Vec::new(),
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

    /// Sends the cookie of a page.
    pub fn session(self, token: &str) -> Self {
        self.header(COOKIE.as_str(), &format!("__Host-iidx.session={token}"))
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
        self.body = body.to_string().into_bytes();
        self.header(CONTENT_TYPE.as_str(), "application/json")
    }

    pub fn text(mut self, body: &str) -> Self {
        body.as_bytes().clone_into(&mut self.body);
        self
    }

    /// Sends a form with fields that have a name, the name of a file if they are one, and their content.
    pub fn form(mut self, fields: &[(&str, Option<&str>, &[u8])]) -> Self {
        self.body.clear();
        for (name, file, content) in fields {
            let file = file.map_or_else(String::new, |file| format!("; filename=\"{file}\"\r\ncontent-type: text/html"));
            self.body
                .extend(format!("--{BOUNDARY}\r\ncontent-disposition: form-data; name=\"{name}\"{file}\r\n\r\n").as_bytes());
            self.body.extend(*content);
            self.body.extend(b"\r\n");
        }
        self.body.extend(format!("--{BOUNDARY}--\r\n").as_bytes());
        self.header(CONTENT_TYPE.as_str(), &format!("multipart/form-data; boundary={BOUNDARY}"))
    }
}

/// A storage on this machine. It answers with success about everything that it is asked to delete.
#[derive(Clone, Default)]
pub struct FakeStorage {
    deleted: Arc<Mutex<Vec<String>>>,
    /// The type and the content of each object.
    objects: Arc<Mutex<BTreeMap<String, (String, Bytes)>>>,
    is_down: Arc<AtomicBool>,
    /// What it cannot delete.
    broken: Option<&'static str>,
}

impl FakeStorage {
    pub fn breaking(key: &'static str) -> Self {
        Self {
            broken: Some(key),
            ..Self::default()
        }
    }

    pub async fn start(&self) -> StorageConfig {
        let answer = |State(storage): State<Self>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes| async move {
            storage.answer(&method, &uri, &headers, body)
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let router = Router::new()
            .fallback(answer)
            .layer(DefaultBodyLimit::disable())
            .with_state(self.clone());
        tokio::spawn(axum::serve(listener, router).into_future());
        StorageConfig {
            endpoint,
            access_key_id: "id".to_owned(),
            secret_access_key: "secret".to_owned(),
            bucket: "pictures".to_owned(),
        }
    }

    fn answer(&self, method: &Method, uri: &Uri, headers: &HeaderMap, body: Bytes) -> Response {
        let path = percent_encoding::percent_decode_str(uri.path()).decode_utf8().unwrap();
        let key = path.strip_prefix("/pictures/").unwrap().to_owned();
        if self.broken == Some(key.as_str()) || self.is_down.load(Ordering::Relaxed) {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        let mut objects = self.objects.lock().unwrap();
        match *method {
            Method::PUT => {
                let content_type = headers[CONTENT_TYPE].to_str().unwrap().to_owned();
                let body = match headers.get("x-amz-copy-source") {
                    None => body,
                    Some(source) => {
                        let source = percent_encoding::percent_decode(source.as_bytes()).decode_utf8().unwrap();
                        match objects.get(source.strip_prefix("/pictures/").unwrap()) {
                            Some((_, content)) => content.clone(),
                            None => return StatusCode::NOT_FOUND.into_response(),
                        }
                    }
                };
                objects.insert(key, (content_type, body));
                StatusCode::OK.into_response()
            }
            Method::DELETE => {
                objects.remove(&key);
                self.deleted.lock().unwrap().push(key);
                StatusCode::NO_CONTENT.into_response()
            }
            _ => match objects.get(&key) {
                Some((_, content)) => ([(CONTENT_TYPE, "text/html")], content.clone()).into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            },
        }
    }

    /// Lets every request fail, or none of them anymore.
    pub fn set_down(&self, is_down: bool) {
        self.is_down.store(is_down, Ordering::Relaxed);
    }

    /// Stores something without a request.
    pub fn put(&self, key: &str, content_type: &str, content: impl Into<Bytes>) {
        let object = (content_type.to_owned(), content.into());
        self.objects.lock().unwrap().insert(key.to_owned(), object);
    }

    /// The keys, types and contents of what is stored.
    pub fn stored(&self) -> Vec<(String, String, Bytes)> {
        let objects = self.objects.lock().unwrap();
        objects
            .iter()
            .map(|(key, (content_type, content))| (key.clone(), content_type.clone(), content.clone()))
            .collect()
    }

    pub fn deleted(&self) -> Vec<String> {
        let mut deleted = self.deleted.lock().unwrap().clone();
        deleted.sort_unstable();
        deleted
    }
}

/// The files of the account in `COMMUNITY`: a picture of the profile, one of a post, and one that a post of somebody else shows too.
pub const AVATAR: &str = "avatar/00000000-0000-4000-8000-000000000001.png";
pub const OWN_PICTURE: &str = "board/00000000-0000-4000-8000-000000000002.png";
pub const SHARED_PICTURE: &str = "board/00000000-0000-4000-8000-000000000003.png";

/// Gives an account everything that one can have. Somebody else has a post with three comments, one of which belongs to the account.
pub async fn fill(database: &MySqlPool, account_id: &str) {
    let statements = include_str!("community.sql").replace("{account}", account_id);
    raw_sql(AssertSqlSafe(statements)).execute(database).await.unwrap();
}

/// How many rows belong to an account, and what the post of somebody else says about its comments.
pub async fn belongings(database: &MySqlPool, account_id: &str) -> (i64, i32) {
    let mut count = 0;
    for (table, column) in [
        ("profile", "account_id"),
        ("record", "account_id"),
        ("record_history", "account_id"),
        ("record_revision", "account_id"),
        ("import", "account_id"),
        ("display_preference", "account_id"),
        ("post", "author_id"),
        ("comment", "author_id"),
        ("file", "owner_id"),
        ("follow", "follower_id"),
        ("follow", "followee_id"),
        ("block", "blocker_id"),
        ("block", "blocked_id"),
    ] {
        let rows = format!("SELECT COUNT(*) FROM iidx_{table} WHERE {column} = ?");
        let rows: i64 = query_scalar(AssertSqlSafe(rows))
            .bind(account_id)
            .fetch_one(database)
            .await
            .unwrap();
        count += rows;
    }
    let comments = query_scalar("SELECT comment_count FROM iidx_post WHERE id = 'post-of-another'");
    (count, comments.fetch_one(database).await.unwrap())
}

pub struct IidxServer {
    pub server: Box<TestServer>,
    client: reqwest::Client,
}

impl IidxServer {
    /// Starts a server with accounts, on which this application is switched on.
    pub async fn start(name: &str) -> Self {
        Box::pin(Self::start_with(name, None)).await
    }

    pub async fn start_with(name: &str, storage: Option<StorageConfig>) -> Self {
        Box::pin(Self::start_configured(name, storage, None)).await
    }

    /// Starts a server that asks a stand-in instead of other servers.
    pub async fn start_beside(name: &str, stand_in: Url) -> Self {
        Box::pin(Self::start_configured(name, None, Some(stand_in))).await
    }

    async fn start_configured(name: &str, storage: Option<StorageConfig>, stand_in: Option<Url>) -> Self {
        let iidx = IidxConfig {
            public_url: Some(PUBLIC_URL.parse().unwrap()),
            storage,
            extension_origins: EXTENSION.parse().unwrap(),
        };
        let apps = AppConfigs {
            iidx: Ok(iidx),
            ..AppConfigs::default()
        };
        let server = TestServer::start_configured(name, |config| {
            config.apps = apps;
            config.stand_in = stand_in.or(config.stand_in.take());
        })
        .await;
        server.switch("iidx", "on").await;
        raw_sql(SEED).execute(&server.database).await.unwrap();
        Self {
            server: Box::new(server),
            client: reqwest::Client::builder().redirect(Policy::none()).build().unwrap(),
        }
    }

    pub fn iidx(&self) -> &Iidx {
        &self.server.state.apps.iidx
    }

    pub fn database(&self) -> &MySqlPool {
        &self.server.database
    }

    pub fn address(&self) -> &SiteAddress {
        self.server.state.sites.at(Site::Iidx).unwrap()
    }

    pub async fn run(&self, statement: &'static str) {
        raw_sql(statement).execute(self.database()).await.unwrap();
    }

    /// Signs somebody in as if they had sent the password of an account, and returns the session.
    pub async fn sign_in(&self, account_id: &str) -> String {
        let headers = HeaderMap::new();
        let created = self
            .server
            .state
            .site_sessions
            .create_for_account(self.address(), account_id, &headers);
        session_of(&created.await.ok().unwrap())
    }

    /// The id of whoever a session belongs to.
    pub async fn who(&self, session: &str) -> Option<String> {
        let answer = self.send(&Request::get("/auth/get-session").session(session)).await;
        assert_eq!(answer.status, 200);
        answer.body["user"]["id"].as_str().map(str::to_owned)
    }

    /// Tries an extractor alone, and returns the code that it refuses the request with.
    pub async fn refusal_of<T: FromRequestParts<AppState>>(&self, request: &Request) -> Option<String> {
        let refusal = T::from_request_parts(&mut request.clone().parts(), &self.server.state)
            .await
            .err()?;
        Some(read(refusal).await.code().to_owned())
    }

    /// Sends a request whose answer is no JSON.
    pub async fn fetch(&self, request: &Request) -> (u16, HeaderMap, Bytes) {
        let url = format!("http://{}/api/iidx{}", self.server.address, request.path);
        let sent = self.client.request(request.method.clone(), url).headers(request.headers.clone());
        let response = sent.body(request.body.clone()).send().await.unwrap();
        let (status, headers) = (response.status().as_u16(), response.headers().clone());
        (status, headers, response.bytes().await.unwrap())
    }

    pub async fn send(&self, request: &Request) -> Answer {
        let (status, headers, body) = self.fetch(request).await;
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
