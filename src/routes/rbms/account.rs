//! The accounts of the game: how the game and the pages sign in, and tickets into the match server.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Query, Request, State},
    http::{HeaderMap, StatusCode, header::SET_COOKIE},
    response::{AppendHeaders, IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::Serialize;

use crate::{
    AppState,
    extract::ForwardedFor,
    rbms::{
        Caller, Code, IssuedToken, NewAccount, PlayerProfile, Rbms, Result, Ticket, Verified, address, bearer_token,
        extract::{GameToken, Player, RbmsPath, SiteAccount, read_json},
        input::{Credentials, GameSignIn, Registration, TokenLabel},
        limits::{Limit, body},
        require_json, require_own_page,
    },
    response::Success,
    time::Timestamp,
};

use crate::routes::site_auth::{self, SessionQuery};

/// The role of everybody who signs in with the id and the password of the game.
const PLAYER_ROLE: &str = "user";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/register", post(register))
        .route("/auth/login", post(sign_in))
        .route("/auth/me", get(me))
        .route("/auth/token/current", delete(revoke_current_token))
        .route("/auth/start", get(site_auth::start::<Rbms>))
        .route("/auth/callback", get(site_auth::callback::<Rbms>))
        .route("/auth/get-session", get(session))
        .route("/auth/sign-out", post(end_session))
        .route("/fe/auth/register", post(register_page))
        .route("/fe/auth/login", post(sign_in_page))
        .route("/fe/tokens", get(tokens).post(create_token))
        .route("/fe/tokens/{tokenId}", delete(delete_token))
        .route("/match/ticket", post(ticket))
        .layer(DefaultBodyLimit::max(body::ACCOUNT))
}

/// What the game keeps after signing in.
#[derive(Serialize)]
struct SignedIn {
    token: String,
    player: PlayerId,
    name: String,
}

#[derive(Serialize)]
struct PlayerId {
    id: String,
}

#[derive(Serialize)]
struct PageUser {
    user: PageAccount,
}

#[derive(Serialize)]
struct PageAccount {
    id: String,
    login_id: String,
    name: String,
    role: &'static str,
}

#[derive(Serialize)]
struct CreatedToken {
    token: String,
    created_at: i64,
}

/// The token that a game had before no longer works once it has another one.
async fn issue_token(rbms: &Rbms, verified: Verified, label: &str, previous: Option<String>) -> Result<SignedIn> {
    let token = rbms.accounts.issue_token(&verified, label).await?;
    if let Some(previous) = previous {
        rbms.accounts.revoke_token(&previous).await?;
    }
    Ok(SignedIn {
        token,
        player: PlayerId {
            id: verified.account.login_id,
        },
        name: verified.account.name,
    })
}

async fn register(State(rbms): State<Rbms>, client: ForwardedFor, request: Request) -> Result<(StatusCode, Json<SignedIn>)> {
    rbms.limits.count_client(Limit::Register, &client)?;
    require_json(request.headers())?;
    let previous = bearer_token(request.headers());
    let input: Registration = read_json(request).await?;
    let verified = rbms.accounts.register(new_account(&input), Caller::Game).await?;
    Ok((StatusCode::CREATED, Json(issue_token(&rbms, verified, "register", previous).await?)))
}

async fn sign_in(State(rbms): State<Rbms>, client: ForwardedFor, request: Request) -> Result<Json<SignedIn>> {
    rbms.limits.count_client(Limit::SignIn, &client)?;
    require_json(request.headers())?;
    let previous = bearer_token(request.headers());
    let input: GameSignIn = read_json(request).await?;
    let verified = rbms.accounts.sign_in(&input.id, &input.password, Caller::Game).await?;
    Ok(Json(issue_token(&rbms, verified, "login", previous).await?))
}

fn new_account(input: &Registration) -> NewAccount<'_> {
    NewAccount {
        login_id: &input.id,
        password: &input.password,
        name: input.name.as_deref(),
        email: Some(&input.email),
        user_id: None,
    }
}

async fn me(State(rbms): State<Rbms>, Player(account): Player) -> Result<Json<PlayerProfile>> {
    Ok(Json(rbms.profile(account).await?))
}

async fn revoke_current_token(State(rbms): State<Rbms>, client: ForwardedFor, headers: HeaderMap) -> Result<StatusCode> {
    rbms.limits.count_client(Limit::RevokeCurrentToken, &client)?;
    let token = bearer_token(&headers).ok_or(Code::Unauthorized)?;
    if rbms.accounts.revoke_token(&token).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Code::Unauthorized.into())
    }
}

async fn register_page(State(state): State<AppState>, client: ForwardedFor, request: Request) -> Result<Response> {
    let rbms = &state.apps.rbms;
    let headers = request.headers().clone();
    require_own_page(address(&state)?, &headers)?;
    rbms.limits.count_client(Limit::Register, &client)?;
    require_json(&headers)?;
    let input: Registration = read_json(request).await?;
    let verified = rbms.accounts.register(new_account(&input), Caller::Page(&client)).await?;
    Ok((StatusCode::CREATED, start_session(&state, verified, &headers).await?).into_response())
}

async fn sign_in_page(State(state): State<AppState>, client: ForwardedFor, request: Request) -> Result<Response> {
    let rbms = &state.apps.rbms;
    let headers = request.headers().clone();
    require_own_page(address(&state)?, &headers)?;
    rbms.limits.count_client(Limit::SignIn, &client)?;
    require_json(&headers)?;
    let input: Credentials = read_json(request).await?;
    let verified = rbms.accounts.sign_in(&input.id, &input.password, Caller::Page(&client)).await?;
    Ok(start_session(&state, verified, &headers).await?.into_response())
}

async fn start_session(state: &AppState, verified: Verified, headers: &HeaderMap) -> Result<impl IntoResponse + use<>> {
    let held = state.apps.rbms.accounts.hold(&verified).await?;
    let sessions = &state.site_sessions;
    let cookie = sessions.create_for_account(address(state)?, &verified.account.id, headers).await?;
    held.commit().await?;
    let user = PageAccount {
        id: verified.account.id,
        login_id: verified.account.login_id,
        name: verified.account.name,
        role: PLAYER_ROLE,
    };
    Ok((AppendHeaders([(SET_COOKIE, cookie)]), Success(PageUser { user })))
}

/// Tells a page who is signed in, or `null`.
async fn session(State(state): State<AppState>, client: ForwardedFor, query: Query<SessionQuery>, headers: HeaderMap) -> Result<Response> {
    state.apps.rbms.limits.count_visitor(Limit::Session, &client)?;
    Ok(site_auth::show_session::<Rbms>(State(state), query, headers).await)
}

async fn end_session(State(state): State<AppState>, client: ForwardedFor, headers: HeaderMap) -> Result<Response> {
    state.apps.rbms.limits.count_visitor(Limit::Session, &client)?;
    Ok(site_auth::sign_out::<Rbms>(State(state), headers).await)
}

async fn tokens(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<Vec<IssuedToken>>> {
    Ok(Success(rbms.accounts.tokens(&account.id).await?))
}

async fn create_token(State(state): State<AppState>, SiteAccount(account): SiteAccount, request: Request) -> Result<Response> {
    let accounts = &state.apps.rbms.accounts;
    let (mut parts, body) = request.into_parts();
    let input: TokenLabel = read_json(Request::from_parts(parts.clone(), body)).await?;
    let token = accounts.create_token(&account.id, &input.label).await?;
    // The body can take as long as it likes, and somebody may have taken the account back meanwhile.
    let current = SiteAccount::from_request_parts(&mut parts, &state).await;
    if !current.is_ok_and(|SiteAccount(current)| current.id == account.id) {
        accounts.revoke_token(&token).await?;
        return Err(Code::Unauthorized.into());
    }
    let created_at = Timestamp::now().millis();
    Ok((StatusCode::CREATED, Success(CreatedToken { token, created_at })).into_response())
}

async fn delete_token(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, RbmsPath(id): RbmsPath<String>) -> Result<StatusCode> {
    if rbms.accounts.delete_token(&account.id, &id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(Code::NotFound.into())
    }
}

/// Says that there is no match server before it asks who the player is, because the game tells the two apart.
async fn ticket(State(state): State<AppState>, request: Request) -> Result<Json<Ticket>> {
    use axum::RequestExt;

    let rbms = &state.apps.rbms;
    let signer = rbms.tickets.as_ref().as_ref().map_err(|reason| *reason)?;
    let mut request = request;
    let GameToken(account) = request.extract_parts_with_state(&state).await?;
    rbms.limits.count(Limit::MatchTicket, &account.id)?;
    let name = if account.name.is_empty() {
        &account.login_id
    } else {
        &account.name
    };
    Ok(Json(signer.issue(&account.id, name)?))
}

#[cfg(test)]
mod tests {
    use futures_util::future::join_all;
    use serde_json::{Value, json};
    use sqlx::raw_sql;

    use crate::{
        rbms::{
            address,
            testing::{FREE_PASSWORD, FREE_TOKEN, GameServer, OWNER_TOKEN, PASSWORD, Request},
        },
        site::SiteApp,
    };

    fn sign_in(id: &str, password: &str) -> Request {
        let body = json!({ "api_version": 1, "id": id, "password": password, "email": null, "name": null });
        Request::post("/auth/login").json(body)
    }

    fn registration(id: &str, email: &str) -> Value {
        json!({ "api_version": 1, "id": id, "password": "local-password-1", "email": email, "name": null })
    }

    #[tokio::test]
    async fn the_game_registers_and_stays_signed_in() {
        let server = GameServer::start("rbms_register").await;
        let request = Request::post("/auth/register").json(registration("New_player", "NEW@Example.com"));
        let answer = server.send(&request).await;
        assert_eq!(answer.status, 201);
        let token = answer.body["token"].as_str().unwrap();
        assert_eq!(
            answer.body,
            json!({ "token": token, "player": { "id": "New_player" }, "name": "New_player" })
        );
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        assert!(!answer.headers.contains_key("set-cookie"));

        let answer = server.send(&Request::get("/auth/me").token(token)).await;
        assert_eq!(answer.status, 200);
        assert_eq!(
            answer.body.to_string(),
            r#"{"id":"New_player","name":"New_player","total_plays":0,"rank_points":0,"extra":{"rank":"","normal_rank_points":0,"dans":[]}}"#
        );
        let stored = sqlx::query!("SELECT email, user_id, linked_at, password FROM rbms_account WHERE login_id = 'new_player'");
        let stored = stored.fetch_one(server.database()).await.unwrap();
        assert_eq!(stored.email.as_deref(), Some("new@example.com"));
        assert_eq!((stored.user_id, stored.linked_at), (None, None));
        assert_eq!(stored.password.unwrap().len(), 161);

        for body in [
            registration("NEW_PLAYER", "other@example.com"),
            registration("other", "new@example.COM"),
            registration("OWNER", "third@example.com"),
        ] {
            let answer = server
                .send(&Request::post("/auth/register").json(body).of_client("203.0.113.9"))
                .await;
            assert_eq!((answer.status, answer.code()), (409, "IR_ACCOUNT_EXISTS"));
        }
        server.stop().await;
    }

    /// The original server keeps the name for whoever plays without an account. The pages tell from the details that it is the id.
    #[tokio::test]
    async fn nobody_can_be_called_guest() {
        let server = GameServer::start("rbms_reserved_id").await;
        for (id, client) in [("guest", "203.0.113.1"), ("Guest", "203.0.113.2")] {
            let body = registration(id, "guest@example.com");
            for request in [
                Request::post("/auth/register").json(body.clone()),
                Request::post("/fe/auth/register").on_page().json(body.clone()),
                Request::post("/fe/account").session("hub-other").on_page().json(body),
            ] {
                let answer = server.send(&request.of_client(client)).await;
                let expected = json!({
                    "success": false,
                    "error": {
                        "code": "VALIDATION_ERROR",
                        "message": "요청 형식이 올바르지 않습니다.",
                        "details": { "field": "id", "reason": "invalid_format" },
                    },
                });
                assert_eq!((answer.status, answer.body), (400, expected), "{id}");
            }
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn accounts_of_the_original_sign_in_with_their_password() {
        let server = GameServer::start("rbms_sign_in").await;
        let answer = server.send(&sign_in("OWNER", PASSWORD).token(OWNER_TOKEN)).await;
        assert_eq!(answer.status, 200);
        let token = answer.body["token"].as_str().unwrap().to_owned();
        assert_eq!(answer.body, json!({ "token": token, "player": { "id": "owner" }, "name": "주인" }));
        // The token that the game had before is gone, but only that one.
        assert_eq!(server.send(&Request::get("/auth/me").token(OWNER_TOKEN)).await.status, 401);
        let answer = server.send(&Request::get("/auth/me").token(&token)).await;
        assert_eq!(answer.body["total_plays"], 2);

        assert_eq!(server.send(&sign_in("Kuro_neko", FREE_PASSWORD)).await.status, 200);
        for (number, (id, password)) in [
            ("owner", "wrong"),
            ("owner", "correct horse batterY"),
            ("nobody", PASSWORD),
            ("öwner", PASSWORD),
            ("ｏｗｎｅｒ", PASSWORD),
            ("owner\u{200b}", PASSWORD),
            ("owner ", PASSWORD),
        ]
        .into_iter()
        .enumerate()
        {
            let answer = server
                .send(&sign_in(id, password).token(&token).of_client(&format!("203.0.113.{number}")))
                .await;
            assert_eq!((answer.status, answer.code()), (401, "UNAUTHORIZED"), "{id}");
        }
        // Whoever fails keeps the token that they have.
        assert_eq!(server.send(&Request::get("/auth/me").token(&token)).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn only_a_token_that_is_gone_is_refused() {
        let server = GameServer::start("rbms_tokens").await;
        let me = |token: &str| Request::get("/auth/me").token(token);
        for token in ["rbms_revoked-token-of-the-owner", "rbms_unknown", "unknown"] {
            let answer = server.send(&me(token)).await;
            assert_eq!((answer.status, answer.code()), (401, "UNAUTHORIZED"), "{token}");
            assert_eq!(answer.body["error"]["message"], "인증이 필요합니다.");
        }
        assert_eq!(server.send(&Request::get("/auth/me")).await.status, 401);
        // Neither the sign-in of the hub nor a session of a page replaces a token that does not work.
        assert_eq!(server.send(&me("rbms_unknown").session("hub-owner")).await.status, 401);

        // Whatever happens to the user of the hub, the game stays signed in.
        for change in [
            "UPDATE user SET banned = 1 WHERE id = 'compare-user-normal'",
            "DELETE FROM user WHERE id = 'compare-user-normal'",
        ] {
            raw_sql(change).execute(server.database()).await.unwrap();
            let answer = server.send(&me(OWNER_TOKEN)).await;
            assert_eq!((answer.status, &answer.body["id"]), (200, &json!("owner")), "{change}");
        }

        let revoke = Request::delete("/auth/token/current");
        let answer = server.send(&revoke.clone().token(OWNER_TOKEN)).await;
        assert_eq!((answer.status, answer.body), (204, Value::Null));
        assert_eq!(server.send(&revoke.token(OWNER_TOKEN)).await.status, 401);
        assert_eq!(server.send(&me(OWNER_TOKEN)).await.status, 401);

        // The game would forget its token after a 401, although nobody knows whether it still works.
        raw_sql("RENAME TABLE rbms_api_token TO rbms_api_token_away")
            .execute(server.database())
            .await
            .unwrap();
        let answer = server.send(&me(FREE_TOKEN)).await;
        assert_eq!((answer.status, answer.code()), (500, "INTERNAL_ERROR"));
        raw_sql("RENAME TABLE rbms_api_token_away TO rbms_api_token")
            .execute(server.database())
            .await
            .unwrap();
        assert_eq!(server.send(&me(FREE_TOKEN)).await.status, 200);

        let mut connections = Vec::new();
        for _ in 0..6 {
            connections.push(server.server.state.app_databases.rbms.acquire().await.unwrap());
        }
        assert_eq!(server.send(&me(FREE_TOKEN)).await.status, 500);
        drop(connections);
        server.server.switch("rbms", "off").await;
        let answer = server.send(&me("rbms_unknown")).await;
        assert_eq!((answer.status, answer.code()), (503, "SERVICE_UNAVAILABLE"));
        server.stop().await;
    }

    #[tokio::test]
    async fn notes_once_a_minute_that_a_token_was_used() {
        let server = GameServer::start("rbms_last_used").await;
        let last_used = async || {
            let query = sqlx::query_scalar!("SELECT last_used_at FROM rbms_api_token WHERE id = 'rbms-token-owner'");
            query.fetch_one(server.database()).await.unwrap().unwrap()
        };
        let request = Request::get("/auth/me").token(OWNER_TOKEN);
        server.send(&request).await;
        let first = last_used().await;
        assert!(first > 1_767_312_000_000);
        server.send(&request).await;
        assert_eq!(last_used().await, first);
        server.stop().await;
    }

    #[tokio::test]
    async fn only_one_of_several_gets_an_id() {
        let server = GameServer::start("rbms_register_race").await;
        let requests: Vec<_> = (0..4)
            .map(|number| {
                let body = registration("contested", &format!("player{number}@example.com"));
                Request::post("/auth/register").json(body).of_client(&format!("203.0.113.{number}"))
            })
            .collect();
        let answers = join_all(requests.iter().map(|request| server.send(request))).await;
        let mut statuses: Vec<_> = answers.iter().map(|answer| answer.status).collect();
        statuses.sort_unstable();
        assert_eq!(statuses, [201, 409, 409, 409]);
        server.stop().await;
    }

    #[tokio::test]
    async fn counts_attempts_before_it_reads_them() {
        let server = GameServer::start("rbms_limits").await;
        for number in 0..5 {
            let answer = server
                .send(&Request::post("/auth/login").json(json!({})).of_client("203.0.113.1"))
                .await;
            assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"), "{number}");
            assert_eq!(answer.body["error"]["details"]["field"], "id");
        }
        for request in [
            sign_in("owner", PASSWORD),
            Request::post("/fe/auth/login")
                .on_page()
                .json(json!({ "id": "owner", "password": PASSWORD })),
        ] {
            let answer = server.send(&request.of_client("203.0.113.1")).await;
            assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
            assert!(answer.headers.contains_key("retry-after"));
            assert!(answer.body["error"].get("details").is_none());
        }
        let large = json!({ "id": "a".repeat(20_000), "password": PASSWORD });
        let answer = server.send(&Request::post("/auth/login").json(large)).await;
        assert_eq!((answer.status, answer.code()), (413, "IR_PAYLOAD_TOO_LARGE"));
        let form = Request::post("/auth/login").header("content-type", "text/plain").text("{}");
        assert_eq!(server.send(&form).await.status, 400);
        server.stop().await;
    }

    #[tokio::test]
    async fn pages_sign_in_with_the_password_of_the_game() {
        let server = GameServer::start("rbms_pages").await;
        let credentials = |path| Request::post(path).json(json!({ "id": "KURO_neko", "password": FREE_PASSWORD }));
        for (origin, status) in [
            (None, 403),
            (Some("null"), 403),
            (Some("https://game.example.test.evil.test"), 403),
            (Some("http://game.example.test"), 403),
            (Some("https://game.example.test:8443"), 403),
        ] {
            let request = credentials("/fe/auth/login");
            let request = origin.map_or(request.clone(), |origin| request.header("origin", origin));
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (status, "FORBIDDEN"), "{origin:?}");
        }
        let answer = server.send(&credentials("/fe/auth/login").on_page()).await;
        assert_eq!(answer.status, 200);
        let user = json!({ "id": "rbms-user-free", "login_id": "Kuro_neko", "name": "黒猫", "role": "user" });
        assert_eq!(answer.body, json!({ "success": true, "data": { "user": user } }));
        let cookie = answer.headers["set-cookie"].to_str().unwrap();
        assert!(
            cookie.ends_with("; Max-Age=604800; Path=/; HttpOnly; Secure; SameSite=Lax"),
            "{cookie}"
        );
        let session = answer.session();
        let tokens = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_api_token WHERE account_id = 'rbms-user-free'");
        assert_eq!(tokens.fetch_one(server.database()).await.unwrap(), 1);

        let answer = server.send(&Request::get("/auth/get-session").session(&session)).await;
        assert!(!answer.headers.contains_key("set-cookie"));
        assert_eq!(
            answer.body["user"],
            json!({
                "id": "rbms-user-free", "name": "黒猫", "email": "kuro@example.test", "image": null, "role": "user", "loginId": "Kuro_neko"
            })
        );
        assert_eq!(
            server.send(&Request::get("/auth/me").session(&session)).await.body["id"],
            "Kuro_neko"
        );

        // The hub does not know this session.
        let hub = reqwest::Client::new().get(format!("http://{}/api/auth/token", server.server.address));
        let hub = hub.header("cookie", format!("__Host-rbms.session={session}")).send().await.unwrap();
        assert_eq!(hub.status(), 401);

        let sign_out = Request::post("/auth/sign-out").session(&session);
        assert_eq!(server.send(&sign_out).await.status, 403, "another page could sign visitors out");
        let answer = server.send(&sign_out.on_page()).await;
        assert_eq!((answer.status, answer.body), (200, json!({ "success": true })));
        assert!(answer.headers["set-cookie"].to_str().unwrap().contains("Max-Age=0"));
        let answer = server.send(&Request::get("/auth/get-session").session(&session)).await;
        assert_eq!((answer.status, answer.body), (200, Value::Null));
        assert_eq!(server.send(&Request::get("/auth/me").session(&session)).await.status, 401);
        server.stop().await;
    }

    #[tokio::test]
    async fn pages_register_with_an_address() {
        let server = GameServer::start("rbms_page_register").await;
        let request = Request::post("/fe/auth/register").on_page();
        let body = json!({ "id": "web_player", "password": "local-password-1", "email": "web@example.com", "name": "웹" });
        let answer = server.send(&request.clone().json(body.clone())).await;
        assert_eq!(answer.status, 201);
        assert_eq!(answer.body["data"]["user"]["login_id"], "web_player");
        assert_eq!(answer.body["data"]["user"]["name"], "웹");
        let session = answer.session();
        let answer = server.send(&Request::get("/fe/tokens").session(&session)).await;
        assert_eq!(answer.body, json!({ "success": true, "data": [] }));
        assert_eq!(server.send(&request.json(body)).await.code(), "IR_ACCOUNT_EXISTS");
        server.stop().await;
    }

    #[tokio::test]
    async fn a_browser_is_signed_in_as_one_player() {
        let server = GameServer::start("rbms_page_again").await;
        let first = server.sign_in("rbms-user-owner").await;
        let me = |session: &str| Request::get("/auth/me").session(session);
        assert_eq!(server.send(&me(&first)).await.body["id"], "owner");
        let request = Request::post("/fe/auth/login").on_page().session(&first);
        let answer = server
            .send(&request.json(json!({ "id": "Kuro_neko", "password": FREE_PASSWORD })))
            .await;
        let second = answer.session();
        assert_eq!(server.send(&me(&first)).await.status, 401);
        assert_eq!(server.send(&me(&second)).await.body["id"], "Kuro_neko");
        server.stop().await;
    }

    #[tokio::test]
    async fn a_ban_of_the_user_reaches_the_pages_but_not_the_game() {
        let server = GameServer::start("rbms_banned").await;
        let page = server.sign_in("rbms-user-owner").await;
        let sign_in_page = Request::post("/fe/auth/login")
            .on_page()
            .json(json!({ "id": "owner", "password": PASSWORD }));
        let ban = async |change: &'static str| {
            raw_sql(change).execute(server.database()).await.unwrap();
        };
        for (change, statuses) in [
            ("UPDATE user SET banned = 1 WHERE id = 'compare-user-normal'", [403, 401, 401, 401]),
            (
                "UPDATE user SET ban_expires = NOW() + INTERVAL 1 DAY WHERE id = 'compare-user-normal'",
                [403, 401, 401, 401],
            ),
            (
                "UPDATE user SET ban_expires = NOW() - INTERVAL 1 DAY WHERE id = 'compare-user-normal'",
                [200, 200, 200, 201],
            ),
        ] {
            ban(change).await;
            let requests = [
                sign_in_page.clone(),
                Request::get("/auth/me").session(&page),
                Request::get("/fe/tokens").session(&page),
                Request::post("/fe/tokens").session(&page).on_page().json(json!({})),
            ];
            let mut answered = Vec::new();
            for request in &requests {
                answered.push(server.send(request).await.status);
            }
            assert_eq!(answered, statuses, "{change}");
            assert_eq!(
                server.send(&sign_in("owner", PASSWORD).of_client(change)).await.status,
                200,
                "{change}"
            );
            assert_eq!(
                server.send(&Request::get("/auth/me").token(OWNER_TOKEN)).await.status,
                200,
                "{change}"
            );
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn a_token_beside_the_cookie_does_not_replace_the_origin() {
        let server = GameServer::start("rbms_origin").await;
        let page = server.sign_in("rbms-user-owner").await;
        for request in [
            Request::post("/fe/tokens").json(json!({})),
            Request::delete("/fe/tokens/rbms-token-owner"),
            Request::post("/auth/sign-out"),
        ] {
            let request = request.session(&page).token("x").header("origin", "https://evil.example.test");
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (403, "FORBIDDEN"));
        }
        assert_eq!(
            server.send(&Request::get("/fe/tokens").session(&page)).await.body["data"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        // The game has no cookie.
        let revoke = Request::delete("/auth/token/current").token(OWNER_TOKEN);
        assert_eq!(server.send(&revoke).await.status, 204);
        server.stop().await;
    }

    #[tokio::test]
    async fn counts_visitors_before_it_looks_for_their_session() {
        let server = GameServer::start("rbms_session_limit").await;
        let request = Request::get("/auth/get-session").session("unknown").of_client("203.0.113.1");
        for _ in 0..120 {
            assert_eq!(server.send(&request).await.status, 200);
        }
        // Without a database, only what never looks for a session can answer.
        server.database().close().await;
        assert_eq!(server.send(&request).await.status, 429);
        assert_eq!(server.send(&request.of_client("203.0.113.2")).await.status, 500);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_slow_request_gets_no_token_from_a_session_that_ended() {
        let server = GameServer::start("rbms_slow_token").await;
        let page = server.sign_in("rbms-user-owner").await;
        let (send, body) = tokio::sync::oneshot::channel::<&'static str>();
        let body = reqwest::Body::wrap_stream(futures_util::stream::once(body));
        let request = Request::post("/fe/tokens").session(&page).on_page().json(json!({}));
        let slow = server.send_streaming(&request, body);
        let taken_back = async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let set = Request::put("/fe/account/password").session("hub-owner").on_page();
            assert_eq!(server.send(&set.json(json!({ "password": "another-password" }))).await.status, 204);
            send.send("{}").unwrap();
        };
        let (answer, ()) = tokio::join!(slow, taken_back);
        assert_eq!(answer.status, 401);
        let working = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_api_token WHERE account_id = 'rbms-user-owner' AND revoked = FALSE");
        assert_eq!(working.fetch_one(server.database()).await.unwrap(), 0);
        server.stop().await;
    }

    #[tokio::test]
    async fn users_of_the_hub_come_back_from_it() {
        let server = GameServer::start("rbms_hub").await;
        let answer = server.send(&Request::get("/auth/get-session").session("hub-admin")).await;
        assert_eq!(
            (&answer.body["user"]["role"], &answer.body["user"]["loginId"]),
            (&json!("admin"), &json!("admin"))
        );
        // The password of the game makes nobody an administrator.
        let page = server.sign_in("rbms-user-admin").await;
        let answer = server.send(&Request::get("/auth/get-session").session(&page)).await;
        assert_eq!(answer.body["user"]["role"], "user");

        // Whoever has no account yet has to choose one first.
        let state = &server.server.state;
        for (session, page) in [("hub-other", Some("/connect")), ("hub-owner", None)] {
            let headers = Request::get("/").session(session).parts().headers;
            let visitor = state
                .site_sessions
                .visitor(address(state).unwrap(), &headers)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(server.rbms().welcome(&visitor).await.unwrap(), page, "{session}");
        }
        let answer = server.send(&Request::get("/auth/start?provider=github&next=/folders")).await;
        let location = answer.headers["location"].to_str().unwrap();
        assert!(location.starts_with("https://hub.example.test/api/auth/sso/rbms?"), "{location}");

        let statement = "DELETE FROM user WHERE id = 'compare-user-admin'";
        let mut transaction = server.database().begin().await.unwrap();
        server
            .server
            .state
            .user_cleanups
            .run(&mut transaction, "compare-user-admin")
            .await
            .unwrap();
        raw_sql(statement).execute(&mut *transaction).await.unwrap();
        transaction.commit().await.unwrap();
        assert_eq!(server.send(&Request::get("/auth/me").session(&page)).await.status, 401);
        assert_eq!(
            server.send(&Request::get("/auth/me").token("rbms_token-of-the-admin")).await.status,
            200
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn an_account_only_has_so_many_attempts_from_pages() {
        let server = GameServer::start("rbms_attempts").await;
        // All of these are the same client, but do not run into the limit for its requests.
        let limits = &server.rbms().limits;
        let client = |address: &str| crate::extract::ForwardedFor(Some(address.to_owned()));
        for _ in 0..19 {
            limits.count_password("rbms-user-owner", &client("203.0.113.1")).ok().unwrap();
        }
        let attempt = |id: &str, password: &str, address: &str| {
            let body = json!({ "id": id, "password": password });
            Request::post("/fe/auth/login").on_page().json(body).of_client(address)
        };
        // What is right does not count.
        for _ in 0..2 {
            assert_eq!(server.send(&attempt("owner", PASSWORD, "203.0.113.1")).await.status, 200);
        }
        assert_eq!(server.send(&attempt("owner", "wrong", "203.0.113.1")).await.status, 401);
        let answer = server.send(&attempt("OWNER", PASSWORD, "203.0.113.1")).await;
        assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
        assert_eq!(answer.body["error"]["details"]["reason"], "account_attempts");
        // Nobody can keep the player from playing or from signing in elsewhere like this.
        assert_eq!(server.send(&sign_in("owner", PASSWORD).of_client("203.0.113.2")).await.status, 200);
        assert_eq!(server.send(&attempt("owner", PASSWORD, "203.0.113.2")).await.status, 200);
        assert_eq!(server.send(&attempt("admin", PASSWORD, "203.0.113.3")).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn owners_manage_their_tokens() {
        let server = GameServer::start("rbms_token_list").await;
        let session = server.sign_in("rbms-user-owner").await;
        let list = Request::get("/fe/tokens").session(&session);
        let answer = server.send(&list).await;
        assert_eq!(
            answer.body["data"],
            json!([{ "id": "rbms-token-owner", "label": "게임", "created_at": 1_767_225_600_000_i64, "last_used_at": 1_767_312_000_000_i64 }])
        );
        let create = Request::post("/fe/tokens").session(&session).on_page();
        let answer = server.send(&create.clone().json(json!({ "label": "노트북" }))).await;
        assert_eq!(answer.status, 201);
        assert!(answer.body["data"]["created_at"].is_i64());
        let token = answer.body["data"]["token"].as_str().unwrap().to_owned();
        assert_eq!(server.send(&Request::get("/auth/me").token(&token)).await.status, 200);
        assert_eq!(server.send(&create.json(json!({ "label": "a".repeat(65) }))).await.status, 400);

        // A token is no way to get more tokens, and nobody sees those of others.
        assert_eq!(server.send(&Request::get("/fe/tokens").token(OWNER_TOKEN)).await.status, 401);
        let delete = |id: &str| Request::delete(&format!("/fe/tokens/{id}")).session(&session).on_page();
        assert_eq!(server.send(&delete("rbms-token-free")).await.status, 404);
        assert_eq!(server.send(&delete("rbms-token-owner")).await.status, 204);
        assert_eq!(server.send(&Request::get("/auth/me").token(OWNER_TOKEN)).await.status, 401);
        assert_eq!(server.send(&Request::get("/auth/me").token(FREE_TOKEN)).await.status, 200);
        assert_eq!(server.send(&list).await.body["data"].as_array().unwrap().len(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn players_get_tickets_for_matches() {
        let server = GameServer::start("rbms_ticket").await;
        let request = Request::post("/match/ticket").token(FREE_TOKEN);
        let answer = server.send(&request).await;
        assert_eq!(answer.status, 200);
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        assert_eq!(answer.body["url"], "wss://match.example.test");
        let claims = crate::rbms::testing::read_ticket(answer.body["ticket"].as_str().unwrap());
        assert_eq!((&claims["sub"], &claims["name"]), (&json!("rbms-user-free"), &json!("黒猫")));
        assert_eq!(server.send(&Request::post("/match/ticket")).await.status, 401);
        assert_eq!(
            server
                .send(&Request::post("/match/ticket").session("hub-owner").on_page())
                .await
                .status,
            401
        );
        for _ in 1..20 {
            assert_eq!(server.send(&request).await.status, 200);
        }
        assert_eq!(server.send(&request).await.status, 429);
        server.stop().await;

        let server = GameServer::start_unconfigured("rbms_no_ticket").await;
        for request in [request, Request::post("/match/ticket")] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (503, "SERVICE_NOT_CONFIGURED"));
            assert_eq!(answer.body["error"]["details"], json!({ "reason": "match_server_missing" }));
        }
        // The pages are where they always are unless the settings say otherwise.
        let request = Request::post("/fe/auth/login")
            .on_page()
            .json(json!({ "id": "owner", "password": PASSWORD }));
        assert_eq!(server.send(&request).await.status, 403);
        assert_eq!(server.send(&sign_in("owner", PASSWORD)).await.status, 200);
        server.stop().await;
    }
}
