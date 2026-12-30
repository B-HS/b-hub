//! Signing in at the sites with browsers that keep cookies as real ones do. The addresses are those of the sites, and lead to servers
//! on this machine.

use std::{
    net::Ipv4Addr,
    sync::atomic::{AtomicU32, Ordering},
};

use axum::{
    Router,
    extract::{FromRef, Path, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::from_fn_with_state,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::TimeDelta;
use futures_util::{FutureExt, future::BoxFuture, future::join_all};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, MySqlConnection, MySqlPool, query, query_as, query_scalar};
use tokio::net::TcpListener;
use url::Url;

use super::{callback, show_session, sign_out, start};
use crate::{
    AppState,
    access::{Action, Resource, allows},
    auth::{ProviderCredentials, tests::start_provider},
    error::{AppError, Result},
    extract::{SiteAccount, SiteVisitor, bearer_token},
    middleware::{log_capture, request_log},
    revoke_access,
    site::{AccountApp, Refusal, Site, SiteApp},
    site_session::{SignedIn, Visitor, delete_expired, end_all_of_account},
    testing::TestServer,
    time::Timestamp,
    token,
    user_cleanup::{AfterDeletion, UserCleanup, UserCleanups},
};

const HUB: &str = "https://api.gumyo.net";
const TRIP: &str = "https://trip.gumyo.net";
const IIDX: &str = "https://iidx.hyns.dev";
const RBMS: &str = "https://bms.hyuns.uk";
const SHARED_COOKIE: &str = "__Secure-better-auth.session_token";
const ADMIN: &str = "compare-user-admin";
const USER: &str = "compare-user-normal";
/// The number of the administrator at GitHub, and the address that belongs to it.
const ADMIN_IDENTITY: (&str, &str) = ("1001", "admin@example.test");
const NEW_IDENTITY: (&str, &str) = ("900", "new@example.test");
const MAX_REDIRECTS: usize = 12;

fn shown(id: &str, signed_in: &SignedIn) -> Value {
    json!({ "id": id, "role": signed_in.role_for(Resource::Iidx) })
}

fn answer_refusal(refusal: Refusal) -> Response {
    let reason = match refusal {
        Refusal::ForeignOrigin => "FOREIGN_ORIGIN",
        Refusal::SignedOut => "SIGNED_OUT",
        Refusal::Impersonating => "IMPERSONATING",
    };
    AppError::from(refusal).answer_as(reason, "")
}

/// An application that does nothing but sign its visitors in.
macro_rules! app {
    ($name:ident, $site:expr, $first_page:expr, $allows_missing_origin:expr) => {
        #[derive(Clone)]
        struct $name;

        impl FromRef<AppState> for $name {
            fn from_ref(_: &AppState) -> Self {
                Self
            }
        }

        impl SiteApp for $name {
            const SITE: Site = $site;
            const ALLOWS_MISSING_ORIGIN: bool = $allows_missing_origin;
            type Shown = Value;

            async fn show(&self, signed_in: &SignedIn) -> Result<Option<Value>> {
                Ok(match signed_in {
                    SignedIn::Hub(visitor) => Some(shown(&visitor.user.id, signed_in)),
                    SignedIn::Account(_) => None,
                })
            }

            async fn welcome(&self, _: &Visitor) -> Result<Option<&'static str>> {
                Ok($first_page)
            }

            fn answer(error: AppError) -> Response {
                error.into_response()
            }

            fn refuse(refusal: Refusal) -> Response {
                answer_refusal(refusal)
            }
        }
    };
}

app!(Trip, Site::Trip, None, true);
app!(Iidx, Site::Iidx, None, false);

/// An application that people also sign in to with the password of an account. The accounts are in a table that only exists in tests.
#[derive(Clone)]
struct Rbms(MySqlPool);

impl FromRef<AppState> for Rbms {
    fn from_ref(state: &AppState) -> Self {
        Self(state.database.clone())
    }
}

impl SiteApp for Rbms {
    const SITE: Site = Site::Rbms;
    type Shown = Value;

    async fn show(&self, signed_in: &SignedIn) -> Result<Option<Value>> {
        Ok(match signed_in {
            SignedIn::Hub(visitor) => Some(shown(&visitor.user.id, signed_in)),
            SignedIn::Account(_) => self.account_of(signed_in).await?.map(|id| shown(&id, signed_in)),
        })
    }

    async fn welcome(&self, _: &Visitor) -> Result<Option<&'static str>> {
        Ok(Some("/connect"))
    }

    fn answer(error: AppError) -> Response {
        error.into_response()
    }

    fn refuse(refusal: Refusal) -> Response {
        answer_refusal(refusal)
    }
}

impl AccountApp for Rbms {
    type Account = String;

    async fn account_of(&self, signed_in: &SignedIn) -> Result<Option<String>> {
        let (column, id) = match signed_in {
            SignedIn::Hub(visitor) => ("user_id", &visitor.user.id),
            SignedIn::Account(session) => ("id", &session.account_id),
        };
        let account = query_scalar(AssertSqlSafe(format!(
            "SELECT test_account.id FROM test_account LEFT JOIN user ON user.id = test_account.user_id
             WHERE test_account.{column} = ? AND NOT COALESCE(user.banned, FALSE)"
        )));
        Ok(account.bind(id).fetch_optional(&self.0).await?)
    }
}

async fn whose_account(SiteAccount { account, signed_in }: SiteAccount<Rbms>) -> String {
    json!([account, matches!(signed_in, SignedIn::Account(_))]).to_string()
}

/// Knows the password of every account.
async fn sign_in_to_account(State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap) -> Result<Response> {
    let address = state.sites.at(Site::Rbms).unwrap();
    let cookie = state.site_sessions.create_for_account(address, &id, &headers).await?;
    Ok(([(header::SET_COOKIE, cookie)], "true").into_response())
}

async fn who<A: SiteApp>(SiteVisitor(visitor, _): SiteVisitor<A>) -> String {
    json!(visitor.user.id).to_string()
}

async fn manage(State(state): State<AppState>, headers: HeaderMap) -> Result<&'static str> {
    let token = bearer_token(&headers).ok_or(AppError::Unauthorized)?;
    let user = state.api_tokens.authenticate(token).await?.ok_or(AppError::Unauthorized)?;
    if allows(user.user.role.as_deref(), Resource::Rbms, Action::Write) {
        Ok("true")
    } else {
        Err(AppError::Forbidden)
    }
}

fn sites(state: AppState) -> Router {
    let trip = Router::new()
        .route("/auth/start", get(start::<Trip>))
        .route("/auth/get-session", get(show_session::<Trip>))
        .route("/auth/sign-out", post(sign_out::<Trip>))
        .route("/private", get(who::<Trip>).post(who::<Trip>));
    let iidx = Router::new()
        .route("/auth/start", get(start::<Iidx>))
        .route("/auth/callback", get(callback::<Iidx>))
        .route("/auth/get-session", get(show_session::<Iidx>))
        .route("/auth/sign-out", post(sign_out::<Iidx>))
        .route("/private", get(who::<Iidx>).post(who::<Iidx>));
    let rbms = Router::new()
        .route("/auth/start", get(start::<Rbms>))
        .route("/auth/callback", get(callback::<Rbms>))
        .route("/auth/get-session", get(show_session::<Rbms>))
        .route("/auth/sign-out", post(sign_out::<Rbms>))
        .route("/private", get(who::<Rbms>).post(who::<Rbms>))
        .route("/account", get(whose_account).post(whose_account))
        .route("/accounts/{id}", post(sign_in_to_account))
        .route("/manage", get(manage));
    Router::new()
        .nest("/api/trip", trip)
        .nest("/api/iidx", iidx)
        .nest("/api/rbms", rbms)
        .fallback(async || AppError::NotFound)
        .layer(from_fn_with_state(state.clone(), request_log))
        .layer(from_fn_with_state(state.clone(), log_capture))
        .with_state(state)
}

struct Internet {
    server: TestServer,
    sites: String,
    client: reqwest::Client,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

struct Cookie {
    name: String,
    value: String,
    /// The host, or the domain with a dot in front.
    place: String,
}

struct Browser<'a> {
    internet: &'a Internet,
    cookies: Vec<Cookie>,
    /// Who the user is at GitHub and Google.
    identity: (&'static str, &'static str),
    /// Browsers can be told to keep nothing.
    keeps_cookies: bool,
    /// Where all requests come from, instead of somewhere else every time.
    client: Option<&'static str>,
    /// Every address since the last visit began.
    path: Vec<Url>,
}

impl Internet {
    async fn start(name: &str) -> Self {
        let credentials = |scopes: &[&str]| {
            Some(ProviderCredentials {
                client_id: "id".to_owned(),
                client_secret: "secret".to_owned(),
                scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
            })
        };
        let provider = start_provider().await;
        let server = TestServer::start_configured(name, |config| {
            config.base_url = HUB.parse().unwrap();
            config.cookie_domain = Some(".gumyo.net".to_owned());
            config.github = credentials(&[]);
            config.google = credentials(&[
                "https://www.googleapis.com/auth/gmail.modify",
                "https://www.googleapis.com/auth/drive.file",
            ]);
            config.stand_in = Some(provider);
        })
        .await;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let sites_address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, sites(server.state.clone())).into_future());
        Self {
            server,
            sites: sites_address,
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
        }
    }

    fn browser(&self, identity: (&'static str, &'static str)) -> Browser<'_> {
        Browser {
            internet: self,
            cookies: Vec::new(),
            identity,
            keeps_cookies: true,
            client: None,
            path: Vec::new(),
        }
    }

    /// Finds the server behind an address, as the proxy does.
    fn route(&self, url: &Url) -> String {
        let rest = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let path = rest.strip_prefix("/api").unwrap();
        match url.origin().ascii_serialization().as_str() {
            HUB => format!("http://{}{rest}", self.server.address),
            TRIP => format!("{}/api/trip{path}", self.sites),
            IIDX => format!("{}/api/iidx{path}", self.sites),
            RBMS => format!("{}/api/rbms{path}", self.sites),
            other => panic!("nobody answers at {other}"),
        }
    }

    /// Creates an account that is linked to the administrator and one that is linked to nobody.
    async fn open_accounts(&self) {
        self.change("CREATE TABLE test_account (id varchar(36) COLLATE utf8mb4_0900_bin PRIMARY KEY, user_id varchar(36) UNIQUE)")
            .await;
        self.change("INSERT INTO test_account VALUES ('linked', 'compare-user-admin'), ('alone', NULL)")
            .await;
    }

    async fn count(&self, table: &str) -> i64 {
        let count = query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")));
        count.fetch_one(&self.server.database).await.unwrap()
    }

    async fn change(&self, statement: &'static str) {
        query(statement).execute(&self.server.database).await.unwrap();
    }
}

impl Browser<'_> {
    fn keep(&mut self, host: &str, headers: &HeaderMap) {
        for cookie in headers.get_all(header::SET_COOKIE) {
            let cookie = cookie.to_str().unwrap();
            let (name, value) = cookie.split(';').next().unwrap().split_once('=').unwrap();
            let domain = cookie.split("; ").find_map(|part| part.strip_prefix("Domain="));
            if name.starts_with("__Host-") {
                assert!(
                    domain.is_none() && cookie.contains("; Secure") && cookie.contains("; Path=/;"),
                    "{cookie}"
                );
            }
            assert!(cookie.contains("; HttpOnly") && cookie.ends_with("SameSite=Lax"), "{cookie}");
            let place = domain.unwrap_or(host).to_owned();
            self.cookies.retain(|kept| kept.name != name || kept.place != place);
            if self.keeps_cookies && !cookie.contains("Max-Age=0") {
                self.plant(name, value, &place);
            }
        }
    }

    fn plant(&mut self, name: &str, value: &str, place: &str) {
        let (name, value, place) = (name.to_owned(), value.to_owned(), place.to_owned());
        self.cookies.push(Cookie { name, value, place });
    }

    fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies
            .iter()
            .find(|cookie| cookie.name == name)
            .map(|cookie| cookie.value.as_str())
    }

    fn header(&self, host: &str) -> String {
        let is_sent = |cookie: &&Cookie| cookie.place == host || (cookie.place.starts_with('.') && host.ends_with(&cookie.place));
        let cookies = self
            .cookies
            .iter()
            .filter(is_sent)
            .map(|cookie| format!("{}={}", cookie.name, cookie.value));
        cookies.collect::<Vec<_>>().join("; ")
    }

    async fn send(&mut self, method: Method, address: &str, headers: &[(&str, &str)]) -> Answer {
        // Every request comes from somewhere else, so that only the tests of the limit meet it.
        static CLIENTS: AtomicU32 = AtomicU32::new(0x0a00_0000);
        let elsewhere = || Ipv4Addr::from_bits(CLIENTS.fetch_add(1, Ordering::Relaxed)).to_string();
        let client = self.client.map_or_else(elsewhere, str::to_owned);
        let url: Url = address.parse().unwrap();
        let host = url.host_str().unwrap();
        let mut request = self.internet.client.request(method, self.internet.route(&url));
        if !headers.iter().any(|(name, _)| *name == "x-forwarded-for") {
            request = request.header("x-forwarded-for", client);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let cookies = self.header(host);
        if !cookies.is_empty() {
            request = request.header(header::COOKIE, cookies);
        }
        let response = request.send().await.unwrap();
        let answer = Answer {
            status: response.status(),
            headers: response.headers().clone(),
            body: response.text().await.unwrap(),
        };
        self.keep(host, &answer.headers);
        answer
    }

    async fn get(&mut self, address: &str) -> Answer {
        self.send(Method::GET, address, &[]).await
    }

    /// Follows an address until a page of a site is shown, and approves everything that a provider asks.
    async fn visit(&mut self, address: &str) -> Url {
        self.path.clear();
        let mut url: Url = address.parse().unwrap();
        for _ in 0..MAX_REDIRECTS {
            self.path.push(url.clone());
            url = match url.host_str().unwrap() {
                "github.com" | "accounts.google.com" => self.approve(&url),
                _ if url.path().starts_with("/api/") => self.get(url.as_str()).await.location(),
                _ => return url,
            };
        }
        panic!("went in circles: {:?}", self.path);
    }

    fn approve(&self, url: &Url) -> Url {
        let (id, email) = self.identity;
        let mut back: Url = parameter(url, "redirect_uri").unwrap().parse().unwrap();
        back.query_pairs_mut()
            .append_pair("code", &hex::encode(json!({ "id": id, "email": email }).to_string()))
            .append_pair("state", &parameter(url, "state").unwrap());
        back
    }

    /// Goes on until the browser is about to bring a code back to a site.
    async fn fetch_code(&mut self, site: &str) -> Url {
        let mut url: Url = format!("{site}/api/auth/start?provider=github").parse().unwrap();
        for _ in 0..MAX_REDIRECTS {
            url = match url.host_str().unwrap() {
                "github.com" => self.approve(&url),
                _ if parameter(&url, "code").is_some() && url.as_str().starts_with(site) => return url,
                _ => self.get(url.as_str()).await.location(),
            };
        }
        panic!("got no code");
    }

    async fn sign_in(&mut self, site: &str) -> Url {
        self.visit(&format!("{site}/api/auth/start?provider=github&next=/table")).await
    }

    async fn sign_in_to_account(&mut self, id: &str) {
        let answer = self.post(&format!("{RBMS}/api/accounts/{id}"), Some(RBMS)).await;
        assert_eq!(answer.0, StatusCode::OK);
    }

    /// Lets the cookies of the hub go that a real browser would have forgotten by now.
    fn forget(&mut self, name: &str) {
        self.cookies.retain(|cookie| cookie.name != name);
    }

    /// Signs in at the hub itself, as from the blog.
    async fn sign_in_at_hub(&mut self) {
        let request = self
            .internet
            .client
            .post(format!("http://{}/api/auth/sign-in/social", self.internet.server.address))
            .header(header::COOKIE, self.header("api.gumyo.net"))
            .header(header::ORIGIN, "https://blog.gumyo.net")
            .json(&json!({ "provider": "github", "callbackURL": "https://blog.gumyo.net/" }));
        let response = request.send().await.unwrap();
        self.keep("api.gumyo.net", response.headers());
        let body: Value = response.json().await.unwrap();
        let back = self.approve(&body["url"].as_str().unwrap().parse().unwrap());
        assert_eq!(self.get(back.as_str()).await.location().as_str(), "https://blog.gumyo.net/");
    }

    async fn sign_out(&mut self, site: &str) {
        let headers = [
            ("origin", if site == HUB { "https://gumyo.net" } else { site }),
            ("content-type", "application/json"),
        ];
        let answer = self.send(Method::POST, &format!("{site}/api/auth/sign-out"), &headers).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    }

    /// Looks at the sites as somebody else.
    async fn look_as(&mut self, user: &str) {
        let url = format!("{HUB}/api/auth/admin/impersonate-user").parse().unwrap();
        let request = self.internet.client.post(self.internet.route(&url));
        let request = request
            .header(header::COOKIE, self.header("api.gumyo.net"))
            .header(header::ORIGIN, "https://gumyo.net")
            .json(&json!({ "userId": user }));
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        self.keep("api.gumyo.net", response.headers());
    }

    /// Who the browser is at each of the sites and at the hub.
    async fn users(&mut self) -> [Option<String>; 4] {
        [
            self.user(IIDX).await,
            self.user(RBMS).await,
            self.user(TRIP).await,
            self.user(HUB).await,
        ]
    }

    async fn user(&mut self, site: &str) -> Option<String> {
        let answer = self.get(&format!("{site}/api/auth/get-session")).await;
        assert_eq!(answer.status, StatusCode::OK);
        let session: Value = serde_json::from_str(&answer.body).unwrap();
        session["user"]["id"].as_str().map(str::to_owned)
    }

    async fn post(&mut self, address: &str, origin: Option<&str>) -> (StatusCode, Value) {
        let headers: Vec<_> = origin.map(|origin| ("origin", origin)).into_iter().collect();
        let answer = self.send(Method::POST, address, &headers).await;
        let body: Value = serde_json::from_str(&answer.body).unwrap();
        (answer.status, body["error"]["code"].clone())
    }

    fn went_to(&self, host: &str) -> usize {
        self.path.iter().filter(|url| url.host_str() == Some(host)).count()
    }
}

impl Answer {
    fn location(&self) -> Url {
        assert_eq!(self.status, StatusCode::FOUND, "{}", self.body);
        self.headers[header::LOCATION].to_str().unwrap().parse().unwrap()
    }
}

fn parameter(url: &Url, name: &str) -> Option<String> {
    url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

fn at(site: &str, path: &str) -> Url {
    format!("{site}{path}").parse().unwrap()
}

#[tokio::test]
async fn one_visit_to_a_provider_is_enough_for_all_sites() {
    let internet = Internet::start("sso_sites").await;
    let mut browser = internet.browser(NEW_IDENTITY);
    assert_eq!(browser.user(IIDX).await, None);
    assert_eq!(browser.sign_in(IIDX).await, at(IIDX, "/table"));
    assert_eq!(browser.went_to("github.com"), 1);
    let user = browser.user(IIDX).await.unwrap();
    assert_eq!(browser.sign_in(RBMS).await, at(RBMS, "/connect?next=%2Ftable"));
    assert_eq!(browser.sign_in(TRIP).await, at(TRIP, "/table"));
    assert_eq!(browser.went_to("github.com"), 0);
    for site in [IIDX, RBMS, TRIP, HUB] {
        assert_eq!(browser.user(site).await.as_ref(), Some(&user), "{site}");
    }
    let session = browser.get(&format!("{IIDX}/api/auth/get-session")).await;
    assert_eq!(session.headers[header::CACHE_CONTROL], "private, no-store");
    let session: Value = serde_json::from_str(&session.body).unwrap();
    assert_eq!(session["session"].as_object().unwrap().keys().collect::<Vec<_>>(), ["expiresAt"]);
    assert_eq!(session["user"]["role"], "user");
    // Opening the address with the used code again does no harm.
    let used = browser.fetch_code(IIDX).await;
    assert_eq!(browser.get(used.as_str()).await.location(), at(IIDX, "/"));
    assert_eq!(browser.get(used.as_str()).await.location(), at(IIDX, "/"));
    internet.server.stop().await;
}

#[tokio::test]
async fn a_code_works_once_and_for_a_minute() {
    let internet = Internet::start("sso_code").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    let url = browser.fetch_code(IIDX).await;
    let headers = browser.header("iidx.hyns.dev");
    let answers = join_all([(); 12].map(|()| {
        let request = internet.client.get(internet.route(&url)).header(header::COOKIE, headers.as_str());
        async { request.send().await.unwrap().headers().clone() }
    }))
    .await;
    let signed_in = answers.iter().filter(|headers| {
        let mut cookies = headers.get_all(header::SET_COOKIE).iter();
        cookies.any(|cookie| cookie.to_str().unwrap().starts_with("__Host-iidx.session="))
    });
    assert_eq!(signed_in.count(), 1);
    assert_eq!(internet.count("site_session").await, 1);

    let url = browser.fetch_code(IIDX).await;
    let remaining = "SELECT expires_at FROM verification WHERE identifier LIKE 'sso:%'";
    let expires_at: Timestamp = query_scalar(remaining).fetch_one(&internet.server.database).await.unwrap();
    let remaining = expires_at - Timestamp::now();
    assert!(
        remaining <= TimeDelta::seconds(60) && remaining > TimeDelta::seconds(50),
        "{remaining}"
    );
    internet
        .change("UPDATE verification SET expires_at = expires_at - INTERVAL 61 SECOND WHERE identifier LIKE 'sso:%'")
        .await;
    let answer = browser.get(url.as_str()).await;
    assert_eq!(answer.location(), at(IIDX, "/?error=invalid_code"));
    assert_eq!(internet.count("site_session").await, 1);
    internet.server.stop().await;
}

#[tokio::test]
async fn a_code_that_was_seen_without_its_browser_is_lost() {
    let internet = Internet::start("sso_lost").await;
    for is_missing in [true, false] {
        let mut browser = internet.browser(ADMIN_IDENTITY);
        let url = browser.fetch_code(IIDX).await;
        let failure = if is_missing {
            internet.browser(ADMIN_IDENTITY).get(url.as_str()).await
        } else {
            let state = parameter(&url, "state").unwrap();
            browser.get(&url.as_str().replace(&state, &"0".repeat(state.len()))).await
        };
        assert_eq!(failure.location(), at(IIDX, "/?error=state_mismatch"));
        assert!(!failure.headers.contains_key(header::SET_COOKIE));
        assert_eq!(browser.get(url.as_str()).await.location(), at(IIDX, "/?error=invalid_code"));
    }
    assert_eq!(internet.count("site_session").await, 0);
    assert_eq!(internet.count("verification").await, 0);
    internet.server.stop().await;
}

#[tokio::test]
async fn a_code_only_fits_its_site_and_its_browser() {
    let internet = Internet::start("sso_foreign").await;
    // The code of one site, with everything else that another site expects.
    let mut browser = internet.browser(ADMIN_IDENTITY);
    let code = parameter(&browser.fetch_code(IIDX).await, "code").unwrap();
    let state = parameter(&browser.fetch_code(RBMS).await, "state").unwrap();
    let answer = browser.get(&format!("{RBMS}/api/auth/callback?code={code}&state={state}")).await;
    assert_eq!(answer.location(), at(RBMS, "/login?error=invalid_code"));

    // The code of somebody else, brought to a browser that began to sign in as well.
    let mut stranger = internet.browser(NEW_IDENTITY);
    let code = parameter(&stranger.fetch_code(IIDX).await, "code").unwrap();
    let state = parameter(&browser.fetch_code(IIDX).await, "state").unwrap();
    let answer = browser.get(&format!("{IIDX}/api/auth/callback?code={code}&state={state}")).await;
    assert_eq!(answer.location(), at(IIDX, "/?error=invalid_code"));

    // The right state with another verifier.
    let url = browser.fetch_code(IIDX).await;
    let state = parameter(&url, "state").unwrap();
    browser.cookies.retain(|cookie| cookie.name != "__Host-iidx.sso");
    browser.plant("__Host-iidx.sso", &format!("{state}.{}.%252F", token::generate()), "iidx.hyns.dev");
    assert_eq!(browser.get(url.as_str()).await.location(), at(IIDX, "/?error=invalid_code"));

    assert_eq!(browser.cookie("__Host-iidx.session"), None);
    assert_eq!(browser.cookie("__Host-rbms.session"), None);
    assert_eq!(internet.count("site_session").await, 0);
    internet.server.stop().await;
}

#[tokio::test]
async fn only_the_session_of_the_hub_itself_is_handed_over() {
    let internet = Internet::start("sso_foreign_session").await;
    let mut stranger = internet.browser(NEW_IDENTITY);
    stranger.sign_in(TRIP).await;
    let foreign = stranger.cookie(SHARED_COOKIE).unwrap().to_owned();

    // Without a session of its own host, the hub asks the provider.
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.plant(SHARED_COOKIE, &foreign, ".gumyo.net");
    browser.plant("__Secure-better-auth.state", "foreign", ".gumyo.net");
    browser.sign_in(IIDX).await;
    assert_eq!(browser.went_to("github.com"), 1);
    assert_eq!(browser.user(IIDX).await.as_deref(), Some(ADMIN));

    // With one, nothing else counts.
    let rest = browser
        .cookies
        .drain(..)
        .filter(|cookie| cookie.name != SHARED_COOKIE)
        .collect::<Vec<_>>();
    browser.plant(SHARED_COOKIE, &foreign, ".gumyo.net");
    browser.cookies.extend(rest);
    browser.sign_in(RBMS).await;
    assert_eq!(browser.went_to("github.com"), 0);
    assert_eq!(browser.user(RBMS).await.as_deref(), Some(ADMIN));

    // Somebody else's visit to the provider does not end in this browser.
    let begun = format!(
        "{HUB}/api/auth/sso/iidx?state=s&challenge={}&provider=github&fresh=1",
        "c".repeat(43)
    );
    let finished = approved(&stranger.get(&begun).await.location(), NEW_IDENTITY);
    let state = stranger.cookie("__Host-hub.state").unwrap().to_owned();
    let mut victim = internet.browser(ADMIN_IDENTITY);
    victim.plant("__Secure-better-auth.state", &state, ".gumyo.net");
    let answer = victim.get(finished.as_str()).await;
    assert_eq!(parameter(&answer.location(), "error").as_deref(), Some("state_mismatch"));
    assert_eq!(victim.cookie(SHARED_COOKIE), None);
    internet.server.stop().await;
}

/// Where a provider would send whoever approved.
fn approved(url: &Url, (id, email): (&str, &str)) -> Url {
    let mut back: Url = parameter(url, "redirect_uri").unwrap().parse().unwrap();
    back.query_pairs_mut()
        .append_pair("code", &hex::encode(json!({ "id": id, "email": email }).to_string()))
        .append_pair("state", &parameter(url, "state").unwrap());
    back
}

#[tokio::test]
async fn visitors_never_leave_the_site() {
    let internet = Internet::start("sso_next").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.sign_in(IIDX).await;
    for next in [
        "//evil.test",
        "/\\evil.test",
        ".evil.test",
        "@evil.test",
        "https://evil.test",
        "javascript:alert(1)",
    ] {
        let next: String = url::form_urlencoded::byte_serialize(next.as_bytes()).collect();
        for site in [IIDX, TRIP] {
            let arrived = browser.visit(&format!("{site}/api/auth/start?provider=github&next={next}")).await;
            assert_eq!(arrived, at(site, "/"), "{next}");
        }
        assert_eq!(
            browser.visit(&format!("{HUB}/api/auth/sso/trip?next={next}")).await,
            at(TRIP, "/"),
            "{next}"
        );
        let mut stranger = internet.browser(ADMIN_IDENTITY);
        let arrived = stranger
            .visit(&format!("{HUB}/api/auth/sso/trip?provider=github&next={next}"))
            .await;
        assert_eq!(arrived, at(TRIP, "/"), "{next}");
    }
    let arrived = browser
        .visit(&format!("{TRIP}/api/auth/start?provider=github&next=%2Ftrips%3Ftab%3D1"))
        .await;
    assert_eq!(arrived, at(TRIP, "/trips?tab=1"));

    // The path that the browser remembers is checked again.
    let url = browser.fetch_code(IIDX).await;
    let pending = browser.cookie("__Host-iidx.sso").unwrap().rsplit_once('.').unwrap().0.to_owned();
    browser.cookies.retain(|cookie| cookie.name != "__Host-iidx.sso");
    browser.plant("__Host-iidx.sso", &format!("{pending}.%252F%252Fevil.test"), "iidx.hyns.dev");
    assert_eq!(browser.get(url.as_str()).await.location(), at(IIDX, "/"));
    internet.server.stop().await;
}

#[tokio::test]
async fn requests_do_not_decide_where_the_sites_are() {
    let internet = Internet::start("sso_host").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.sign_in(IIDX).await;
    let headers = [
        ("host", "evil.test"),
        ("x-forwarded-host", "evil.test"),
        ("x-forwarded-proto", "http"),
        ("origin", "https://evil.test"),
        ("referer", "https://evil.test/"),
    ];
    let answer = browser
        .send(Method::GET, &format!("{IIDX}/api/auth/start?provider=github"), &headers)
        .await;
    let location = answer.location();
    assert!(
        location.as_str().starts_with("https://api.gumyo.net/api/auth/sso/iidx?"),
        "{location}"
    );
    let answer = browser.send(Method::GET, location.as_str(), &headers).await;
    let location = answer.location();
    assert!(
        location.as_str().starts_with("https://iidx.hyns.dev/api/auth/callback?"),
        "{location}"
    );
    for (name, value) in [(header::CACHE_CONTROL, "no-store"), (header::REFERRER_POLICY, "no-referrer")] {
        assert!(answer.headers[name].to_str().unwrap().contains(value));
    }
    let answer = browser.send(Method::GET, location.as_str(), &headers).await;
    assert_eq!(answer.location(), at(IIDX, "/"));
    assert_eq!(answer.headers[header::REFERRER_POLICY], "no-referrer");

    let mut stranger = internet.browser(ADMIN_IDENTITY);
    let answer = stranger
        .send(Method::GET, &format!("{HUB}/api/auth/sso/trip?provider=github"), &headers)
        .await;
    let redirect_uri = parameter(&answer.location(), "redirect_uri").unwrap();
    assert_eq!(redirect_uri, "https://api.gumyo.net/api/auth/callback/github");
    internet.server.stop().await;
}

#[tokio::test]
async fn explains_what_went_wrong_without_going_in_circles() {
    let internet = Internet::start("sso_failures").await;
    let challenge = "c".repeat(43);
    let mut forgetful = internet.browser(ADMIN_IDENTITY);
    forgetful.keeps_cookies = false;
    // The visit to the provider fails first, because the state is in a cookie as well.
    assert_eq!(forgetful.sign_in(IIDX).await, at(IIDX, "/?error=state_mismatch"));
    let returned = format!("{HUB}/api/auth/sso/iidx?state=s&challenge={challenge}&returned=1");
    let callback = forgetful.get(&returned).await.location();
    assert_eq!(callback, at(IIDX, "/api/auth/callback?state=s&error=cookies_blocked"));
    let returned = forgetful
        .get(&format!("{HUB}/api/auth/sso/trip?next=%2Fa&returned=1"))
        .await
        .location();
    assert_eq!(returned, at(TRIP, "/login?next=%2Fa&error=cookies_blocked"));

    let mut browser = internet.browser(ADMIN_IDENTITY);
    for (provider, code) in [("naver", "provider_not_found"), ("", "provider_not_found")] {
        let arrived = browser
            .visit(&format!("{IIDX}/api/auth/start?provider={provider}&next=/table?tab=1"))
            .await;
        assert_eq!(arrived, at(IIDX, &format!("/table?tab=1&error={code}")));
        let arrived = browser.visit(&format!("{TRIP}/api/auth/start?provider={provider}")).await;
        assert_eq!(arrived, at(TRIP, &format!("/login?error={code}")));
    }
    let callback = browser
        .get(&format!("{HUB}/api/auth/sso/iidx?state=a.b&challenge={challenge}"))
        .await
        .location();
    assert_eq!(callback, at(IIDX, "/api/auth/callback?error=invalid_request"));
    assert_eq!(
        browser.get(&format!("{HUB}/api/auth/sso/nowhere")).await.status,
        StatusCode::NOT_FOUND
    );

    // Somebody who refuses at the provider returns to the page they came from.
    let started = browser
        .get(&format!("{IIDX}/api/auth/start?provider=github&next=/table"))
        .await
        .location();
    let mut back: Url = parameter(&browser.get(started.as_str()).await.location(), "redirect_uri")
        .unwrap()
        .parse()
        .unwrap();
    let state = browser.cookie("__Host-hub.state").unwrap().split('.').next().unwrap().to_owned();
    back.query_pairs_mut()
        .append_pair("error", "access_denied")
        .append_pair("state", &state);
    assert_eq!(browser.visit(back.as_str()).await, at(IIDX, "/table?error=access_denied"));

    // A banned user learns why nothing happens.
    internet
        .change("UPDATE user SET banned = TRUE WHERE id = 'compare-user-admin'")
        .await;
    assert_eq!(browser.sign_in(IIDX).await, at(IIDX, "/table?error=BANNED_USER"));
    // The page to sign in on is in the language of the one that they asked for, and leads there again.
    for (next, page, kept) in [
        ("/en/folders", "/en/login", Some("/en/folders")),
        ("/folders?a=1", "/login", Some("/folders?a=1")),
        ("/ja", "/ja/login", None),
        ("/", "/login", None),
        ("//evil.test", "/login", None),
        ("/en/login?next=//evil.test", "/en/login", None),
    ] {
        let next: String = url::form_urlencoded::byte_serialize(next.as_bytes()).collect();
        for site in [RBMS, TRIP] {
            let arrived = browser.visit(&format!("{site}/api/auth/start?provider=github&next={next}")).await;
            assert_eq!((arrived.origin(), arrived.path()), (at(site, "/").origin(), page), "{next}");
            assert_eq!(parameter(&arrived, "next").as_deref(), kept, "{next}");
            assert_eq!(parameter(&arrived, "error").as_deref(), Some("BANNED_USER"));
        }
    }
    internet.server.stop().await;
}

#[tokio::test]
async fn a_fresh_session_replaces_the_one_of_the_browser() {
    let internet = Internet::start("sso_fresh").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.sign_in(IIDX).await;
    browser.sign_in(RBMS).await;
    internet
        .change("UPDATE session SET created_at = created_at - INTERVAL 2 DAY WHERE user_id = 'compare-user-admin'")
        .await;
    let before = internet.count("session").await;
    let arrived = browser
        .visit(&format!("{RBMS}/api/auth/start?provider=github&next=/a&fresh=1"))
        .await;
    assert_eq!((arrived, browser.went_to("github.com")), (at(RBMS, "/connect?next=%2Fa"), 1));
    // The rest of the browser follows, so there is still one session to end.
    assert_eq!(internet.count("session").await, before);
    let sessions: Vec<(String, Timestamp)> = query_as(
        "SELECT site_session.site, session.created_at FROM site_session JOIN session ON session.id = site_session.hub_session_id ORDER BY 1",
    )
    .fetch_all(&internet.server.database)
    .await
    .unwrap();
    assert_eq!(sessions.iter().map(|(site, _)| site.as_str()).collect::<Vec<_>>(), ["iidx", "rbms"]);
    assert!(
        sessions
            .iter()
            .all(|(_, created_at)| Timestamp::now() - *created_at < TimeDelta::minutes(5))
    );
    assert_eq!(browser.user(IIDX).await.as_deref(), Some(ADMIN));
    assert_eq!(
        browser.post(&format!("{RBMS}/api/auth/sign-out"), Some(RBMS)).await.0,
        StatusCode::OK
    );
    assert_eq!(browser.user(IIDX).await, None);

    let arrived = browser
        .visit(&format!("{TRIP}/api/auth/start?provider=github&next=/a&fresh=1"))
        .await;
    assert_eq!((arrived, browser.went_to("github.com")), (at(TRIP, "/a"), 1));
    internet.server.stop().await;
}

/// Everything that a provider gave the hub for an account, except for when it was last changed.
async fn tokens(internet: &Internet) -> Vec<[Option<String>; 5]> {
    let accounts = query_as::<_, (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)>(
        "SELECT access_token, refresh_token, id_token, CAST(access_token_expires_at AS CHAR), scope FROM account ORDER BY id",
    );
    let accounts = accounts.fetch_all(&internet.server.database).await.unwrap();
    accounts.into_iter().map(|(a, b, c, d, e)| [a, b, c, d, e]).collect()
}

#[tokio::test]
async fn only_asks_google_who_the_visitor_is() {
    let internet = Internet::start("sso_scopes").await;
    internet
        .change("UPDATE account SET access_token = 'a', refresh_token = 'r', id_token = 'i', access_token_expires_at = '2030-01-01'")
        .await;
    let before = tokens(&internet).await;
    let mut browser = internet.browser(("2002", "admin@example.test"));
    for site in [IIDX, TRIP] {
        browser.cookies.clear();
        browser.visit(&format!("{site}/api/auth/start?provider=google")).await;
        let google = browser
            .path
            .iter()
            .find(|url| url.host_str() == Some("accounts.google.com"))
            .unwrap();
        assert_eq!(parameter(google, "scope").as_deref(), Some("email profile openid"));
        assert!(!google.as_str().contains("gmail") && !google.as_str().contains("drive"), "{google}");
        assert_eq!(parameter(google, "include_granted_scopes"), None);
        assert_eq!(browser.user(site).await.as_deref(), Some(ADMIN));
    }
    assert_eq!(tokens(&internet).await, before);

    // Somebody new has no tokens at all.
    let mut newcomer = internet.browser(NEW_IDENTITY);
    newcomer.visit(&format!("{IIDX}/api/auth/start?provider=google")).await;
    let id = newcomer.user(IIDX).await.unwrap();
    let stored: (Option<String>, Option<String>) = query_as("SELECT access_token, scope FROM account WHERE user_id = ?")
        .bind(id)
        .fetch_one(&internet.server.database)
        .await
        .unwrap();
    assert_eq!(stored, (None, None));
    internet.server.stop().await;
}

#[tokio::test]
async fn linking_again_adds_what_google_allows() {
    let internet = Internet::start("sso_link_scopes").await;
    let mut browser = internet.browser(("2002", "admin@example.test"));
    let scope = async |id: &str| -> Option<String> {
        let scope = query_scalar("SELECT scope FROM account WHERE provider_id = 'google' AND account_id = ?").bind(id);
        scope.fetch_one(&internet.server.database).await.unwrap()
    };
    browser.visit(&format!("{IIDX}/api/auth/start?provider=google")).await;
    let hub = format!("http://{}/api/auth", internet.server.address);
    let begin = async |browser: &mut Browser<'_>, path: &str, granted: &str| {
        let request = internet
            .client
            .post(format!("{hub}{path}"))
            .header(header::COOKIE, browser.header("api.gumyo.net"))
            .header(header::ORIGIN, "https://mail.gumyo.net")
            .json(&json!({ "provider": "google", "callbackURL": "https://mail.gumyo.net/" }));
        let response = request.send().await.unwrap();
        browser.keep("api.gumyo.net", response.headers());
        let body: Value = response.json().await.unwrap();
        let url: Url = body["url"].as_str().unwrap_or_else(|| panic!("{path}: {body}")).parse().unwrap();
        let (id, email) = browser.identity;
        let mut back: Url = parameter(&url, "redirect_uri").unwrap().parse().unwrap();
        back.query_pairs_mut()
            .append_pair(
                "code",
                &hex::encode(json!({ "id": id, "email": email, "scope": granted }).to_string()),
            )
            .append_pair("state", &parameter(&url, "state").unwrap());
        assert_eq!(browser.get(back.as_str()).await.location().as_str(), "https://mail.gumyo.net/");
    };
    internet
        .change("UPDATE account SET scope = 'openid,email,profile' WHERE provider_id = 'google'")
        .await;
    begin(&mut browser, "/link-social", "email gmail.modify").await;
    assert_eq!(scope("2002").await.as_deref(), Some("openid,email,profile,gmail.modify"));
    begin(&mut browser, "/link-social", "openid drive.file").await;
    let all = "openid,email,profile,gmail.modify,drive.file";
    assert_eq!(scope("2002").await.as_deref(), Some(all));
    // Signing in changes nothing, as in the original.
    begin(&mut browser, "/sign-in/social", "openid other").await;
    assert_eq!(scope("2002").await.as_deref(), Some(all));

    // Somebody who came through a site has no scopes until the hub gets tokens for the first time.
    let mut newcomer = internet.browser(NEW_IDENTITY);
    newcomer.visit(&format!("{IIDX}/api/auth/start?provider=google")).await;
    assert_eq!(scope("900").await, None);
    begin(&mut newcomer, "/sign-in/social", "openid gmail.modify").await;
    assert_eq!(scope("900").await.as_deref(), Some("openid,gmail.modify"));
    internet.server.stop().await;
}

#[tokio::test]
async fn signing_out_anywhere_signs_the_browser_out_everywhere() {
    let internet = Internet::start("sso_sign_out").await;
    let sites = [IIDX, RBMS, TRIP];
    let mut other = internet.browser(ADMIN_IDENTITY);
    for site in sites {
        other.sign_in(site).await;
    }
    for left in [IIDX, TRIP, HUB] {
        let mut browser = internet.browser(ADMIN_IDENTITY);
        for site in sites {
            browser.sign_in(site).await;
        }
        browser.sign_out(left).await;
        for site in [IIDX, RBMS, TRIP, HUB] {
            assert_eq!(browser.user(site).await, None, "{left} {site}");
        }
        // The cookie that is left does not help either.
        browser.visit(&format!("{IIDX}/api/auth/start?provider=github")).await;
        assert_eq!(browser.went_to("github.com"), 1);
    }
    for site in [IIDX, RBMS, TRIP, HUB] {
        assert_eq!(other.user(site).await.as_deref(), Some(ADMIN), "{site}");
    }

    let mut victim = internet.browser(NEW_IDENTITY);
    for site in sites {
        victim.sign_in(site).await;
    }
    let id = victim.user(HUB).await.unwrap();
    let banned = internet
        .client
        .post(format!("http://{}/api/auth/admin/ban-user", internet.server.address))
        .header(header::COOKIE, other.header("api.gumyo.net"))
        .header(header::ORIGIN, "https://gumyo.net")
        .json(&json!({ "userId": id }))
        .send()
        .await
        .unwrap();
    assert_eq!(banned.status(), StatusCode::OK);
    for site in [IIDX, RBMS, TRIP, HUB] {
        assert_eq!(victim.user(site).await, None, "{site}");
    }
    internet.server.stop().await;
}

#[tokio::test]
async fn using_a_site_keeps_the_hub_signed_in() {
    let internet = Internet::start("sso_extend").await;
    let mut browser = internet.browser(NEW_IDENTITY);
    browser.sign_in(IIDX).await;
    let ends = || async {
        let ends: (Timestamp, Timestamp) = query_as(
            "SELECT site_session.expires_at, session.expires_at FROM site_session JOIN session ON session.id = site_session.hub_session_id",
        )
        .fetch_one(&internet.server.database)
        .await
        .unwrap();
        (ends.0 - Timestamp::now(), ends.1 - Timestamp::now())
    };
    // Nothing happens on the first day, and later only once.
    let session = format!("{IIDX}/api/auth/get-session");
    assert!(!browser.get(&session).await.headers.contains_key(header::SET_COOKIE));
    for _ in 0..4 {
        // Six days without the hub, over and over.
        internet
            .change(
                "UPDATE site_session JOIN session ON session.id = site_session.hub_session_id
                 SET site_session.expires_at = site_session.expires_at - INTERVAL 6 DAY, session.expires_at = session.expires_at - INTERVAL 6 DAY,
                     session.updated_at = session.updated_at - INTERVAL 6 DAY",
            )
            .await;
        let silent = browser.get(&format!("{session}?disableRefresh=true")).await;
        assert!(!silent.headers.contains_key(header::SET_COOKIE));
        assert!(ends().await.1 < TimeDelta::days(2));
        assert!(browser.get(&session).await.headers.contains_key(header::SET_COOKIE));
        let (site, hub) = ends().await;
        assert!(site > TimeDelta::days(6) && hub > TimeDelta::days(6), "{site} {hub}");
        assert!(!browser.get(&session).await.headers.contains_key(header::SET_COOKIE));
    }
    // The hub still renews its own cookie, which the site could not do.
    let hub = browser.get(&format!("{HUB}/api/auth/get-session")).await;
    assert!(hub.headers.contains_key(header::SET_COOKIE));
    let hub = browser.get(&format!("{HUB}/api/auth/get-session")).await;
    assert!(!hub.headers.contains_key(header::SET_COOKIE));
    internet.server.stop().await;
}

#[tokio::test]
async fn sessions_only_count_where_they_belong() {
    let internet = Internet::start("sso_apart").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.sign_in(IIDX).await;
    let shared = format!("{SHARED_COOKIE}={}", browser.cookie(SHARED_COOKIE).unwrap());
    let own = browser.cookie("__Host-iidx.session").unwrap().to_owned();
    let mut expected = Vec::new();
    for (address, cookie, status) in [
        (format!("{IIDX}/api/private"), shared.clone(), 401),
        (format!("{RBMS}/api/private"), shared.clone(), 401),
        (format!("{TRIP}/api/private"), shared.clone(), 200),
        (format!("{HUB}/api/me/overview"), shared, 200),
        (format!("{IIDX}/api/private"), format!("__Host-iidx.session={own}"), 200),
        (format!("{HUB}/api/me/overview"), format!("__Host-iidx.session={own}"), 401),
        (format!("{TRIP}/api/private"), format!("__Host-iidx.session={own}"), 401),
        (format!("{RBMS}/api/private"), format!("__Host-rbms.session={own}"), 401),
    ] {
        let url = internet.route(&address.parse().unwrap());
        let response = internet.client.get(url).header(header::COOKIE, &cookie).send().await.unwrap();
        if response.status() != status {
            expected.push(format!("{address} {cookie}: {}", response.status()));
        }
    }
    assert!(expected.is_empty(), "{expected:?}");

    // Neither the hub nor its administration is reachable through a site.
    for path in ["admin/list-users", "list-sessions", "callback"] {
        let answer = browser.get(&format!("{TRIP}/api/auth/{path}")).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
    }
    let real = internet.server.get(crate::testing::Actor::Admin, "/api/trip/auth/admin/list-users");
    assert_ne!(real.await.status, StatusCode::OK);
    internet.server.stop().await;
}

#[tokio::test]
async fn administrators_do_not_act_as_somebody_else() {
    let internet = Internet::start("sso_impersonate").await;
    let mut admin = internet.browser(ADMIN_IDENTITY);
    admin.sign_in(TRIP).await;
    admin.look_as(USER).await;

    assert_eq!(admin.user(TRIP).await.as_deref(), Some(USER));
    assert_eq!(admin.get(&format!("{TRIP}/api/private")).await.status, StatusCode::OK);
    for origin in [Some(TRIP), None] {
        let answer = admin.post(&format!("{TRIP}/api/private"), origin).await;
        assert_eq!(answer, (StatusCode::FORBIDDEN, json!("IMPERSONATING")));
    }
    // The other sites only know the administrator.
    admin.sign_in(IIDX).await;
    assert_eq!(admin.user(IIDX).await.as_deref(), Some(ADMIN));

    // Even if the hub had such a session for its own host, it would not hand it over.
    internet
        .change("UPDATE session SET impersonated_by = 'compare-user-admin' WHERE user_id = 'compare-user-admin'")
        .await;
    assert_eq!(admin.sign_in(IIDX).await, at(IIDX, "/table?error=impersonating"));
    internet.server.stop().await;
}

#[tokio::test]
async fn only_the_site_itself_changes_something() {
    let internet = Internet::start("sso_origin").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    for site in [IIDX, RBMS, TRIP] {
        browser.sign_in(site).await;
    }
    for site in [IIDX, RBMS, TRIP] {
        for path in ["private", "auth/sign-out"] {
            for origin in ["null", "https://evil.gumyo.net", "https://gumyo.net", "https://evil.test"] {
                let answer = browser.post(&format!("{site}/api/{path}"), Some(origin)).await;
                assert_eq!(answer, (StatusCode::FORBIDDEN, json!("FOREIGN_ORIGIN")), "{site} {path} {origin}");
            }
            if site != TRIP {
                let answer = browser.post(&format!("{site}/api/{path}"), None).await;
                assert_eq!(answer, (StatusCode::FORBIDDEN, json!("FOREIGN_ORIGIN")), "{site} {path}");
            }
        }
        assert_eq!(
            browser.post(&format!("{site}/api/private"), Some(site)).await.0,
            StatusCode::OK,
            "{site}"
        );
        // The origin counts before the session does.
        let mut stranger = internet.browser(ADMIN_IDENTITY);
        let answer = stranger.post(&format!("{site}/api/private"), Some("null")).await;
        assert_eq!(answer, (StatusCode::FORBIDDEN, json!("FOREIGN_ORIGIN")));
        assert_eq!(
            stranger.post(&format!("{site}/api/private"), Some(site)).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(browser.post(&format!("{TRIP}/api/private"), None).await.0, StatusCode::OK);
    internet.server.stop().await;
}

#[tokio::test]
async fn limits_how_often_a_visitor_is_handed_over() {
    let internet = Internet::start("sso_limit").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    let mut hand_over = async |site: &str, client: &str| {
        let url = format!("{HUB}/api/auth/sso/{site}?provider=github");
        let answer = browser.send(Method::GET, &url, &[("x-forwarded-for", client)]).await;
        (
            answer.status,
            answer.headers.get(header::LOCATION).map(|url| url.to_str().unwrap().to_owned()),
        )
    };
    let is_refused = |(status, location): (StatusCode, Option<String>)| {
        assert_eq!(status, StatusCode::FOUND);
        location.unwrap().ends_with("error=too_many_requests")
    };
    for site in ["iidx", "trip"].into_iter().cycle().take(10) {
        assert!(!is_refused(hand_over(site, "203.0.113.9").await));
    }
    assert!(is_refused(hand_over("rbms", "203.0.113.9").await));
    assert!(is_refused(hand_over("trip", "203.0.113.9").await));
    assert_eq!(hand_over("nowhere", "203.0.113.9").await.0, StatusCode::TOO_MANY_REQUESTS);
    assert!(!is_refused(hand_over("rbms", "203.0.113.10").await));
    internet.server.stop().await;
}

/// A browser shows whatever it gets, and nobody can read what is meant for programs.
#[tokio::test]
async fn visitors_return_to_the_site_when_the_hub_cannot_go_on() {
    let internet = Internet::start("sso_unavailable").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.sign_in(IIDX).await;
    browser.client = Some("203.0.113.76");
    for _ in 0..10 {
        browser.get(&format!("{HUB}/api/auth/sso/trip?next=%2Fa")).await;
    }
    let trip = format!("{TRIP}/api/auth/start?provider=github&next=%2Ftrips%3Ftab%3D1");
    let iidx = format!("{IIDX}/api/auth/start?provider=github&fresh=1&next=%2Ftable%3Ftab%3D1");
    let expect_reason = async |browser: &mut Browser, code: &str| {
        let arrived = browser.visit(&trip).await;
        assert_eq!(arrived, at(TRIP, &format!("/login?next=%2Ftrips%3Ftab%3D1&error={code}")));
        // The site knows the page and recognizes the browser from its own cookie.
        assert_eq!(browser.visit(&iidx).await, at(IIDX, &format!("/table?tab=1&error={code}")));
        for next in ["//evil.test", "https://evil.test/a", "/%5Cevil.test", "/login?next=//evil.test"] {
            let next: String = url::form_urlencoded::byte_serialize(next.as_bytes()).collect();
            let answer = browser.get(&format!("{HUB}/api/auth/sso/trip?provider=github&next={next}")).await;
            assert_eq!(answer.location(), at(TRIP, &format!("/login?error={code}")), "{next}");
            assert!(answer.headers[header::CACHE_CONTROL].to_str().unwrap().contains("no-store"));
        }
    };
    expect_reason(&mut browser, "too_many_requests").await;
    let answer = browser.get(&format!("{HUB}/api/auth/sso/iidx?state=//evil.test&challenge=c")).await;
    assert_eq!(answer.location(), at(IIDX, "/api/auth/callback?error=too_many_requests"));

    let mut visitor = internet.browser(ADMIN_IDENTITY);
    internet.server.database.close().await;
    expect_reason(&mut visitor, "internal_error").await;
    internet.server.stop().await;
}

#[tokio::test]
async fn records_name_no_secrets() {
    let internet = Internet::start("sso_records").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    let url = browser.fetch_code(IIDX).await;
    let (code, state) = (parameter(&url, "code").unwrap(), parameter(&url, "state").unwrap());
    browser.get(url.as_str()).await;
    // A request that fails leaves more behind.
    let broken = browser
        .get(&format!("{IIDX}/api/auth/callback?code={code}&state={state}&code=again"))
        .await;
    assert_eq!(broken.status, StatusCode::BAD_REQUEST);
    internet.server.settle().await;
    let mut records = Vec::new();
    for query in [
        "SELECT CONCAT_WS(' ', path, user_agent, error_code) FROM api_request_log",
        "SELECT CONCAT_WS(' ', error_code, error_description, details) FROM log_events WHERE source = 'server'",
    ] {
        let found: Vec<String> = query_scalar(query).fetch_all(&internet.server.database).await.unwrap();
        records.extend(found);
    }
    assert!(
        records.iter().any(|record| record.contains("/api/iidx/auth/callback")),
        "{records:?}"
    );
    assert!(records.iter().any(|record| record.contains("/api/auth/sso/iidx")), "{records:?}");
    let session = browser.cookie("__Host-iidx.session").unwrap();
    for secret in [code.as_str(), &state, session, "code=", "state="] {
        assert!(records.iter().all(|record| !record.contains(secret)), "{secret}: {records:?}");
    }
    internet.server.stop().await;
}

#[tokio::test]
async fn api_tokens_stand_for_users_of_the_hub() {
    let internet = Internet::start("sso_api_tokens").await;
    let manage = async |token: &str| {
        let url = internet.route(&format!("{RBMS}/api/manage").parse().unwrap());
        let response = internet.client.get(url).bearer_auth(token).send().await.unwrap();
        response.status().as_u16()
    };
    assert_eq!(manage("api-token-admin").await, 200);
    let used: Timestamp = query_scalar("SELECT last_used_at FROM api_token WHERE id = 1")
        .fetch_one(&internet.server.database)
        .await
        .unwrap();
    assert!(Timestamp::now() - used < TimeDelta::minutes(1));
    assert_eq!(manage("api-token-user").await, 403);
    // What a game sends is a token of another table.
    for token in ["", "nothing", "a-token-of-a-game"] {
        assert_eq!(manage(token).await, 401, "{token}");
    }
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.sign_in(RBMS).await;
    assert_eq!(browser.get(&format!("{RBMS}/api/manage")).await.status, StatusCode::UNAUTHORIZED);

    for (change, undo) in [
        (
            "UPDATE user SET banned = TRUE WHERE id = 'compare-user-admin'",
            "UPDATE user SET banned = FALSE WHERE id = 'compare-user-admin'",
        ),
        (
            "UPDATE api_token SET expires_at = NOW() - INTERVAL 1 SECOND WHERE id = 1",
            "UPDATE api_token SET expires_at = NULL WHERE id = 1",
        ),
    ] {
        internet.change(change).await;
        assert_eq!(manage("api-token-admin").await, 401, "{change}");
        internet.change(undo).await;
        assert_eq!(manage("api-token-admin").await, 200, "{undo}");
    }
    internet
        .change("UPDATE user SET banned = TRUE, ban_expires = NOW() - INTERVAL 1 DAY WHERE id = 'compare-user-admin'")
        .await;
    assert_eq!(manage("api-token-admin").await, 200);
    internet.change("DELETE FROM api_token WHERE id = 1").await;
    assert_eq!(manage("api-token-admin").await, 401);
    internet.server.stop().await;
}

#[tokio::test]
async fn revoking_access_ends_everything_at_once() {
    let internet = Internet::start("sso_revoke").await;
    let mut browsers = [internet.browser(ADMIN_IDENTITY), internet.browser(ADMIN_IDENTITY)];
    for browser in &mut browsers {
        for site in [IIDX, RBMS, TRIP] {
            browser.sign_in(site).await;
        }
    }
    let waiting = browsers[0].fetch_code(IIDX).await;
    let database_url = internet.server.database_url.as_str();
    assert!(revoke_access(database_url, "nobody", Vec::new()).await.is_err());
    let mut output = Vec::new();
    revoke_access(database_url, ADMIN, &mut output).await.unwrap();
    let output = String::from_utf8(output).unwrap();
    // The seed has one more session of the hub.
    for line in ["사이트의 로그인 4개", "hub 의 로그인 3개", "hub 의 API 토큰 1개"] {
        assert!(output.contains(line), "{output}");
    }
    for browser in &mut browsers {
        for address in [IIDX, RBMS, TRIP].map(|site| format!("{site}/api/private")) {
            assert_eq!(browser.get(&address).await.status, StatusCode::UNAUTHORIZED, "{address}");
        }
        assert_eq!(
            browser.get(&format!("{HUB}/api/me/overview")).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    let answer = browsers[0].get(waiting.as_str()).await;
    assert_eq!(answer.location(), at(IIDX, "/?error=session_ended"));
    let url = internet.route(&format!("{RBMS}/api/manage").parse().unwrap());
    let answer = internet.client.get(url).bearer_auth("api-token-admin").send().await.unwrap();
    assert_eq!(answer.status(), StatusCode::UNAUTHORIZED);
    internet.server.stop().await;
}

const NOBODY: [Option<String>; 4] = [None, None, None, None];

/// The same user everywhere.
fn everywhere(user: &str) -> [Option<String>; 4] {
    [(); 4].map(|()| Some(user.to_owned()))
}

#[tokio::test]
async fn passwords_open_sessions_of_the_site_alone() {
    let internet = Internet::start("sso_account").await;
    internet.open_accounts().await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    let session = format!("{RBMS}/api/auth/get-session");
    for id in ["alone", "linked"] {
        browser.sign_in_to_account(id).await;
        for _ in 0..2 {
            let answer = browser.get(&session).await;
            assert!(!answer.headers.contains_key(header::SET_COOKIE));
            let body: Value = serde_json::from_str(&answer.body).unwrap();
            assert_eq!(body["user"], json!({ "id": id, "role": "user" }));
        }
        assert_eq!(browser.users().await, [None, Some(id.to_owned()), None, None]);
        // Only the account is known, also if the hub knows an administrator who has it.
        assert_eq!(
            browser.get(&format!("{RBMS}/api/account")).await.body,
            json!([id, true]).to_string()
        );
        assert_eq!(browser.get(&format!("{RBMS}/api/private")).await.status, StatusCode::UNAUTHORIZED);
        for (origin, status) in [(Some(RBMS), 200), (Some(IIDX), 403), (Some("null"), 403), (None, 403)] {
            let answer = browser.post(&format!("{RBMS}/api/account"), origin).await;
            assert_eq!(answer.0, status, "{origin:?}");
        }
        assert_eq!(internet.count("site_session").await, 1);
    }

    // Six days later, over and over.
    for _ in 0..2 {
        internet
            .change("UPDATE site_session SET expires_at = expires_at - INTERVAL 6 DAY")
            .await;
        let silent = browser.get(&format!("{session}?disableRefresh=true")).await;
        assert!(!silent.headers.contains_key(header::SET_COOKIE));
        assert!(browser.get(&session).await.headers.contains_key(header::SET_COOKIE));
        assert!(!browser.get(&session).await.headers.contains_key(header::SET_COOKIE));
    }

    // The token is worth nothing at another site, nor after signing out.
    let token = browser.cookie("__Host-rbms.session").unwrap().to_owned();
    browser.plant("__Host-iidx.session", &token, "iidx.hyns.dev");
    assert_eq!(browser.user(IIDX).await, None);
    browser.sign_out(RBMS).await;
    assert_eq!(internet.count("site_session").await, 0);
    browser.plant("__Host-rbms.session", &token, "bms.hyuns.uk");
    assert_eq!(browser.users().await, NOBODY);
    assert_eq!(browser.get(&format!("{RBMS}/api/account")).await.status, StatusCode::UNAUTHORIZED);
    internet.server.stop().await;
}

#[tokio::test]
async fn accounts_are_also_found_through_the_hub() {
    let internet = Internet::start("sso_account_hub").await;
    internet.open_accounts().await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.sign_in(RBMS).await;
    assert_eq!(browser.get(&format!("{RBMS}/api/account")).await.body, r#"["linked",false]"#);
    let mut stranger = internet.browser(NEW_IDENTITY);
    stranger.sign_in(RBMS).await;
    assert!(stranger.user(RBMS).await.is_some());
    assert_eq!(stranger.get(&format!("{RBMS}/api/account")).await.status, StatusCode::UNAUTHORIZED);
    internet.server.stop().await;
}

#[tokio::test]
async fn signing_in_another_way_leaves_nobody_behind() {
    let internet = Internet::start("sso_account_switch").await;
    internet.open_accounts().await;
    let mut browser = internet.browser(NEW_IDENTITY);
    for site in [IIDX, RBMS, TRIP] {
        browser.sign_in(site).await;
    }
    let sessions = internet.count("session").await;
    browser.sign_in_to_account("alone").await;
    assert_eq!(browser.users().await, [None, Some("alone".to_owned()), None, None]);
    assert_eq!(internet.count("site_session").await, 1);
    assert_eq!(internet.count("session").await, sessions - 1);
    browser.sign_out(RBMS).await;
    browser.sign_in(RBMS).await;
    assert_eq!(browser.went_to("github.com"), 1);

    browser.sign_in_to_account("alone").await;
    browser.sign_in(RBMS).await;
    assert_eq!(internet.count("site_session").await, 1);
    let user = browser.user(HUB).await;
    assert!(user.is_some());
    assert_eq!(browser.user(RBMS).await, user);
    internet.server.stop().await;
}

#[tokio::test]
async fn sessions_of_accounts_end_with_what_they_stand_for() {
    let internet = Internet::start("sso_account_end").await;
    internet.open_accounts().await;
    let database = &internet.server.database;
    let mut browsers = [(); 3].map(|()| internet.browser(ADMIN_IDENTITY));
    for browser in &mut browsers {
        browser.sign_in_to_account("linked").await;
    }
    let mut alone = internet.browser(NEW_IDENTITY);
    alone.sign_in_to_account("alone").await;
    let ban = "UPDATE user SET banned = TRUE WHERE id = 'compare-user-admin'";
    internet.change(ban).await;
    assert_eq!(browsers[0].users().await, NOBODY);
    assert_eq!(
        browsers[0].get(&format!("{RBMS}/api/account")).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert!(alone.user(RBMS).await.is_some());
    internet
        .change("UPDATE user SET banned = FALSE WHERE id = 'compare-user-admin'")
        .await;

    // A new password ends all others.
    let headers = HeaderMap::from_iter([(header::COOKIE, browsers[0].header("bms.hyuns.uk").parse().unwrap())]);
    let kept = internet.server.state.sites.at(Site::Rbms).unwrap().session_hash(&headers);
    let mut transaction = database.begin().await.unwrap();
    end_all_of_account(&mut transaction, Site::Iidx, "linked", None).await.unwrap();
    end_all_of_account(&mut transaction, Site::Rbms, "linked", kept.as_deref())
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert!(browsers[0].user(RBMS).await.is_some());
    assert_eq!(browsers[1].user(RBMS).await, None);
    let mut transaction = database.begin().await.unwrap();
    end_all_of_account(&mut transaction, Site::Rbms, "linked", None).await.unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(browsers[0].user(RBMS).await, None);
    assert!(alone.user(RBMS).await.is_some());

    // This is how an application adds the accounts of a user to what is revoked.
    browsers[0].sign_in_to_account("linked").await;
    let revoked = query(
        "DELETE site_session FROM site_session JOIN test_account ON test_account.id = site_session.account_id
         WHERE site_session.site = 'rbms' AND test_account.user_id = ?",
    );
    let revoked = revoked.bind(ADMIN).execute(database).await.unwrap();
    assert_eq!(revoked.rows_affected(), 1);

    // Nothing else would ever delete a session that nobody uses.
    internet.change("UPDATE site_session SET expires_at = NOW() - INTERVAL 2 DAY").await;
    assert_eq!(alone.user(RBMS).await, None);
    alone.sign_in_to_account("alone").await;
    let deleted = delete_expired(database, Timestamp::now() - TimeDelta::days(1)).await.unwrap();
    assert_eq!((deleted, internet.count("site_session").await), (1, 1));
    assert!(alone.user(RBMS).await.is_some());
    internet.server.stop().await;
}

#[tokio::test]
async fn a_session_belongs_to_a_user_or_to_an_account() {
    let internet = Internet::start("sso_account_check").await;
    let insert = async |user: Option<&str>, session: Option<&str>, account: Option<&str>| {
        let statement = "INSERT INTO site_session (token_hash, site, user_id, hub_session_id, account_id, expires_at) VALUES (?, 'rbms', ?, ?, ?, NOW())";
        let statement = query(statement)
            .bind(token::hash(&token::generate()))
            .bind(user)
            .bind(session)
            .bind(account);
        statement.execute(&internet.server.database).await.map_err(|error| {
            let error = error.into_database_error().unwrap();
            error.downcast_ref::<sqlx::mysql::MySqlDatabaseError>().number()
        })
    };
    let session: String = query_scalar("SELECT id FROM session WHERE user_id = 'compare-user-admin' LIMIT 1")
        .fetch_one(&internet.server.database)
        .await
        .unwrap();
    let session = Some(session.as_str());
    assert!(insert(Some(ADMIN), session, None).await.is_ok());
    assert!(insert(None, None, Some("a")).await.is_ok());
    for (user, session, account) in [
        (None, None, None),
        (Some(ADMIN), None, None),
        (None, session, None),
        (Some(ADMIN), session, Some("a")),
        (Some(ADMIN), None, Some("a")),
        (None, session, Some("a")),
    ] {
        assert_eq!(
            insert(user, session, account).await.unwrap_err(),
            3819,
            "{user:?} {session:?} {account:?}"
        );
    }
    internet.server.stop().await;
}

#[tokio::test]
async fn a_browser_only_ever_has_one_session_of_the_hub() {
    let internet = Internet::start("sso_one_session").await;
    let mut browser = internet.browser(NEW_IDENTITY);
    browser.sign_in(IIDX).await;
    let id = browser.user(HUB).await.unwrap();
    let count = "SELECT COUNT(*) FROM session WHERE user_id = ?";
    let sessions = async || -> i64 { query_scalar(count).bind(&id).fetch_one(&internet.server.database).await.unwrap() };

    // The hub renews its own cookie next to the shared one, when it answers itself or hands somebody over.
    let a_day_later = "UPDATE session SET expires_at = expires_at - INTERVAL 25 HOUR, updated_at = updated_at - INTERVAL 25 HOUR";
    internet.change(a_day_later).await;
    let answer = browser.get(&format!("{HUB}/api/auth/get-session")).await;
    let renewed = |answer: &Answer| {
        let cookies = answer.headers.get_all(header::SET_COOKIE).iter();
        cookies
            .map(|cookie| cookie.to_str().unwrap().split('=').next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(renewed(&answer), [SHARED_COOKIE, "__Host-hub.session"]);
    let begun = browser.get(&format!("{RBMS}/api/auth/start?provider=github")).await.location();
    assert_eq!(renewed(&browser.get(begun.as_str()).await), ["__Host-hub.session"]);
    let answer = browser.get(&format!("{HUB}/api/auth/sso/trip?next=/a")).await;
    assert_eq!(
        (answer.location(), renewed(&answer)),
        (at(TRIP, "/a"), vec!["__Host-hub.session".to_owned()])
    );

    // Somebody who only used the sites comes back to the hub without that cookie.
    for left in [IIDX, RBMS, TRIP, HUB] {
        for site in [IIDX, TRIP] {
            browser.sign_in(site).await;
        }
        browser.forget("__Host-hub.session");
        browser.sign_in(RBMS).await;
        assert_eq!(browser.went_to("github.com"), 1);
        assert_eq!(browser.users().await, everywhere(&id));
        assert_eq!(sessions().await, 1);
        browser.sign_out(left).await;
        assert_eq!(browser.users().await, NOBODY, "{left}");
        assert_eq!(sessions().await, 0);
    }

    // The same holds for those who sign in at the hub once more.
    browser.sign_in(IIDX).await;
    browser.sign_in_at_hub().await;
    assert_eq!(sessions().await, 1);
    browser.sign_in(RBMS).await;
    assert_eq!(browser.went_to("github.com"), 0);
    browser.sign_out(TRIP).await;
    assert_eq!(browser.users().await, NOBODY);

    // Without having been at a site, nobody gets the cookie.
    let mut reader = internet.browser(NEW_IDENTITY);
    reader.sign_in_at_hub().await;
    assert_eq!(reader.user(HUB).await, Some(id));
    assert_eq!(reader.cookie("__Host-hub.session"), None);
    internet.server.stop().await;
}

#[tokio::test]
async fn sessions_of_other_users_are_left_alone() {
    let internet = Internet::start("sso_other_user").await;
    let mut owner = internet.browser(ADMIN_IDENTITY);
    owner.sign_in(IIDX).await;
    let shared = owner.cookie(SHARED_COOKIE).unwrap().to_owned();
    let mut browser = internet.browser(NEW_IDENTITY);
    browser.plant(SHARED_COOKIE, &shared, ".gumyo.net");
    browser.sign_in(RBMS).await;
    assert_ne!(browser.user(RBMS).await.as_deref(), Some(ADMIN));
    assert_eq!(owner.user(IIDX).await.as_deref(), Some(ADMIN));
    assert_eq!(owner.user(HUB).await.as_deref(), Some(ADMIN));
    internet.server.stop().await;
}

#[tokio::test]
async fn another_user_takes_the_whole_browser_over() {
    let internet = Internet::start("sso_takeover").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    browser.sign_in(IIDX).await;
    browser.sign_in(TRIP).await;
    browser.identity = NEW_IDENTITY;
    browser.visit(&format!("{RBMS}/api/auth/start?provider=github&fresh=1")).await;
    let id = browser.user(HUB).await.unwrap();
    assert_ne!(id, ADMIN);
    assert_eq!(browser.users().await, [None, Some(id.clone()), Some(id.clone()), Some(id)]);
    browser.sign_out(RBMS).await;
    assert_eq!(browser.users().await, NOBODY);
    internet.server.stop().await;
}

#[tokio::test]
async fn administrators_sign_out_completely_while_they_look_as_somebody_else() {
    let internet = Internet::start("sso_impersonate_out").await;
    for site in [TRIP, HUB] {
        let mut admin = internet.browser(ADMIN_IDENTITY);
        admin.sign_in(IIDX).await;
        admin.look_as(USER).await;
        assert_eq!(admin.user(IIDX).await.as_deref(), Some(ADMIN));
        assert_eq!(admin.user(TRIP).await.as_deref(), Some(USER));
        admin.sign_out(site).await;
        assert_eq!(admin.users().await, NOBODY, "{site}");
        assert_eq!(admin.cookie("__Secure-better-auth.admin_session"), None);
        admin.sign_in(RBMS).await;
        assert_eq!(admin.went_to("github.com"), 1);
    }
    internet.server.stop().await;
}

#[tokio::test]
async fn coming_back_twice_still_leads_to_the_site() {
    let internet = Internet::start("sso_twice").await;
    for (site, signed_in, signed_out) in [
        (IIDX, "/", "/?error=state_mismatch"),
        (TRIP, "/login?error=state_mismatch", "/login?error=state_mismatch"),
    ] {
        let mut browser = internet.browser(ADMIN_IDENTITY);
        browser.sign_in(site).await;
        let back = browser
            .path
            .iter()
            .find(|url| url.path() == "/api/auth/callback/github")
            .unwrap()
            .clone();
        assert_eq!(browser.visit(back.as_str()).await, at(site, signed_in));
        assert_eq!(browser.user(site).await.as_deref(), Some(ADMIN));
        browser.sign_out(site).await;
        assert_eq!(browser.visit(back.as_str()).await, at(site, signed_out));
        // Nobody else learns where that was.
        let answer = internet.browser(ADMIN_IDENTITY).get(back.as_str()).await;
        assert_eq!(answer.location(), at(HUB, "/api/auth/error?error=state_mismatch"));
    }
    internet.server.stop().await;
}

#[tokio::test]
async fn an_earlier_failure_is_forgotten() {
    let internet = Internet::start("sso_earlier").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    let next = "next=%2Ftable%3Ftab%3D1%26error%3Daccess_denied";
    let arrived = browser.visit(&format!("{IIDX}/api/auth/start?provider=naver&{next}")).await;
    assert_eq!(arrived, at(IIDX, "/table?tab=1&error=provider_not_found"));
    let arrived = browser.visit(&format!("{IIDX}/api/auth/start?provider=github&{next}")).await;
    assert_eq!(arrived, at(IIDX, "/table?tab=1"));
    for (next, page) in [
        ("/table?q=a,b:c", "/table?q=a,b:c"),
        ("/song/~x(1)", "/song/~x(1)"),
        ("/table?q=한글", "/table?q=%ED%95%9C%EA%B8%80"),
        ("/table?q=%ED%95%9C+b", "/table?q=%ED%95%9C+b"),
    ] {
        let next: String = url::form_urlencoded::byte_serialize(next.as_bytes()).collect();
        for site in [IIDX, TRIP] {
            let arrived = browser.visit(&format!("{site}/api/auth/start?provider=github&next={next}")).await;
            assert_eq!(arrived.as_str(), format!("{site}{page}"));
        }
    }
    // What a cookie could not hold any more leads to the first page.
    let long = "가".repeat(300);
    let arrived = browser.visit(&format!("{IIDX}/api/auth/start?provider=github&next=/{long}")).await;
    assert_eq!(arrived, at(IIDX, "/"));
    internet.server.stop().await;
}

#[tokio::test]
async fn other_sites_do_not_begin_to_sign_in() {
    let internet = Internet::start("sso_fetch_site").await;
    let mut browser = internet.browser(ADMIN_IDENTITY);
    for site in [IIDX, RBMS, TRIP] {
        let start = format!("{site}/api/auth/start?provider=github&next=/table");
        for from in ["cross-site", "same-site"] {
            let answer = browser.send(Method::GET, &start, &[("sec-fetch-site", from)]).await;
            assert_eq!(answer.location(), at(site, "/"), "{from}");
            assert!(!answer.headers.contains_key(header::SET_COOKIE));
        }
        for from in ["same-origin", "none"] {
            let answer = browser.send(Method::GET, &start, &[("sec-fetch-site", from)]).await;
            assert_eq!(answer.location().host_str(), Some("api.gumyo.net"), "{from}");
        }
    }
    internet.server.stop().await;
}

/// Counts the comments of a user before the database deletes them, and hears when they are gone.
struct Witness(tokio::sync::mpsc::UnboundedSender<i64>);

impl UserCleanup for Witness {
    fn clean_up<'a>(
        &'a self,
        transaction: &'a mut MySqlConnection,
        user_id: &'a str,
    ) -> BoxFuture<'a, sqlx::Result<Option<AfterDeletion>>> {
        async move {
            let count = query_scalar("SELECT COUNT(*) FROM comments WHERE userId = ?").bind(user_id);
            let count: i64 = count.fetch_one(transaction).await?;
            let sender = self.0.clone();
            Ok(Some(Box::new(move || sender.send(count).unwrap()) as AfterDeletion))
        }
        .boxed()
    }
}

#[tokio::test]
async fn applications_clean_up_before_a_user_is_deleted() {
    let server = TestServer::start("user_cleanup").await;
    let (sender, mut deleted) = tokio::sync::mpsc::unbounded_channel();
    let mut state = server.state.clone();
    state.user_cleanups = UserCleanups::new(vec![Box::new(Witness(sender))]);
    state.auth = state.auth.with_cleanups(state.user_cleanups.clone());
    let cookie = state.auth.session_cookie("compare-session-token-admin-0001");
    let cookie = cookie.to_str().unwrap().split(';').next().unwrap().to_owned();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, crate::router(state)).into_future());
    let client = reqwest::Client::new();
    let remove = async |id: &str| {
        let url = format!("{address}/api/auth/admin/remove-user");
        let request = client
            .post(url)
            .header(header::COOKIE, &cookie)
            .header(header::ORIGIN, "https://hub.example.test");
        request.json(&json!({ "userId": id })).send().await.unwrap().status()
    };
    assert_eq!(remove("nobody").await, StatusCode::NOT_FOUND);
    assert!(deleted.try_recv().is_err());
    let comments = async |id: &str| -> i64 {
        let count = query_scalar("SELECT COUNT(*) FROM comments WHERE userId = ?").bind(id);
        count.fetch_one(&server.database).await.unwrap()
    };
    let (first, second) = (comments(USER).await, comments("compare-user-other").await);
    assert!(first > 0 && second > 0);
    assert_eq!(remove(USER).await, StatusCode::OK);
    assert_eq!(deleted.try_recv(), Ok(first));
    assert_eq!(remove("COMPARE-USER-OTHER").await, StatusCode::OK);
    assert_eq!(deleted.try_recv(), Ok(second));
    // Whoever writes the own id in capitals means the same user.
    assert_eq!(remove("COMPARE-USER-ADMIN").await, StatusCode::BAD_REQUEST);
    assert!(deleted.try_recv().is_err());
    server.stop().await;
}
