//! Signing in from the visit to a provider to the session, with a provider that answers whatever the test wants.

use std::net::Ipv4Addr;

use axum::{
    Json, Router,
    body::Bytes,
    extract::Query,
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use futures_util::future::join_all;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::raw_sql;
use tokio::net::TcpListener;
use url::Url;

use super::{
    Auth, AuthConfig, AuthError, ProviderCredentials, ProviderId, SignInRequest,
    config::tests::config,
    oauth::{Callback, Link},
    session::{NewSession, SESSION_COOKIE},
};
use crate::{outbound::Outbound, testing::TestServer, time::Timestamp};

const DESTINATION: &str = "https://example.test/done";
const ADMIN_EMAIL: &str = "admin@example.test";
const ADMIN: &str = "compare-user-admin";
const USER: &str = "compare-user-normal";
const USER_EMAIL: &str = "user@example.test";
/// Signing in works the same way without this index.
const WITHOUT_UNIQUE_ACCOUNTS: &str = "ALTER TABLE account DROP INDEX uq_account_provider_account";

struct SignIns {
    server: TestServer,
    auth: Auth,
}

/// How a visit to a provider ended.
struct Outcome {
    location: String,
    user_id: Option<String>,
}

impl SignIns {
    async fn start(name: &str) -> Self {
        let server = TestServer::start(name).await;
        let credentials = || {
            Some(ProviderCredentials {
                client_id: "id".to_owned(),
                client_secret: "secret".to_owned(),
                scopes: Vec::new(),
            })
        };
        let config = AuthConfig {
            github: credentials(),
            google: credentials(),
            ..config()
        };
        let auth = Auth::new(config, server.database.clone(), Outbound::new(Some(start_provider().await)));
        Self { server, auth }
    }

    /// Visits a provider that says who the visitor is there.
    async fn visit(&self, provider: ProviderId, id: &str, email: &str, link: Option<Link>) -> Outcome {
        let request = SignInRequest {
            provider,
            callback_url: Some(DESTINATION.to_owned()),
            new_user_callback_url: None,
            error_callback_url: None,
            scopes: Vec::new(),
            login_hint: None,
        };
        let started = self.auth.begin(request, link).await.unwrap();
        let (_, state) = started.url.query_pairs().find(|(name, _)| name == "state").unwrap();
        let code = hex::encode(json!({ "id": id, "email": email }).to_string());
        let query = format!("/?code={code}&state={state}").parse().unwrap();
        let Query(callback): Query<Callback> = Query::try_from_uri(&query).unwrap();
        let arrival = self
            .auth
            .finish(provider.as_str(), callback, &cookies([&started.cookie]))
            .await
            .unwrap();
        let session = self.auth.require_session(&cookies(&arrival.cookies)).await.ok();
        Outcome {
            location: arrival.location,
            user_id: session.map(|session| session.user.id),
        }
    }

    async fn sign_in(&self, provider: ProviderId, id: &str, email: &str) -> Outcome {
        self.visit(provider, id, email, None).await
    }

    async fn link(&self, user_id: &str, user_email: &str, id: &str, email: &str) -> Outcome {
        let link = Link {
            email: user_email.to_owned(),
            user_id: user_id.to_owned(),
        };
        self.visit(ProviderId::Github, id, email, Some(link)).await
    }

    async fn accounts(&self) -> Vec<(String, String)> {
        let accounts = sqlx::query!("SELECT account_id, user_id FROM account ORDER BY id");
        let accounts = accounts.fetch_all(&self.server.database).await.unwrap();
        accounts.into_iter().map(|account| (account.account_id, account.user_id)).collect()
    }

    async fn users(&self) -> i64 {
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM user");
        count.fetch_one(&self.server.database).await.unwrap()
    }
}

impl Outcome {
    fn failure(&self) -> &str {
        assert_eq!(self.user_id, None);
        self.location.split_once("error=").unwrap().1
    }
}

fn cookies<'a>(set: impl IntoIterator<Item = &'a HeaderValue>) -> HeaderMap {
    let pairs = set.into_iter().map(|cookie| cookie.to_str().unwrap().split(';').next().unwrap());
    HeaderMap::from_iter([(header::COOKIE, pairs.collect::<Vec<_>>().join("; ").parse().unwrap())])
}

/// Stands in for GitHub and Google. The code already says who the user is, and so does the token.
pub async fn start_provider() -> Url {
    async fn answer(uri: Uri, headers: HeaderMap, body: Bytes) -> Json<Value> {
        let read = |code: &str| -> Value { serde_json::from_slice(&hex::decode(code).unwrap()).unwrap() };
        if uri.path().ends_with("token") {
            let code = url::form_urlencoded::parse(&body).find(|(name, _)| name == "code").unwrap().1;
            let user = read(&code);
            let claims = json!({ "sub": user["id"], "name": "Name", "email": user["email"], "email_verified": true });
            let id_token = format!("x.{}.x", BASE64_URL_SAFE_NO_PAD.encode(claims.to_string()));
            return Json(json!({ "access_token": code, "id_token": id_token, "scope": user["scope"] }));
        }
        let user = read(headers[header::AUTHORIZATION].to_str().unwrap().strip_prefix("Bearer ").unwrap());
        if uri.path().ends_with("emails") {
            return Json(json!([{ "email": user["email"], "primary": true, "verified": true }]));
        }
        let id: i64 = user["id"].as_str().unwrap().parse().unwrap();
        Json(json!({ "id": id, "login": "login", "email": user["email"] }))
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, Router::new().fallback(answer)).into_future());
    address.parse().unwrap()
}

#[tokio::test]
async fn users_have_the_accounts_they_linked() {
    let visits = SignIns::start("auth_own_accounts").await;
    let before = visits.accounts().await;
    for provider in [ProviderId::Github, ProviderId::Google] {
        let outcome = visits.sign_in(provider, "700", ADMIN_EMAIL).await;
        assert_eq!(outcome.failure(), "account_not_linked");
    }
    assert_eq!(visits.accounts().await, before);
    visits.server.stop().await;
}

#[tokio::test]
async fn signs_in_with_accounts_that_are_linked() {
    let visits = SignIns::start("auth_linked").await;
    for (provider, id) in [(ProviderId::Github, "1001"), (ProviderId::Google, "2002")] {
        for email in [ADMIN_EMAIL, "renamed@example.test"] {
            let outcome = visits.sign_in(provider, id, email).await;
            assert_eq!((outcome.location.as_str(), outcome.user_id.as_deref()), (DESTINATION, Some(ADMIN)));
        }
    }
    visits.server.stop().await;
}

#[tokio::test]
async fn users_link_accounts_themselves() {
    let visits = SignIns::start("auth_link").await;
    let before = visits.accounts().await.len();
    for (id, email, failure) in [
        ("700", "other@example.test", "email_doesn%27t_match"),
        ("1001", USER_EMAIL, "account_already_linked_to_different_user"),
    ] {
        assert_eq!(visits.link(USER, USER_EMAIL, id, email).await.failure(), failure);
    }
    assert_eq!(visits.accounts().await.len(), before);

    let linked = join_all([(); 4].map(|()| visits.link(USER, USER_EMAIL, "700", USER_EMAIL))).await;
    assert!(linked.iter().all(|outcome| outcome.location == DESTINATION));
    assert_eq!(visits.accounts().await.len(), before + 1);
    let outcome = visits.sign_in(ProviderId::Github, "700", USER_EMAIL).await;
    assert_eq!(outcome.user_id.as_deref(), Some(USER));
    visits.server.stop().await;
}

#[tokio::test]
async fn creates_a_user_once_however_often_they_arrive() {
    for (name, structure) in [("auth_new", None), ("auth_new_previous", Some(WITHOUT_UNIQUE_ACCOUNTS))] {
        let visits = SignIns::start(name).await;
        if let Some(change) = structure {
            raw_sql(change).execute(&visits.server.database).await.unwrap();
        }
        let (users, accounts) = (visits.users().await, visits.accounts().await.len());
        for round in 0..5 {
            let (id, email) = (format!("80{round}"), format!("new-{round}@example.test"));
            let outcomes = join_all([(); 6].map(|()| visits.sign_in(ProviderId::Github, &id, &email))).await;
            let first = outcomes[0].user_id.as_deref();
            assert!(first.is_some(), "{}", outcomes[0].location);
            assert!(outcomes.iter().all(|outcome| outcome.user_id.as_deref() == first));
            let refused = visits.sign_in(ProviderId::Google, &id, &email).await;
            assert_eq!(refused.failure(), "account_not_linked");
        }
        assert_eq!((visits.users().await, visits.accounts().await.len()), (users + 5, accounts + 5));
        visits.server.stop().await;
    }
}

#[tokio::test]
async fn an_account_belongs_to_its_first_user() {
    let visits = SignIns::start("auth_first_user").await;
    raw_sql(WITHOUT_UNIQUE_ACCOUNTS).execute(&visits.server.database).await.unwrap();
    let copy = "INSERT INTO account (id, account_id, provider_id, user_id, created_at, updated_at)
                VALUES ('a-later-copy', '1001', 'github', 'compare-user-normal', '2026-12-01', '2026-12-01')";
    raw_sql(copy).execute(&visits.server.database).await.unwrap();
    let outcome = visits.sign_in(ProviderId::Github, "1001", ADMIN_EMAIL).await;
    assert_eq!(outcome.user_id.as_deref(), Some(ADMIN));
    visits.server.stop().await;
}

#[tokio::test]
async fn users_keep_an_account_to_sign_in_with() {
    const GITHUB: &str = "compare-account-github";
    const GOOGLE: &str = "compare-account-google";
    let visits = SignIns::start("auth_unlink").await;
    let database = &visits.server.database;
    let add = "INSERT INTO account (id, account_id, provider_id, user_id, updated_at)
               VALUES ('spotify-account', 'listener', 'spotify', 'compare-user-admin', '2026-12-01')";
    raw_sql(add).execute(database).await.unwrap();

    let outcomes = join_all([GITHUB, GOOGLE].map(|id| visits.auth.unlink_account(ADMIN, id))).await;
    assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
    assert!(outcomes.iter().any(|outcome| matches!(outcome, Err(AuthError::LastAccount))));
    let kept = if outcomes[0].is_ok() { GOOGLE } else { GITHUB };

    assert!(matches!(visits.auth.unlink_account(ADMIN, kept).await, Err(AuthError::LastAccount)));
    assert!(matches!(
        visits.auth.unlink_account(ADMIN, "unknown").await,
        Err(AuthError::AccountNotFound)
    ));
    visits.auth.unlink_account(ADMIN, "spotify-account").await.unwrap();
    assert!(matches!(visits.auth.unlink_account(ADMIN, kept).await, Err(AuthError::LastAccount)));
    visits.server.stop().await;
}

#[tokio::test]
async fn only_the_sites_that_use_the_hub_reach_it_from_a_page() {
    let server = TestServer::start("auth_sites").await;
    let send = async |method: reqwest::Method, path: &str, origin: &str| {
        let cookie = config().signed_cookie_header(SESSION_COOKIE, "compare-session-token-user-00001", None);
        let request = reqwest::Client::new()
            .request(method, format!("http://{}{path}", server.address))
            .header(header::COOKIE, cookie.to_str().unwrap().split(';').next().unwrap())
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/json")
            .body("{}");
        let response = request.send().await.unwrap();
        (
            response.status(),
            response.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).cloned(),
        )
    };
    for origin in ["https://trip.gumyo.net", "https://luck.gumyo.net"] {
        for path in ["/api/drive/folders", "/api/auth/sign-out"] {
            let answer = send(reqwest::Method::POST, path, origin).await;
            assert_eq!(answer, (StatusCode::FORBIDDEN, None), "{origin} {path}");
        }
        let (_, allowed) = send(reqwest::Method::GET, "/api/drive/folders", origin).await;
        assert_eq!(allowed, None, "{origin}");
    }
    let blog = "https://blog.gumyo.net";
    let (status, allowed) = send(reqwest::Method::POST, "/api/drive/folders", blog).await;
    assert_eq!((status, allowed.unwrap()), (StatusCode::BAD_REQUEST, blog.parse().unwrap()));
    let (status, allowed) = send(reqwest::Method::GET, "/api/drive/folders", blog).await;
    assert_eq!((status, allowed.unwrap()), (StatusCode::OK, blog.parse().unwrap()));
    server.stop().await;
}

#[tokio::test]
async fn limits_the_sign_ins_of_a_network() {
    let server = TestServer::start("auth_limit").await;
    let sign_in = async |client: &str| {
        let headers = HeaderMap::from_iter([
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            ("x-forwarded-for".parse().unwrap(), client.parse().unwrap()),
        ]);
        let body = json!({ "provider": "github" }).to_string().into_bytes();
        server.post("/api/auth/sign-in/social", headers, body).await.status
    };
    for client in ["2001:db8:1:2::1", "2001:db8:1:2:ffff::2", "2001:db8:1:2:1:2:3:4"] {
        assert_ne!(sign_in(client).await, StatusCode::TOO_MANY_REQUESTS, "{client}");
    }
    assert_eq!(sign_in("2001:db8:1:2:a:b:c:d").await, StatusCode::TOO_MANY_REQUESTS);
    assert_ne!(sign_in("2001:db8:1:3::1").await, StatusCode::TOO_MANY_REQUESTS);
    server.stop().await;
}

struct Answer {
    status: StatusCode,
    body: Value,
    user_id: Option<String>,
}

#[tokio::test]
async fn gives_applications_a_session_of_their_own() {
    let server = TestServer::start("auth_app").await;
    let post = async |path: &str, session: Option<&str>, body: Value| {
        let mut headers = HeaderMap::from_iter([
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::ORIGIN, HeaderValue::from_static("https://memo.gumyo.net")),
        ]);
        if let Some(token) = session {
            headers.extend(cookies([&server.state.auth.session_cookie(token)]));
        }
        let answer = server.post(path, headers, body.to_string().into_bytes()).await;
        let session = server
            .state
            .auth
            .require_session(&cookies(answer.headers.get_all(header::SET_COOKIE)))
            .await;
        Answer {
            status: answer.status,
            user_id: session.ok().map(|session| session.user.id),
            body: answer.body,
        }
    };
    let own = server.state.auth.create_session(USER, &HeaderMap::new()).await.unwrap();
    let verifier = "a secret that only the application knows";
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier));
    let start = async || {
        let started = post("/api/auth/app/start", Some(&own), json!({ "challenge": challenge })).await;
        assert_eq!((started.status, started.user_id), (StatusCode::OK, None), "{}", started.body);
        started.body["code"].as_str().unwrap().to_owned()
    };
    let exchange =
        async |code: &str, verifier: &str| post("/api/auth/app/exchange", None, json!({ "code": code, "verifier": verifier })).await;
    let refused = |answer: Answer| {
        assert_eq!((answer.status, answer.user_id), (StatusCode::BAD_REQUEST, None));
        assert_eq!(answer.body["code"], "INVALID_CODE");
    };

    let code = start().await;
    let exchanged = exchange(&code, verifier).await;
    assert_eq!((exchanged.status, exchanged.user_id.as_deref()), (StatusCode::OK, Some(USER)));
    assert_eq!(
        server
            .state
            .auth
            .sessions(USER)
            .await
            .unwrap()
            .iter()
            .filter(|session| session.token == own)
            .count(),
        1
    );
    refused(exchange(&code, verifier).await);

    // Whoever catches the code does not know the secret, and it is worth nothing afterwards.
    let code = start().await;
    refused(exchange(&code, "another secret").await);
    refused(exchange(&code, verifier).await);

    let code = start().await;
    let past = Timestamp::now() - TimeDelta::seconds(1);
    let aged = sqlx::query!("UPDATE verification SET expires_at = ? WHERE identifier LIKE 'app:%'", past);
    aged.execute(&server.database).await.unwrap();
    refused(exchange(&code, verifier).await);

    let code = start().await;
    server.state.auth.revoke_session(USER, &own).await.unwrap();
    refused(exchange(&code, verifier).await);

    let anonymous = post("/api/auth/app/start", None, json!({ "challenge": challenge })).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let new = NewSession {
        user_id: USER,
        lifetime: TimeDelta::hours(1),
        impersonated_by: Some(ADMIN),
        headers: &HeaderMap::new(),
    };
    let borrowed = server.state.auth.insert_session(new).await.unwrap();
    let answer = post("/api/auth/app/start", Some(&borrowed.token), json!({ "challenge": challenge })).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    server.stop().await;
}
