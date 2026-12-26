//! Signing in with an address and a password, at the addresses and with the answers of better-auth. Its client is what the pages use.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Query, Request, State},
    http::{
        HeaderMap, HeaderValue,
        header::{CONTENT_TYPE, ORIGIN, SET_COOKIE},
    },
    response::{AppendHeaders, IntoResponse, Response},
    routing::{get, post},
};
use serde::Serialize;

use crate::{
    AppState,
    error::{AppError, ErrorReport},
    extract::ForwardedFor,
    iidx::{
        Iidx, SessionUser, Verified,
        extract::{is_json, read_bytes},
        input::{SignIn, SignUp},
        limits::Limit,
        sign_in::SignInError,
    },
    site::{Site, SiteAddress},
};

use crate::routes::site_auth::{self, SessionQuery};

/// The original has no limit. Nothing that it accepts and that can be stored is longer.
const MAX_BODY_BYTES: usize = 16 * 1024;
const NULL_ORIGIN: &str = "null";

type Result<T, E = SignInError> = std::result::Result<T, E>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/start", get(site_auth::start::<Iidx>))
        .route("/auth/callback", get(site_auth::callback::<Iidx>))
        .route("/auth/get-session", get(session))
        .route("/auth/sign-out", post(sign_out))
        .route("/auth/sign-in/email", post(sign_in))
        .route("/auth/sign-up/email", post(sign_up))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

#[derive(Serialize)]
struct SignedIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    redirect: Option<bool>,
    user: SessionUser,
}

fn address(state: &AppState) -> Result<&SiteAddress> {
    let address = state.sites.at(Site::Iidx).ok_or(AppError::ServiceNotConfigured);
    address.map_err(|error| SignInError::Other(error.into()))
}

/// Somebody else's page could otherwise sign visitors in to an account that is not theirs, so this is checked even without a cookie.
fn require_own_page(address: &SiteAddress, headers: &HeaderMap) -> Result<()> {
    if address.is_origin_of(headers, false) {
        return Ok(());
    }
    Err(match headers.get(ORIGIN) {
        Some(origin) if origin != NULL_ORIGIN => SignInError::InvalidOrigin,
        _ => SignInError::MissingOrNullOrigin,
    })
}

/// Forms can be sent from every page without asking, so only JSON is read.
async fn read_body(request: Request) -> Result<axum::body::Bytes> {
    if !is_json(request.headers()) {
        let content_type = request.headers().get(CONTENT_TYPE).and_then(|value| value.to_str().ok());
        return Err(SignInError::UnsupportedMediaType(content_type.unwrap_or_default().to_owned()));
    }
    Ok(read_bytes(request).await?)
}

async fn sign_in(State(state): State<AppState>, client: ForwardedFor, request: Request) -> Result<Response> {
    let iidx = &state.apps.iidx;
    iidx.limits.count_client(Limit::SignIn, &client)?;
    let headers = request.headers().clone();
    require_own_page(address(&state)?, &headers)?;
    let input = SignIn::read(&read_body(request).await?)?;
    let verified = iidx.accounts.sign_in(&input.email, &input.password, &client).await?;
    start_session(&state, verified, &headers, Some(false)).await
}

async fn sign_up(State(state): State<AppState>, client: ForwardedFor, request: Request) -> Result<Response> {
    let iidx = &state.apps.iidx;
    iidx.limits.count_client(Limit::SignUp, &client)?;
    let headers = request.headers().clone();
    require_own_page(address(&state)?, &headers)?;
    let input = SignUp::read(&read_body(request).await?)?;
    let verified = iidx.accounts.register(&input, &client).await?;
    start_session(&state, verified, &headers, None).await
}

async fn start_session(state: &AppState, verified: Verified, headers: &HeaderMap, redirect: Option<bool>) -> Result<Response> {
    let held = state.apps.iidx.accounts.hold(&verified).await?;
    let created = state
        .site_sessions
        .create_for_account(address(state)?, &verified.account.id, headers);
    let cookie: HeaderValue = created.await.map_err(|error| SignInError::Other(error.into()))?;
    held.commit().await.map_err(|error| SignInError::Other(error.into()))?;
    let user = SessionUser::new(verified.account, None);
    Ok((AppendHeaders([(SET_COOKIE, cookie)]), Json(SignedIn { redirect, user })).into_response())
}

/// Tells a page who is signed in, or `null`.
async fn session(State(state): State<AppState>, client: ForwardedFor, query: Query<SessionQuery>, headers: HeaderMap) -> Result<Response> {
    state.apps.iidx.limits.count_session("get-session", &client)?;
    Ok(reworded(site_auth::show_session::<Iidx>(State(state), query, headers).await))
}

async fn sign_out(State(state): State<AppState>, client: ForwardedFor, headers: HeaderMap) -> Result<Response> {
    state.apps.iidx.limits.count_session("sign-out", &client)?;
    require_own_page(address(&state)?, &headers)?;
    Ok(reworded(site_auth::sign_out::<Iidx>(State(state), headers).await))
}

/// The handlers that the sites share fail in the words of the application, which the client of better-auth does not know.
fn reworded(mut response: Response) -> Response {
    if !response.status().is_server_error() {
        return response;
    }
    let report = response.extensions_mut().remove::<ErrorReport>();
    let mut reworded = SignInError::Unavailable.into_response();
    if let Some(report) = report {
        reworded.extensions_mut().insert(report);
    }
    reworded
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures_util::future::join_all;
    use serde_json::{Value, json};

    use crate::{
        extract::ForwardedFor,
        iidx::{
            IidxError, input,
            testing::{ADMIN, FREE, FREE_PASSWORD, IidxServer, OWNER, PASSWORD, Request},
        },
    };

    fn sign_in(email: &str, password: &str) -> Request {
        Request::post("/auth/sign-in/email")
            .on_page()
            .json(json!({ "email": email, "password": password }))
    }

    fn sign_up(email: &str) -> Request {
        let body = json!({ "name": "새 사용자", "email": email, "password": "local-password-1", "role": "admin", "callbackURL": "/" });
        Request::post("/auth/sign-up/email").on_page().json(body)
    }

    fn client(address: &str) -> ForwardedFor {
        ForwardedFor(Some(address.to_owned()))
    }

    #[tokio::test]
    async fn somebody_new_is_signed_in_right_away() {
        let server = IidxServer::start("iidx_sign_up").await;
        let answer = server.send(&sign_up("New@Example.test")).await;
        assert_eq!(answer.status, 200);
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        let cookie = answer.headers["set-cookie"].to_str().unwrap();
        assert!(
            cookie.ends_with("; Max-Age=604800; Path=/; HttpOnly; Secure; SameSite=Lax"),
            "{cookie}"
        );
        let user = &answer.body["user"];
        let id = user["id"].as_str().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(
            answer.body,
            json!({ "user": {
                "name": "새 사용자", "email": "new@example.test", "emailVerified": false, "image": null,
                "createdAt": user["createdAt"], "updatedAt": user["createdAt"], "role": "user", "id": id
            } })
        );
        let session = answer.session();
        let shown = server.send(&Request::get("/auth/get-session").session(&session)).await;
        assert_eq!(&shown.body["user"], user);
        assert_eq!(
            shown.body["session"].as_object().unwrap().keys().collect::<Vec<_>>(),
            ["expiresAt"],
            "the token is not for scripts"
        );
        let stored = sqlx::query!(
            "SELECT account.user_id, account.linked_at, profile.handle, profile.is_public AS \"is_public: bool\"
             FROM iidx_account account JOIN iidx_profile profile ON profile.account_id = account.id WHERE account.id = ?",
            id
        );
        let stored = stored.fetch_one(server.database()).await.unwrap();
        assert_eq!((stored.user_id, stored.linked_at, stored.is_public), (None, None, false));
        assert_eq!(stored.handle, format!("user_{}", &id.replace('-', "")[..12]));

        // An address belongs to one account, even one without a password.
        for email in ["new@example.TEST", "OWNER@example.test", "social@example.test"] {
            let answer = server.send(&sign_up(email).of_client(email)).await;
            assert_eq!((answer.status, answer.code()), (422, "USER_ALREADY_EXISTS_USE_ANOTHER_EMAIL"));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn accounts_of_the_original_sign_in_with_their_password() {
        let server = IidxServer::start("iidx_sign_in").await;
        let answer = server.send(&sign_in("OWNER@example.test", PASSWORD)).await;
        assert_eq!(answer.status, 200);
        assert_eq!(
            answer.body,
            json!({ "redirect": false, "user": {
                "name": "주인", "email": "owner@example.test", "emailVerified": false, "image": null,
                "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z", "role": "user", "id": OWNER
            } })
        );
        assert_eq!(server.who(&answer.session()).await.as_deref(), Some(OWNER));
        let decomposed: String = unicode_normalization::UnicodeNormalization::nfd(FREE_PASSWORD).collect();
        for (number, (email, password)) in [("free@example.test", FREE_PASSWORD), ("free@example.test", &decomposed)]
            .into_iter()
            .enumerate()
        {
            let answer = server
                .send(&sign_in(email, password).of_client(&format!("203.0.113.{number}")))
                .await;
            assert_eq!((answer.status, &answer.body["user"]["id"]), (200, &json!(FREE)));
        }
        for (number, (email, password)) in [
            ("owner@example.test", "correct horse batterY"),
            ("owner@example.test", ""),
            ("nobody@example.test", PASSWORD),
            ("social@example.test", PASSWORD),
            ("social@example.test", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let answer = server
                .send(&sign_in(email, password).of_client(&format!("198.51.100.{number}")))
                .await;
            assert_eq!(
                (answer.status, answer.code()),
                (401, "INVALID_EMAIL_OR_PASSWORD"),
                "{email} {password}"
            );
            assert!(!answer.headers.contains_key("set-cookie"));
        }
        server.stop().await;
    }

    #[test]
    fn refuses_input_in_the_words_of_the_original() {
        let long = "a".repeat(129);
        let sign_in = |body: Value| {
            let refusal = input::SignIn::read(body.to_string().as_bytes()).err();
            refusal.map_or_default(|error| error.to_string())
        };
        for (body, expected) in [
            (
                json!({ "email": "a@example.test", "password": "", "rememberMe": false, "more": 1 }),
                "",
            ),
            (json!({ "email": " a@example.test", "password": "a" }), "Invalid email"),
            (json!({ "email": "a@example.test\u{200b}", "password": "a" }), "Invalid email"),
            (json!({ "email": "ä@example.test", "password": "a" }), "Invalid email"),
            (json!({ "email": "a@example", "password": long }), "Invalid email"),
            (json!({ "email": "a@example.test", "password": long }), "Password too long"),
            (
                json!({ "email": 1 }),
                "[body.email] Invalid input: expected string, received number; \
                 [body.password] Invalid input: expected string, received undefined",
            ),
            (
                json!({ "email": "a@example.test", "password": "a", "rememberMe": "yes" }),
                "[body.rememberMe] Invalid input: expected boolean, received string",
            ),
            (json!([]), "[body] Invalid input: expected object, received array"),
            (json!(null), "[body] Invalid input: expected object, received null"),
        ] {
            assert_eq!(sign_in(body.clone()), expected, "{body}");
        }
        for (body, expected) in [
            ("", "[body] Invalid input: expected object, received undefined"),
            ("{", "Invalid JSON in request body"),
        ] {
            assert_eq!(input::SignIn::read(body.as_bytes()).unwrap_err().to_string(), expected);
        }

        let sign_up = |changes: Value| {
            let mut body = json!({ "name": "", "email": "a@example.test", "password": "12345678" });
            body.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
            let refusal = input::SignUp::read(body.to_string().as_bytes()).err();
            refusal.map_or_default(|error| error.to_string())
        };
        for (changes, expected) in [
            (json!({}), ""),
            (json!({ "password": "😀😀😀😀", "image": "x", "role": 1 }), ""),
            (json!({ "password": "a".repeat(128), "name": "가".repeat(255) }), ""),
            (json!({ "password": "1234567" }), "Password too short"),
            (json!({ "password": "😀".repeat(65) }), "Password too long"),
            (
                json!({ "password": "" }),
                "[body.password] Too small: expected string to have >=1 characters",
            ),
            (json!({ "email": "a", "password": "a" }), "[body.email] Invalid email address"),
            (json!({ "name": 1 }), "[body.name] Invalid input: expected string, received number"),
            (
                json!({ "image": null }),
                "[body.image] Invalid input: expected string, received null",
            ),
            (
                json!({ "name": "가".repeat(256) }),
                "[body.name] Too big: expected string to have <=255 characters",
            ),
            (
                json!({ "email": format!("{}@example.test", "a".repeat(250)) }),
                "[body.email] Too big: expected string to have <=255 characters",
            ),
        ] {
            assert_eq!(sign_up(changes.clone()), expected, "{changes}");
        }
    }

    #[tokio::test]
    async fn only_pages_of_the_site_sign_somebody_in() {
        let server = IidxServer::start("iidx_sign_in_origin").await;
        let page = server.sign_in(OWNER).await;
        let bare = |path: &str| Request::post(path).json(json!({ "email": "free@example.test", "password": FREE_PASSWORD, "name": "a" }));
        for (number, path) in ["/auth/sign-in/email", "/auth/sign-up/email", "/auth/sign-out"]
            .into_iter()
            .enumerate()
        {
            for (origin, code) in [
                (None, "MISSING_OR_NULL_ORIGIN"),
                (Some("null"), "MISSING_OR_NULL_ORIGIN"),
                (Some("https://evil.example.test"), "INVALID_ORIGIN"),
                (Some("http://iidx.example.test"), "INVALID_ORIGIN"),
                (Some("https://iidx.example.test:8443"), "INVALID_ORIGIN"),
            ] {
                let request = bare(path)
                    .session(&page)
                    .of_client(&format!("203.0.113.{number}{}", origin.map_or(0, str::len)));
                let request = origin.map_or(request.clone(), |origin| request.header("origin", origin));
                let answer = server.send(&request).await;
                assert_eq!((answer.status, answer.code()), (403, code), "{path} {origin:?}");
            }
        }
        assert_eq!(server.who(&page).await.as_deref(), Some(OWNER));

        let text = Request::post("/auth/sign-in/email")
            .on_page()
            .header("content-type", "text/plain")
            .text("{}");
        let answer = server.send(&text).await;
        assert_eq!((answer.status, answer.code()), (415, "UNSUPPORTED_MEDIA_TYPE"));
        assert_eq!(
            answer.body["message"],
            "Content-Type \"text/plain\" is not allowed. Allowed types: application/json"
        );
        let large = json!({ "email": "a@example.test", "password": "a".repeat(20_000) });
        let answer = server
            .send(&Request::post("/auth/sign-in/email").on_page().json(large).of_client("a"))
            .await;
        assert_eq!((answer.status, answer.code()), (413, "PAYLOAD_TOO_LARGE"));
        for (request, status) in [
            (Request::get("/auth/sign-in/email"), 405),
            (Request::post("/auth/get-session").on_page(), 405),
            (Request::get("/auth/admin/list-users"), 404),
            (Request::post("/auth/sign-in/social").on_page(), 404),
        ] {
            assert_eq!(server.send(&request).await.status, status, "{request:?}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn an_address_only_has_so_many_tries() {
        let server = IidxServer::start("iidx_sign_in_limits").await;
        for request in [sign_in("a", ""), sign_up("a")] {
            for _ in 0..3 {
                assert_eq!(server.send(&request.clone().of_client("203.0.113.1")).await.status, 400);
            }
            let answer = server.send(&request.clone().of_client("203.0.113.1")).await;
            assert_eq!(answer.status, 429);
            assert_eq!(answer.body, json!({ "message": "Too many requests. Please try again later." }));
            let wait: u64 = answer.headers["x-retry-after"].to_str().unwrap().parse().unwrap();
            assert!((1..=10).contains(&wait));
            assert_eq!(server.send(&request.of_client("203.0.113.2")).await.status, 400);
        }

        // An address begins ten accounts a day. Only what takes the time of a password counts.
        let accounts = &server.iidx().accounts;
        let new = |number: usize| input::SignUp {
            name: String::new(),
            email: format!("new{number}@example.test"),
            password: "local-password-1".to_owned(),
        };
        for number in 0..10 {
            accounts.register(&new(number), &client("2001:db8::1")).await.ok().unwrap();
            let taken = accounts.register(&new(number), &client("2001:db8::1")).await.err().unwrap();
            assert!(matches!(taken, IidxError::UserAlreadyExistsUseAnotherEmail));
        }
        let refusal = accounts.register(&new(10), &client("2001:db8::2")).await.err().unwrap();
        assert!(matches!(refusal, IidxError::RateLimited(_)));
        assert!(accounts.register(&new(10), &client("2001:db8:0:1::1")).await.is_ok());
        server.stop().await;
    }

    #[tokio::test]
    async fn nobody_can_lock_the_owner_of_an_account_out() {
        let server = IidxServer::start("iidx_attempts").await;
        let accounts = &server.iidx().accounts;
        // Requests that arrive together are counted before any of them is checked.
        let visitor = client("203.0.113.1");
        let attempts = join_all((0..50).map(|_| accounts.sign_in("owner@example.test", "wrong", &visitor))).await;
        let refused = attempts
            .iter()
            .filter(|attempt| matches!(attempt, Err(IidxError::TooManyAttempts(_))));
        assert_eq!(refused.count(), 30);

        let try_from = |address: &str| sign_in("Owner@example.test", PASSWORD).of_client(address);
        let answer = server.send(&try_from("203.0.113.1")).await;
        assert_eq!((answer.status, answer.code()), (429, "TOO_MANY_ATTEMPTS"));
        let wait = answer.body["retryAfter"].as_u64().unwrap();
        assert!((3500..=3600).contains(&wait));
        assert_eq!(answer.headers["x-retry-after"].to_str().unwrap(), wait.to_string());
        for number in 2..30 {
            // What is right does not count.
            accounts
                .sign_in("owner@example.test", PASSWORD, &client("203.0.113.2"))
                .await
                .unwrap_or_else(|error| panic!("{number}: {error}"));
        }
        assert_eq!(server.send(&try_from("203.0.113.3")).await.status, 200);
        let other = sign_in("free@example.test", FREE_PASSWORD).of_client("203.0.113.1");
        assert_eq!(server.send(&other).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_ban_of_the_user_reaches_the_password() {
        let server = IidxServer::start("iidx_banned").await;
        let page = server.sign_in(OWNER).await;
        for (number, (change, status)) in [
            ("UPDATE user SET banned = 1 WHERE id = 'compare-user-normal'", 403),
            (
                "UPDATE user SET ban_expires = NOW() + INTERVAL 1 DAY WHERE id = 'compare-user-normal'",
                403,
            ),
            (
                "UPDATE user SET ban_expires = NOW() - INTERVAL 1 DAY WHERE id = 'compare-user-normal'",
                200,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            server.run(change).await;
            let request = sign_in("owner@example.test", PASSWORD).of_client(&format!("203.0.113.{number}"));
            let answer = server.send(&request).await;
            assert_eq!(answer.status, status, "{change}");
            assert_eq!(answer.code() == "BANNED_USER", status == 403);
            for session in [&page, "hub-owner"] {
                assert_eq!(server.who(session).await.is_some(), status == 200, "{change}");
            }
            // Whoever does not know the password learns nothing.
            let wrong = sign_in("owner@example.test", "wrong").of_client(&format!("203.0.113.{number}"));
            assert_eq!(server.send(&wrong).await.status, 401);
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn a_session_ends_when_its_browser_signs_out() {
        let server = IidxServer::start("iidx_sign_out").await;
        let (page, elsewhere) = (server.sign_in(OWNER).await, server.sign_in(OWNER).await);
        let sign_out = |session: &str| Request::post("/auth/sign-out").on_page().session(session);
        for session in [&page, "unknown", "hub-owner"] {
            let answer = server.send(&sign_out(session)).await;
            assert_eq!((answer.status, answer.body), (200, json!({ "success": true })));
            assert!(answer.headers["set-cookie"].to_str().unwrap().contains("Max-Age=0"));
            assert_eq!(server.who(session).await, None);
        }
        assert_eq!(server.who(&elsewhere).await.as_deref(), Some(OWNER));
        assert_eq!(server.send(&Request::post("/auth/sign-out").on_page()).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_password_takes_the_place_of_the_hub() {
        let server = IidxServer::start("iidx_sign_in_again").await;
        assert_eq!(server.who("hub-admin").await.as_deref(), Some(ADMIN));
        let session = Request::get("/auth/get-session");
        let through_hub = server.send(&session.clone().session("hub-admin")).await;
        assert_eq!(
            (&through_hub.body["user"]["role"], &through_hub.body["user"]["emailVerified"]),
            (&json!("admin"), &json!(true))
        );
        let answer = server.send(&sign_in("admin@example.test", PASSWORD).session("hub-admin")).await;
        assert_eq!(answer.status, 200);
        assert_eq!(server.who("hub-admin").await, None);
        // The password makes nobody an administrator.
        let shown = server.send(&session.session(&answer.session())).await;
        assert_eq!(
            (&shown.body["user"]["id"], &shown.body["user"]["role"]),
            (&json!(ADMIN), &json!("user"))
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn only_one_of_several_gets_an_address() {
        let server = IidxServer::start("iidx_sign_up_race").await;
        let requests: Vec<_> = (0..4)
            .map(|number| sign_up("contested@example.test").of_client(&format!("203.0.113.{number}")))
            .collect();
        let answers = join_all(requests.iter().map(|request| server.send(request))).await;
        let mut statuses: Vec<_> = answers.iter().map(|answer| answer.status).collect();
        statuses.sort_unstable();
        assert_eq!(statuses, [200, 422, 422, 422]);
        server.stop().await;
    }

    #[tokio::test]
    async fn nobody_slips_through_with_a_password_that_was_replaced() {
        let server = IidxServer::start("iidx_sign_in_race").await;
        let accounts = &server.iidx().accounts;
        let verified = accounts.sign_in("owner@example.test", PASSWORD, &client("a")).await.ok().unwrap();
        let replaced = accounts.set_password("compare-user-normal", "another-password".to_owned(), true);
        assert!(replaced.await.is_ok());
        let refusal = accounts.hold(&verified).await.err().unwrap();
        assert!(matches!(refusal, IidxError::InvalidEmailOrPassword));
        let refusal = accounts.link("compare-user-other", &verified).await.unwrap_err();
        assert!(matches!(refusal, IidxError::AccountLinked));

        // The same with requests that are on their way.
        let requests: Vec<_> = (0..12)
            .map(|number| sign_in("admin@example.test", PASSWORD).of_client(&format!("203.0.113.{number}")))
            .collect();
        let sent = join_all(requests.iter().map(|request| server.send(request)));
        let replaced = async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            accounts
                .set_password("compare-user-admin", "another-password".to_owned(), true)
                .await
        };
        let (answers, replaced) = tokio::join!(sent, replaced);
        assert!(replaced.is_ok());
        for answer in answers {
            if answer.status == 200 {
                assert_eq!(server.who(&answer.session()).await, None);
            }
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn says_nothing_about_a_failed_database() {
        let server = IidxServer::start("iidx_sign_in_outage").await;
        let page = server.sign_in(OWNER).await;
        server.server.state.app_databases.iidx.close().await;
        for request in [
            sign_in("owner@example.test", PASSWORD),
            sign_up("new@example.test"),
            Request::get("/auth/get-session").session(&page),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.body), (503, json!({ "code": "SERVICE_UNAVAILABLE" })));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn users_of_the_hub_choose_an_account_first() {
        let server = IidxServer::start("iidx_welcome").await;
        let answer = server.send(&Request::get("/auth/get-session").session("hub-other")).await;
        assert_eq!((answer.status, answer.body), (200, Value::Null));
        assert!(!answer.headers.contains_key("set-cookie"), "they are still signed in");
        let state = &server.server.state;
        for (session, page) in [("hub-other", Some("/connect")), ("hub-owner", None)] {
            let headers = Request::get("/").session(session).parts().headers;
            let visitor = state.site_sessions.visitor(server.address(), &headers).await.unwrap().unwrap();
            let welcome = crate::site::SiteApp::welcome(server.iidx(), &visitor).await;
            assert_eq!(welcome.unwrap(), page, "{session}");
        }
        let answer = server.send(&Request::get("/auth/start?provider=google&next=/import")).await;
        let location = answer.headers["location"].to_str().unwrap();
        assert!(location.starts_with("https://hub.example.test/api/auth/sso/iidx?"), "{location}");
        server.stop().await;
    }
}
