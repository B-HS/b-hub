//! What the installed applications see: the window in which users sign in, and the requests that keep profiles in step.

use std::{
    net::Ipv4Addr,
    sync::atomic::{AtomicU32, Ordering},
};

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use futures_util::future::join_all;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::{query, query_scalar};
use url::Url;

use super::SECOND_ATTEMPT;
use crate::{
    auth::{Departure, ProviderCredentials, tests::start_provider},
    site::Site,
    testing::{Actor, TestServer},
};

const HUB: &str = "https://api.gumyo.net";
const SITE: &str = "https://lazy.seok.dev";
const SECRET: &str = "test-lazy-secret";
const FAR_FUTURE: i64 = 4_102_444_800;
/// The numbers of users at GitHub.
const ADMIN: &str = "1001";
const NEWCOMER: &str = "900";
const NEW_EMAIL: &str = "new@example.test";
const MAX_REDIRECTS: usize = 12;

struct Lazy {
    server: TestServer,
    client: reqwest::Client,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

/// The window that an application opens. It keeps cookies like a browser.
struct Window<'a> {
    lazy: &'a Lazy,
    /// The host, the name and the value.
    cookies: Vec<(String, String, String)>,
    identity: (&'static str, &'static str),
}

fn token(claims: &Value, secret: &str) -> String {
    let encode = |part: &str| BASE64_URL_SAFE_NO_PAD.encode(part);
    let content = format!("{}.{}", encode(r#"{"alg":"HS256","typ":"JWT"}"#), encode(&claims.to_string()));
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(content.as_bytes());
    format!("{content}.{}", BASE64_URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
}

/// A token that the former server handed out.
fn token_of(github_id: &str) -> String {
    token(&json!({ "sub": github_id, "login": "octo", "exp": FAR_FUTURE }), SECRET)
}

fn parameter(url: &Url, name: &str) -> Option<String> {
    url.query_pairs()
        .find(|(found, _)| found == name)
        .map(|(_, value)| value.into_owned())
}

fn error_address(code: &str) -> String {
    format!("lazyenvironment://auth#error={code}")
}

fn environment(id: &str) -> Value {
    json!({ "recipeId": id })
}

fn profile(environments: &Value, recipes: &Value) -> Value {
    json!({ "environments": environments, "customRecipes": recipes })
}

impl Answer {
    fn location(&self) -> &str {
        assert_eq!(self.status, StatusCode::FOUND, "{}", self.body);
        self.headers[header::LOCATION].to_str().unwrap()
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }

    fn data(&self) -> Value {
        assert_eq!(self.status, StatusCode::OK, "{}", self.body);
        assert_eq!(self.headers[header::CACHE_CONTROL], "private, no-store");
        self.json()["data"].clone()
    }

    fn assert_failure(&self, status: u16, code: &str, message: &str) {
        assert_eq!(self.status.as_u16(), status, "{}", self.body);
        assert_eq!(
            self.json(),
            json!({ "success": false, "error": { "code": code, "message": message } })
        );
    }

    fn assert_signed_out(&self) {
        self.assert_failure(401, "UNAUTHORIZED", "Authentication is required.");
    }

    fn assert_invalid(&self) {
        self.assert_failure(400, "VALIDATION_ERROR", "The request payload is invalid.");
    }

    fn assert_missing(&self) {
        self.assert_failure(404, "NOT_FOUND", "The requested resource was not found.");
    }
}

impl Lazy {
    async fn start(name: &str) -> Self {
        Self::start_with(name, Some(SECRET)).await
    }

    async fn start_with(name: &str, secret: Option<&str>) -> Self {
        let credentials = ProviderCredentials {
            client_id: "id".to_owned(),
            client_secret: "secret".to_owned(),
            scopes: Vec::new(),
        };
        let provider = start_provider().await;
        let server = TestServer::start_configured(name, |config| {
            config.base_url = HUB.parse().unwrap();
            config.github = Some(credentials.clone());
            config.google = Some(credentials);
            config.stand_in = Some(provider);
            config.apps.lazy.as_mut().unwrap().jwt_secret = secret.map(str::to_owned);
        })
        .await;
        server.switch("lazy", "on").await;
        Self {
            server,
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
        }
    }

    async fn send(&self, method: Method, path: &str, headers: &[(&str, &str)], body: String) -> Answer {
        let mut request = self
            .client
            .request(method, format!("http://{}{path}", self.server.address))
            .body(body);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = request.send().await.unwrap();
        Answer {
            status: response.status(),
            headers: response.headers().clone(),
            body: response.text().await.unwrap(),
        }
    }

    async fn get(&self, path: &str) -> Answer {
        self.send(Method::GET, path, &[], String::new()).await
    }

    async fn read(&self, token: &str) -> Answer {
        let authorization = format!("Bearer {token}");
        self.send(
            Method::GET,
            "/api/lazy/profile",
            &[("authorization", &authorization)],
            String::new(),
        )
        .await
    }

    async fn store(&self, token: &str, body: impl ToString) -> Answer {
        let authorization = format!("Bearer {token}");
        let headers = [("authorization", authorization.as_str()), ("content-type", "application/json")];
        self.send(Method::PUT, "/api/lazy/profile", &headers, body.to_string()).await
    }

    async fn change(&self, statement: &'static str) {
        query(statement).execute(&self.server.database).await.unwrap();
    }

    fn window(&self, identity: (&'static str, &'static str)) -> Window<'_> {
        Window {
            lazy: self,
            cookies: Vec::new(),
            identity,
        }
    }
}

impl Window<'_> {
    async fn open(&mut self, address: &str) -> Answer {
        self.open_with(address, &[]).await
    }

    async fn open_with(&mut self, address: &str, headers: &[(&str, &str)]) -> Answer {
        // Signing in is limited for each address that requests come from.
        static CLIENTS: AtomicU32 = AtomicU32::new(0x0a00_0000);
        let client = Ipv4Addr::from_bits(CLIENTS.fetch_add(1, Ordering::Relaxed)).to_string();
        let url: Url = address.parse().unwrap();
        let host = url.origin().ascii_serialization();
        let rest = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let path = match host.as_str() {
            HUB => rest.to_owned(),
            SITE => format!("/api/lazy{rest}"),
            other => panic!("nobody answers at {other}"),
        };
        let cookies = self.cookies.iter().filter(|(place, ..)| *place == host);
        let cookies: Vec<_> = cookies.map(|(_, name, value)| format!("{name}={value}")).collect();
        let cookies = cookies.join("; ");
        let mut sent = vec![("cookie", cookies.as_str())];
        if !headers.iter().any(|(name, _)| *name == "x-forwarded-for") {
            sent.push(("x-forwarded-for", &client));
        }
        sent.extend(headers);
        let answer = self.lazy.send(Method::GET, &path, &sent, String::new()).await;
        for cookie in answer.headers.get_all(header::SET_COOKIE) {
            self.keep(&host, cookie);
        }
        answer
    }

    fn keep(&mut self, host: &str, cookie: &HeaderValue) {
        let cookie = cookie.to_str().unwrap();
        let (name, value) = cookie.split(';').next().unwrap().split_once('=').unwrap();
        self.cookies.retain(|(place, kept, _)| place != host || kept != name);
        if !cookie.contains("Max-Age=0") {
            self.cookies.push((host.to_owned(), name.to_owned(), value.to_owned()));
        }
    }

    /// Goes on from an address until `is_last`, or until the application takes over. The user approves whatever a provider asks.
    async fn follow(&mut self, address: &str, is_last: impl Fn(&Url) -> bool) -> Url {
        let mut url: Url = address.parse().unwrap();
        for _ in 0..MAX_REDIRECTS {
            if url.scheme() == "lazyenvironment" || is_last(&url) {
                return url;
            }
            url = match url.host_str().unwrap() {
                "github.com" | "accounts.google.com" => self.approve(&url),
                _ => self.open(url.as_str()).await.location().parse().unwrap(),
            };
        }
        panic!("went in circles at {url}");
    }

    async fn sign_in(&mut self) -> String {
        self.follow(&format!("{SITE}/auth/github"), |_| false).await.to_string()
    }

    /// Stops when the hub is about to send the user back.
    async fn fetch_code(&mut self) -> Url {
        let is_callback = |url: &Url| url.as_str().starts_with("https://lazy.seok.dev/auth/github/callback");
        self.follow(&format!("{SITE}/auth/github"), is_callback).await
    }

    fn approve(&self, url: &Url) -> Url {
        let (id, email) = self.identity;
        let mut back: Url = parameter(url, "redirect_uri").unwrap().parse().unwrap();
        back.query_pairs_mut()
            .append_pair("code", &hex::encode(json!({ "id": id, "email": email }).to_string()))
            .append_pair("state", &parameter(url, "state").unwrap());
        back
    }

    fn pending(&self) -> Option<&str> {
        let cookie = self.cookies.iter().find(|(_, name, _)| name == "__Host-lazy.sso");
        cookie.map(|(.., value)| value.as_str())
    }
}

/// Reads the token out of an address that leads back to the application.
fn token_in(address: &str, login: &str) -> String {
    let rest = address
        .strip_prefix("lazyenvironment://auth#token=")
        .unwrap_or_else(|| panic!("{address}"));
    let token = rest.strip_suffix(&format!("&login={login}")).unwrap_or_else(|| panic!("{address}"));
    token.to_owned()
}

#[tokio::test]
async fn signs_in_with_github() {
    let lazy = Lazy::start("lazy_sign_in").await;
    let mut window = lazy.window((NEWCOMER, NEW_EMAIL));
    let started = window.open(&format!("{SITE}/auth/github")).await;
    let location: Url = started.location().parse().unwrap();
    assert_eq!(location.path(), "/api/auth/sso/lazy");
    assert_eq!(parameter(&location, "provider").as_deref(), Some("github"));
    assert_eq!(started.headers[header::CACHE_CONTROL], "no-store");
    let cookie = started.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("__Host-lazy.sso=") && cookie.ends_with("; Max-Age=600; Path=/; HttpOnly; Secure; SameSite=Lax"));

    let callback = window.follow(location.as_str(), |url| url.path() == "/auth/github/callback").await;
    let finished = window.open(callback.as_str()).await;
    let token = token_in(finished.location(), "login");
    let claims: Value = serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(token.split('.').nth(1).unwrap()).unwrap()).unwrap();
    assert_eq!((&claims["sub"], &claims["login"]), (&json!(NEWCOMER), &json!("login")));
    let lifetime = claims["exp"].as_i64().unwrap() - chrono::Utc::now().timestamp();
    assert!((2_591_940..=2_592_000).contains(&lifetime), "{lifetime}");
    assert_eq!(window.pending(), None);
    assert_eq!(finished.headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(lazy.read(&token).await.data()["userId"], NEWCOMER);

    // Whoever is signed in at the hub in this browser does not have to go to GitHub again.
    let address = window
        .follow(&format!("{SITE}/auth/github"), |url| url.host_str() == Some("github.com"))
        .await;
    assert_eq!(address.scheme(), "lazyenvironment");
    lazy.server.stop().await;
}

#[tokio::test]
async fn writes_every_name_into_the_address() {
    let lazy = Lazy::start("lazy_sign_in_name").await;
    lazy.change("UPDATE user SET name = '이름 & #1' WHERE id = 'compare-user-admin'")
        .await;
    let address = lazy.window((ADMIN, "admin@example.test")).sign_in().await;
    let token = token_in(&address, "%EC%9D%B4%EB%A6%84%20%26%20%231");
    assert_eq!(lazy.read(&token).await.data()["userId"], ADMIN);
    lazy.server.stop().await;
}

#[tokio::test]
async fn tells_the_application_why_nobody_was_signed_in() {
    let lazy = Lazy::start("lazy_sign_in_failures").await;
    let mut window = lazy.window((NEWCOMER, NEW_EMAIL));
    let callback = format!("{SITE}/auth/github/callback");
    let (missing, mismatch, rejected) = (
        error_address("OAUTH_CODE_MISSING"),
        error_address("OAUTH_STATE_MISMATCH"),
        error_address("OAUTH_EXCHANGE_FAILED"),
    );
    for (query, expected) in [
        ("", &missing),
        ("?code=&state=a", &missing),
        ("?state=a", &missing),
        ("?code=a", &mismatch),
        ("?code=a&state=b", &mismatch),
        ("?code=a&code=b&state=c&state=d", &mismatch),
        ("?code=%FF&state=%", &mismatch),
    ] {
        window.open(&format!("{SITE}/auth/github")).await;
        assert!(window.pending().is_some());
        let answer = window.open(&format!("{callback}{query}")).await;
        assert_eq!(answer.location(), expected, "{query}");
        assert_eq!(window.pending(), None, "{query}");
    }

    let started = window.open(&format!("{SITE}/auth/github")).await;
    let state = parameter(&started.location().parse().unwrap(), "state").unwrap();
    let before = window.cookies.clone();
    for (query, expected) in [
        (format!("?code=wrong&state={state}"), &rejected),
        (format!("?error=access_denied&state={state}"), &missing),
        (format!("?state={state}"), &missing),
        (
            format!("?error=email_not_found&state={state}"),
            &error_address("OAUTH_PROFILE_FAILED"),
        ),
        (
            format!("?error=provider_not_found&state={state}"),
            &error_address("SERVICE_NOT_CONFIGURED"),
        ),
    ] {
        window.cookies.clone_from(&before);
        assert_eq!(window.open(&format!("{callback}{query}")).await.location(), expected, "{query}");
    }

    let code = window.fetch_code().await;
    let before = window.cookies.clone();
    assert!(
        window
            .open(code.as_str())
            .await
            .location()
            .starts_with("lazyenvironment://auth#token=")
    );
    assert_eq!(window.open(code.as_str()).await.location(), mismatch, "the cookie is gone");
    window.cookies = before;
    assert_eq!(window.open(code.as_str()).await.location(), rejected, "the code only works once");

    let code = window.fetch_code().await;
    let mut other = lazy.window((ADMIN, "admin@example.test"));
    other.open(&format!("{SITE}/auth/github")).await;
    assert_eq!(other.open(code.as_str()).await.location(), mismatch, "another browser began");

    let mut banned = lazy.window(("3003", "banned@example.test"));
    assert_eq!(banned.sign_in().await, error_address("OAUTH_PROFILE_FAILED"));
    lazy.server.stop().await;
}

#[tokio::test]
async fn refuses_the_codes_of_other_sites() {
    let lazy = Lazy::start("lazy_sign_in_other_site").await;
    let mut window = lazy.window((ADMIN, "admin@example.test"));
    window.sign_in().await;
    let started = window.open(&format!("{SITE}/auth/github")).await;
    let elsewhere = started.location().replace("/sso/lazy", "/sso/iidx");
    let callback: Url = window.open(&elsewhere).await.location().parse().unwrap();
    assert_eq!(callback.host_str(), Some("iidx.hyns.dev"));
    let here = format!("{SITE}/auth/github/callback?{}", callback.query().unwrap());
    assert_eq!(window.open(&here).await.location(), error_address("OAUTH_EXCHANGE_FAILED"));
    lazy.server.stop().await;
}

#[tokio::test]
async fn sends_users_without_an_account_at_github_there_once() {
    let lazy = Lazy::start("lazy_sign_in_google").await;
    let mut window = lazy.window(("555", "google@example.test"));
    let by_google = async |window: &mut Window<'_>| {
        let started = window.open(&format!("{SITE}/auth/github")).await;
        let address = started.location().replace("provider=github", "provider=google");
        let is_github = |url: &Url| url.host_str() == Some("github.com");
        window.follow(&address, is_github).await
    };
    let github = by_google(&mut window).await;
    assert_eq!(github.host_str(), Some("github.com"));
    let before = window.cookies.clone();
    window.identity = (NEWCOMER, NEW_EMAIL);
    let address = window.follow(github.as_str(), |_| false).await;
    assert_eq!(lazy.read(&token_in(address.as_str(), "login")).await.data()["userId"], NEWCOMER);
    // The account at GitHub has another address, so it belongs to a user of its own. A browser is signed in as one of them only.
    let users = "SELECT COUNT(*) FROM user WHERE email IN ('google@example.test', 'new@example.test')";
    let users: i64 = query_scalar(users).fetch_one(&lazy.server.database).await.unwrap();
    assert_eq!(users, 2);
    let session = format!("{HUB}/api/auth/get-session");
    assert_eq!(window.open(&session).await.json()["user"]["email"], NEW_EMAIL);
    window.cookies = before;
    assert_eq!(window.open(&session).await.json(), Value::Null);

    let mut window = lazy.window(("555", "google@example.test"));
    let github = by_google(&mut window).await;
    window.identity = ("901", "google@example.test");
    let address = window.follow(github.as_str(), |_| false).await;
    assert_eq!(address.as_str(), error_address("OAUTH_PROFILE_FAILED"), "the address is taken");
    // The browser comes back from the second attempt and is still signed in with Google.
    let state = &lazy.server.state;
    let again = Departure {
        next: Some(SECOND_ATTEMPT.to_owned()),
        ..Departure::default()
    };
    let (url, cookie) = state.auth.depart(state.sites.at(Site::Lazy).unwrap(), &again, &HeaderMap::new());
    window.keep(SITE, &cookie.unwrap());
    let address = window.follow(url.as_str(), |_| false).await;
    assert_eq!(address.as_str(), error_address("OAUTH_PROFILE_FAILED"));
    lazy.server.stop().await;
}

#[tokio::test]
async fn other_sites_cannot_begin_to_sign_in() {
    let lazy = Lazy::start("lazy_sign_in_foreign").await;
    let mut window = lazy.window((ADMIN, "admin@example.test"));
    let start = format!("{SITE}/auth/github");
    for from in ["cross-site", "same-site"] {
        let answer = window.open_with(&start, &[("sec-fetch-site", from)]).await;
        assert_eq!(answer.location(), "https://lazy.seok.dev/");
        assert!(!answer.headers.contains_key(header::SET_COOKIE));
    }
    let answer = window.open_with(&start, &[("sec-fetch-site", "none")]).await;
    assert!(answer.location().starts_with("https://api.gumyo.net/api/auth/sso/lazy?"));
    lazy.server.stop().await;
}

#[tokio::test]
async fn whoever_tries_too_often_waits_at_the_hub() {
    let lazy = Lazy::start("lazy_sign_in_limit").await;
    let client = [("x-forwarded-for", "192.0.2.1")];
    let send = async |path: &str| lazy.send(Method::GET, path, &client, String::new()).await;
    let start = send("/api/lazy/auth/github").await.location().replace(HUB, "");
    for number in 0..11 {
        let is_refused = send(&start).await.location().ends_with("&error=too_many_requests");
        assert_eq!(is_refused, number == 10, "{number}");
    }
    // The window comes back to the program, which closes it. An answer of the hub would stay in it.
    let mut window = lazy.window((ADMIN, "admin@example.test"));
    let started = window.open_with(&format!("{SITE}/auth/github"), &client).await;
    let refused = window.open_with(started.location(), &client).await;
    assert_eq!(window.open(refused.location()).await.location(), error_address("INTERNAL_ERROR"));
    let answer = send("/api/lazy/auth/github/callback?code=a&state=b").await;
    assert_eq!(answer.location(), error_address("OAUTH_STATE_MISMATCH"));
    lazy.server.stop().await;
}

#[tokio::test]
async fn needs_a_key_to_sign_with() {
    let lazy = Lazy::start_with("lazy_no_secret", None).await;
    let assert_unavailable = |answer: &Answer| {
        answer.assert_failure(503, "SERVICE_NOT_CONFIGURED", "This service is not configured on the server.");
    };
    assert_unavailable(&lazy.get("/api/lazy/auth/github").await);
    assert_unavailable(&lazy.read(&token_of(ADMIN)).await);
    assert_unavailable(
        &lazy
            .store(&token(&json!({ "sub": ADMIN, "login": "", "exp": FAR_FUTURE }), ""), "")
            .await,
    );
    assert_eq!(lazy.get("/api/lazy/health").await.data(), json!({ "status": "ok" }));
    lazy.server.stop().await;
}

#[tokio::test]
async fn answers_everybody_only_what_is_public() {
    let lazy = Lazy::start("lazy_public").await;
    assert_eq!(
        lazy.get("/api/lazy/health").await.body,
        r#"{"success":true,"data":{"status":"ok"}}"#
    );
    let catalog = lazy.get("/api/lazy/catalog").await.data();
    let file: Value = serde_json::from_str(include_str!("../../../assets/lazy/catalog.json")).unwrap();
    assert_eq!(catalog["recipes"], file);
    assert_eq!(catalog["recipes"].as_array().unwrap().len(), 23);
    assert_eq!(catalog["updatedAt"], "2026-07-17T14:39:21.000Z");

    for (method, path) in [
        (Method::GET, "/api/lazy"),
        (Method::GET, "/api/lazy/nothing"),
        (Method::GET, "/api/lazy/profile/"),
        (Method::GET, "/api/lazy/auth/dev"),
        (Method::POST, "/api/lazy/auth/dev"),
        (Method::POST, "/api/lazy/health"),
        (Method::POST, "/api/lazy/profile"),
        (Method::DELETE, "/api/lazy/profile"),
        (Method::POST, "/api/lazy/auth/github"),
        (Method::PUT, "/api/lazy/auth/github/callback"),
    ] {
        let body = json!({ "login": "octocat" }).to_string();
        let answer = lazy.send(method, path, &[("content-type", "application/json")], body).await;
        answer.assert_missing();
    }
    lazy.server.stop().await;
}

#[tokio::test]
async fn only_tokens_of_users_open_profiles() {
    let lazy = Lazy::start("lazy_tokens").await;
    let claims = |sub: &str, exp: i64| json!({ "sub": sub, "login": "octo", "exp": exp });
    let now = chrono::Utc::now().timestamp();
    for (name, token) in [
        ("empty", String::new()),
        ("garbage", "a.b.c".to_owned()),
        ("another key", token(&claims(ADMIN, FAR_FUTURE), "another")),
        ("expired", token(&claims(ADMIN, now - 1), SECRET)),
        ("unknown at the hub", token_of("424242")),
        ("developer of the former server", token_of("dev_octocat")),
        ("id at the hub", token_of("compare-user-admin")),
        ("number at Google", token_of("2002")),
        ("banned", token_of("3003")),
        ("session of the hub", "compare-session-token-admin-0001".to_owned()),
    ] {
        for answer in [lazy.read(&token).await, lazy.store(&token, "{bad").await] {
            answer.assert_signed_out();
            assert_eq!(answer.headers[header::CACHE_CONTROL], "private, no-store", "{name}");
        }
    }
    let basic = format!("Basic {}", token_of(ADMIN));
    for headers in [&[][..], &[("authorization", &*basic)]] {
        for method in [Method::GET, Method::PUT] {
            lazy.send(method, "/api/lazy/profile", headers, String::new())
                .await
                .assert_signed_out();
        }
    }
    let answer = lazy.server.get(Actor::Admin, "/api/lazy/profile").await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "cookies of the hub do not count");
    for name in ["__Host-iidx.session", "__Host-rbms.session", "__Host-lazy.session"] {
        let cookie = format!("{name}={}", token_of(ADMIN));
        let answer = lazy
            .send(Method::GET, "/api/lazy/profile", &[("cookie", &cookie)], String::new())
            .await;
        answer.assert_signed_out();
    }

    assert_eq!(lazy.read(&token_of(ADMIN)).await.data()["userId"], ADMIN);
    let lowercase = format!("bearer {}", token_of(ADMIN));
    let answer = lazy
        .send(Method::GET, "/api/lazy/profile", &[("authorization", &lowercase)], String::new())
        .await;
    assert_eq!(answer.data()["userId"], ADMIN, "the scheme may be written in any case");
    assert_eq!(lazy.read(&token_of("4004")).await.data()["userId"], "4004", "the ban is over");
    lazy.server.stop().await;
}

#[tokio::test]
async fn stores_what_a_computer_sends() {
    let lazy = Lazy::start("lazy_profile").await;
    let token = token_of(ADMIN);
    let empty = lazy.read(&token).await;
    assert_eq!(
        empty.body,
        r#"{"success":true,"data":{"userId":"1001","updatedAt":null,"environments":[],"customRecipes":[]}}"#
    );

    let recipe =
        json!({ "id": "my-tool", "displayName": "내 도구", "category": "custom", "n": [1.0, 0.5, 1e21, null, { "b": 1, "a": 2 }] });
    let sent = profile(
        &json!([
            { "recipeId": "node-nvm", "pinnedVersion": "20.11.0", "customPath": null, "enabled": true, "updatedAt": "2020-01-01T00:00:00.000Z" },
            { "recipeId": "bun", "enabled": false, "customPath": "" },
        ]),
        &json!([{ "recipeId": "my-tool", "recipe": recipe }]),
    );
    let stored = lazy.store(&token, &sent).await.data();
    let time = stored["updatedAt"].as_str().unwrap();
    assert!(time.len() == 24 && time.ends_with('Z'), "{time}");
    let expected = json!({
        "userId": ADMIN,
        "updatedAt": time,
        "environments": [
            { "recipeId": "bun", "pinnedVersion": null, "customPath": "", "enabled": false, "updatedAt": time },
            { "recipeId": "node-nvm", "pinnedVersion": "20.11.0", "customPath": null, "enabled": true, "updatedAt": time },
        ],
        "customRecipes": [{ "recipeId": "my-tool", "recipe": recipe, "updatedAt": time }],
    });
    let numbers = |profile: &Value| profile["customRecipes"][0]["recipe"]["n"].as_array().unwrap().clone();
    assert!((numbers(&stored)[2].as_f64().unwrap() - 1e21).abs() < 1.0);
    let whole = |mut profile: Value| {
        profile["customRecipes"][0]["recipe"]["n"].as_array_mut().unwrap().drain(..3);
        profile
    };
    assert_eq!(whole(stored.clone()), whole(expected));
    assert_eq!(numbers(&stored)[..2], [json!(1), json!(0.5)]);
    assert_eq!(lazy.read(&token).await.data(), stored);

    let next = lazy
        .store(&token, profile(&json!([environment("node-nvm")]), &json!([])))
        .await
        .data();
    assert_eq!(next["environments"].as_array().unwrap().len(), 1);
    assert_eq!(next["environments"][0]["pinnedVersion"], Value::Null);
    assert_eq!(next["customRecipes"], json!([]));
    assert_eq!(lazy.read(&token).await.data(), next);
    assert_eq!(
        lazy.read(&token_of("4004")).await.data()["environments"],
        json!([]),
        "nobody else has it"
    );

    lazy.store(&token, profile(&json!([]), &json!([]))).await.data();
    assert_eq!(lazy.read(&token).await.body, empty.body);
    lazy.server.stop().await;
}

#[tokio::test]
async fn stores_large_profiles() {
    let lazy = Lazy::start("lazy_profile_large").await;
    let token = token_of(ADMIN);
    let recipe = json!({ "id": "large", "list": vec!["a"; 100_000] });
    let sent = profile(&json!([]), &json!([{ "recipeId": "large", "recipe": recipe }]));
    let stored = lazy.store(&token, sent).await.data();
    assert_eq!(stored["customRecipes"][0]["recipe"], recipe);
    assert_eq!(lazy.read(&token).await.data(), stored);
    lazy.server.stop().await;
}

#[tokio::test]
async fn keeps_the_time_of_what_did_not_change() {
    const BEFORE: &str = "2026-01-02T03:04:05.678Z";
    let lazy = Lazy::start("lazy_profile_times").await;
    let token = token_of(ADMIN);
    let recipe = |fields: &str| format!(r#"{{"recipeId":"tool","recipe":{fields}}}"#);
    let body = |version: &str, recipe: &str| {
        format!(r#"{{"environments":[{{"recipeId":"a","pinnedVersion":"{version}"}},{{"recipeId":"b"}}],"customRecipes":[{recipe}]}}"#)
    };
    let first = recipe(r#"{"id":"tool","nested":{"b":1,"a":[{"d":1,"c":2}]}}"#);
    let same = recipe(r#"{"nested":{"a":[{"c":2,"d":1.0}],"b":1},"id":"tool"}"#);
    lazy.store(&token, body("1", &first)).await.data();
    for table in [
        "UPDATE lazy_environments SET updated_at = '2026-01-02 03:04:05.678'",
        "UPDATE lazy_custom_recipes SET updated_at = '2026-01-02 03:04:05.678'",
    ] {
        lazy.change(table).await;
    }

    let stored = lazy.store(&token, body("1", &same)).await.data();
    for time in [
        &stored["updatedAt"],
        &stored["environments"][0]["updatedAt"],
        &stored["environments"][1]["updatedAt"],
        &stored["customRecipes"][0]["updatedAt"],
    ] {
        assert_eq!(time, BEFORE);
    }

    let stored = lazy.store(&token, body("2", &same)).await.data();
    assert_ne!(stored["environments"][0]["updatedAt"], BEFORE);
    assert_eq!(stored["updatedAt"], stored["environments"][0]["updatedAt"]);
    assert_eq!(stored["environments"][1]["updatedAt"], BEFORE);
    assert_eq!(stored["customRecipes"][0]["updatedAt"], BEFORE);

    let changed = recipe(r#"{"id":"tool"}"#);
    let stored = lazy.store(&token, body("2", &changed)).await.data();
    assert_ne!(stored["customRecipes"][0]["updatedAt"], BEFORE);
    assert_eq!(stored["environments"][1]["updatedAt"], BEFORE);
    lazy.server.stop().await;
}

#[tokio::test]
async fn tells_similar_names_apart() {
    let lazy = Lazy::start("lazy_profile_names").await;
    let token = token_of(ADMIN);
    let names = ["B", "b", "a ", "a", "á", "A", "ａ", "a-b", "가"];
    let environments: Vec<_> = names.iter().map(|name| environment(name)).collect();
    let recipes: Vec<_> = names
        .iter()
        .map(|name| json!({ "recipeId": name, "recipe": { "id": name } }))
        .collect();
    let stored = lazy.store(&token, profile(&json!(environments), &json!(recipes))).await.data();
    for list in ["environments", "customRecipes"] {
        let found: Vec<_> = stored[list]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["recipeId"].as_str().unwrap())
            .collect();
        let mut sorted = (found.clone(), names.to_vec());
        sorted.0.sort_unstable();
        sorted.1.sort_unstable();
        assert_eq!(sorted.0, sorted.1);
        let ascii: Vec<_> = found.into_iter().filter(|name| ["a", "A", "b", "B"].contains(name)).collect();
        assert_eq!(ascii, ["a", "A", "b", "B"]);
    }
    lazy.server.stop().await;
}

#[tokio::test]
async fn refused_profiles_change_nothing() {
    let lazy = Lazy::start("lazy_profile_refused").await;
    let token = token_of(ADMIN);
    lazy.store(&token, profile(&json!([environment("go")]), &json!([]))).await;
    let before = lazy.read(&token).await.body;
    let long = environment(&"a".repeat(256));
    for body in [
        String::new(),
        "null".to_owned(),
        "[]".to_owned(),
        "{bad".to_owned(),
        json!({ "environments": [] }).to_string(),
        profile(&json!([{ "recipeId": "go", "enabled": null }]), &json!([])).to_string(),
        profile(&json!([{ "recipeId": "" }]), &json!([])).to_string(),
        profile(&json!([environment("go"), environment("go")]), &json!([])).to_string(),
        profile(&json!([]), &json!([{ "recipeId": "go", "recipe": [] }])).to_string(),
        profile(&json!([long]), &json!([])).to_string(),
    ] {
        lazy.store(&token, body).await.assert_invalid();
    }
    let large = json!({ "environments": [], "customRecipes": [], "more": "a".repeat(5 * 1024 * 1024) });
    lazy.store(&token, large)
        .await
        .assert_failure(413, "PAYLOAD_TOO_LARGE", "The request payload is too large.");
    assert_eq!(lazy.read(&token).await.body, before);
    lazy.server.stop().await;
}

#[tokio::test]
async fn computers_that_store_at_the_same_time_do_not_mix() {
    let lazy = Lazy::start("lazy_profile_race").await;
    let users = [token_of(ADMIN), token_of("4004")];
    let bodies: Vec<_> = (0..4)
        .map(|computer| {
            let id = |entry: i32| format!("{computer}-{entry}");
            let environments: Vec<_> = (0..20).map(|entry| environment(&id(entry))).collect();
            let recipes: Vec<_> = (0..20).map(|entry| json!({ "recipeId": id(entry), "recipe": {} })).collect();
            profile(&json!(environments), &json!(recipes))
        })
        .collect();
    let requests = users.iter().flat_map(|token| bodies.iter().map(|body| lazy.store(token, body)));
    for answer in join_all(requests).await {
        answer.data();
    }
    for token in &users {
        let stored = lazy.read(token).await.data();
        let entries = ["environments", "customRecipes"].map(|list| stored[list].as_array().unwrap().clone());
        let computer = &entries[0][0]["recipeId"].as_str().unwrap()[..2];
        for list in &entries {
            assert_eq!(list.len(), 20);
            assert!(list.iter().all(|entry| entry["recipeId"].as_str().unwrap().starts_with(computer)));
        }
    }
    lazy.server.stop().await;
}

#[tokio::test]
async fn profiles_go_with_their_user() {
    let lazy = Lazy::start("lazy_profile_deletion").await;
    let token = token_of("4004");
    let recipe = json!({ "recipeId": "tool", "recipe": {} });
    lazy.store(&token, profile(&json!([environment("go")]), &json!([recipe])))
        .await
        .data();
    lazy.change("DELETE FROM user WHERE id = 'compare-user-released'").await;
    let left = "SELECT (SELECT COUNT(*) FROM lazy_environments) + (SELECT COUNT(*) FROM lazy_custom_recipes)";
    let left: i64 = query_scalar(left).fetch_one(&lazy.server.database).await.unwrap();
    assert_eq!(left, 0);
    lazy.read(&token).await.assert_signed_out();
    lazy.server.stop().await;
}
