//! The game account of somebody who is signed in through the hub.

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use serde::Serialize;

use crate::{
    AppState,
    extract::{ForwardedFor, SiteAccount},
    mask::masked,
    rbms::{
        Caller, Code, LinkedAccount, NewAccount, Rbms, Result, Verified, address,
        extract::{HubSession, read_json},
        input::{Credentials, LinkedRegistration, NewPassword},
        limits::{Limit, body},
        require_json, require_own_page,
    },
    response::Success,
    site::Site,
    site_session::SignedIn,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/fe/account", get(show).post(create))
        .route("/fe/account/link", post(link).delete(unlink))
        .route("/fe/account/password", put(set_password))
        .layer(DefaultBodyLimit::max(body::ACCOUNT))
}

/// Shows people whom they are about to link before they do it.
#[derive(Serialize)]
struct Connection {
    /// Missing for those who signed in with the game account itself.
    hub: Option<HubIdentity>,
    account: Option<LinkedAccount>,
}

#[derive(Serialize)]
struct HubIdentity {
    name: String,
    email: String,
    /// What the page sends back with a change, so that nobody changes the account of somebody else who has signed in since.
    mark: String,
}

async fn show(State(rbms): State<Rbms>, visitor: SiteAccount<Rbms>) -> Result<Success<Connection>> {
    let hub = match visitor.signed_in {
        SignedIn::Hub(visitor) => Some(HubIdentity {
            mark: visitor.mark(Site::Rbms),
            email: masked(&visitor.user.email),
            name: visitor.user.name,
        }),
        SignedIn::Account(_) => None,
    };
    let account = match visitor.account {
        Some(account) => rbms.accounts.describe(&account.id).await?,
        None => None,
    };
    Ok(Success(Connection { hub, account }))
}

/// Counts what somebody tries with a password. All of these can only come from the pages.
fn admit(state: &AppState, limit: Limit, client: &ForwardedFor, user_id: &str, headers: &HeaderMap) -> Result<()> {
    require_own_page(address(state)?, headers)?;
    let limits = &state.apps.rbms.limits;
    limits.count_client(limit, client)?;
    limits.count(Limit::LinkAccount, user_id)?;
    require_json(headers)
}

async fn create(
    State(state): State<AppState>,
    HubSession(visitor): HubSession,
    client: ForwardedFor,
    request: Request,
) -> Result<(StatusCode, Success<Option<LinkedAccount>>)> {
    admit(&state, Limit::Register, &client, &visitor.user.id, request.headers())?;
    let accounts = &state.apps.rbms.accounts;
    let input: LinkedRegistration = read_json(request).await?;
    if accounts.of_user(&visitor.user.id).await?.is_some() {
        return Err(Code::GameAccountLinked.into());
    }
    let new = NewAccount {
        login_id: &input.id,
        password: &input.password,
        name: input.name.as_deref(),
        email: None,
        user_id: Some(&visitor.user.id),
    };
    let Verified { account, .. } = accounts.register(new, Caller::Page(&client)).await?;
    Ok((StatusCode::CREATED, Success(accounts.describe(&account.id).await?)))
}

async fn link(
    State(state): State<AppState>,
    HubSession(visitor): HubSession,
    client: ForwardedFor,
    request: Request,
) -> Result<Success<Option<LinkedAccount>>> {
    admit(&state, Limit::SignIn, &client, &visitor.user.id, request.headers())?;
    let accounts = &state.apps.rbms.accounts;
    let input: Credentials = read_json(request).await?;
    let verified = accounts.sign_in(&input.id, &input.password, Caller::Page(&client)).await?;
    accounts.link(&visitor.user.id, &verified).await?;
    state.apps.rbms.ai.hand_over_keys(Some(&verified.account.id)).await?;
    Ok(Success(accounts.describe(&verified.account.id).await?))
}

async fn unlink(State(state): State<AppState>, visitor: HubSession, headers: HeaderMap) -> Result<StatusCode> {
    require_own_page(address(&state)?, &headers)?;
    visitor.require_fresh()?;
    state.apps.rbms.accounts.unlink(&visitor.0.user.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_password(State(state): State<AppState>, visitor: HubSession, client: ForwardedFor, request: Request) -> Result<StatusCode> {
    admit(&state, Limit::SignIn, &client, &visitor.0.user.id, request.headers())?;
    let accounts = &state.apps.rbms.accounts;
    visitor.require_fresh()?;
    let input: NewPassword = read_json(request).await?;
    accounts
        .set_password(&visitor.0.user.id, &input.password, input.revoke_others, &client)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::rbms::testing::{FREE_PASSWORD, FREE_TOKEN, GameServer, OWNER_TOKEN, PASSWORD, Request};

    fn link(session: &str, id: &str, password: &str) -> Request {
        let body = json!({ "id": id, "password": password });
        Request::post("/fe/account/link").session(session).on_page().json(body)
    }

    async fn owner_of(server: &GameServer, account_id: &str) -> Option<String> {
        let query = sqlx::query_scalar!("SELECT user_id FROM rbms_account WHERE id = ?", account_id);
        query.fetch_one(server.database()).await.unwrap()
    }

    #[tokio::test]
    async fn links_an_account_to_whom_knows_its_password() {
        let server = GameServer::start("rbms_link").await;
        let show = Request::get("/fe/account").session("hub-other");
        let shown = server.send(&show).await;
        let mark = shown.body["data"]["hub"]["mark"].as_str().unwrap();
        assert_eq!(mark.len(), 32);
        let hub = json!({ "name": "Other \"User\" & <b>", "email": "ot***@example.test", "mark": mark });
        assert_eq!(shown.body["data"], json!({ "hub": hub, "account": null }));
        let answer = server.send(&Request::get("/auth/get-session").session("hub-other")).await;
        assert_eq!(
            (&answer.body["user"]["id"], &answer.body["user"]["loginId"]),
            (&json!("compare-user-other"), &Value::Null)
        );
        let answer = server.send(&Request::get("/auth/me").session("hub-other")).await;
        assert_eq!((answer.status, answer.code()), (409, "GAME_ACCOUNT_REQUIRED"));

        for (id, password) in [("Kuro_neko", "wrong"), ("Kurö_neko", FREE_PASSWORD), ("Kuro_neko", FREE_TOKEN)] {
            let answer = server.send(&link("hub-other", id, password)).await;
            assert_eq!((answer.status, answer.code()), (401, "UNAUTHORIZED"), "{id}");
        }
        let answer = server.send(&link("hub-other", "owner", PASSWORD)).await;
        assert_eq!((answer.status, answer.code()), (409, "GAME_ACCOUNT_LINKED"));
        assert!(!answer.body.to_string().contains("compare-user"));

        let answer = server.send(&link("hub-other", "kuro_NEKO", FREE_PASSWORD)).await;
        assert_eq!(answer.status, 200);
        let account = &answer.body["data"];
        assert_eq!((&account["id"], &account["has_password"]), (&json!("Kuro_neko"), &json!(true)));
        assert!(account["linked_at"].is_i64());
        assert_eq!(owner_of(&server, "rbms-user-free").await.as_deref(), Some("compare-user-other"));
        assert_eq!(
            server.send(&Request::get("/auth/me").session("hub-other")).await.body["id"],
            "Kuro_neko"
        );
        // The game notices nothing.
        assert_eq!(server.send(&Request::get("/auth/me").token(FREE_TOKEN)).await.status, 200);
        server.stop().await;
    }

    /// Another tab may have signed in as somebody else after the page was shown.
    #[tokio::test]
    async fn changes_nothing_for_somebody_else_than_the_page_shows() {
        let server = GameServer::start("rbms_link_viewer").await;
        let mark_of = async |session: &str| {
            let shown = server.send(&Request::get("/fe/account").session(session)).await;
            shown.body["data"]["hub"]["mark"].as_str().unwrap().to_owned()
        };
        let (owner, other) = (mark_of("hub-owner").await, mark_of("hub-other").await);
        assert_ne!(owner, other);
        let create = || {
            let body = json!({ "id": "second", "password": "local-password-1" });
            Request::post("/fe/account").session("hub-other").on_page().json(body)
        };
        let set_password = || {
            let body = json!({ "password": "another-password" });
            Request::put("/fe/account/password").session("hub-owner").on_page().json(body)
        };
        let unlink = || Request::delete("/fe/account/link").session("hub-owner").on_page();
        for (number, request) in [
            create().header("x-hub-viewer", &owner),
            link("hub-other", "Kuro_neko", FREE_PASSWORD).header("x-hub-viewer", &owner),
            set_password().header("x-hub-viewer", &other),
            unlink().header("x-hub-viewer", &other),
            unlink().header("x-hub-viewer", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (409, "VIEWER_CHANGED"), "{number}");
        }
        assert_eq!(owner_of(&server, "rbms-user-free").await, None);
        assert_eq!(owner_of(&server, "rbms-user-owner").await.as_deref(), Some("compare-user-normal"));
        assert_eq!(server.send(&Request::get("/auth/me").token(OWNER_TOKEN)).await.status, 200);

        assert_eq!(server.send(&unlink().header("x-hub-viewer", &owner)).await.status, 204);
        let linked = link("hub-other", "Kuro_neko", FREE_PASSWORD).header("x-hub-viewer", &other);
        assert_eq!(server.send(&linked).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_one_account_for_each_user() {
        let server = GameServer::start("rbms_link_second").await;
        let answer = server.send(&link("hub-owner", "Kuro_neko", FREE_PASSWORD)).await;
        assert_eq!((answer.status, answer.code()), (409, "GAME_ACCOUNT_LINKED"));
        assert_eq!(owner_of(&server, "rbms-user-free").await, None);
        let create = |session: &str, id: &str| {
            let body = json!({ "id": id, "name": "새 이름", "password": "local-password-1" });
            Request::post("/fe/account").session(session).on_page().json(body)
        };
        assert_eq!(server.send(&create("hub-owner", "second")).await.code(), "GAME_ACCOUNT_LINKED");
        assert_eq!(server.send(&create("hub-other", "OWNER")).await.code(), "IR_ACCOUNT_EXISTS");
        let answer = server.send(&create("hub-other", "second")).await;
        assert_eq!(answer.status, 201);
        assert_eq!(
            (&answer.body["data"]["id"], &answer.body["data"]["name"]),
            (&json!("second"), &json!("새 이름"))
        );
        let sign_in = Request::post("/auth/login").json(json!({ "id": "second", "password": "local-password-1" }));
        assert_eq!(server.send(&sign_in).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn two_users_cannot_link_the_same_account() {
        let server = GameServer::start("rbms_link_race").await;
        let unlinked = sqlx::query!("UPDATE rbms_account SET user_id = NULL WHERE id = 'rbms-user-owner'");
        unlinked.execute(server.database()).await.unwrap();
        let (first, second) = (
            link("hub-owner", "Kuro_neko", FREE_PASSWORD),
            link("hub-other", "Kuro_neko", FREE_PASSWORD),
        );
        let (first, second) = tokio::join!(server.send(&first), server.send(&second));
        let mut statuses = [first.status, second.status];
        statuses.sort_unstable();
        assert_eq!(statuses, [200, 409]);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_new_password_ends_what_was_signed_in() {
        let server = GameServer::start("rbms_password").await;
        let set = |session: &str, body: Value| Request::put("/fe/account/password").session(session).on_page().json(body);
        let page = server.sign_in("rbms-user-owner").await;
        let me = Request::get("/auth/me").token(OWNER_TOKEN);

        let answer = server
            .send(&set("hub-owner-stale", json!({ "password": "another-password" })))
            .await;
        assert_eq!((answer.status, answer.code()), (403, "SESSION_NOT_FRESH"));
        // Those who only know the password of the game cannot replace it.
        assert_eq!(
            server.send(&set(&page, json!({ "password": "another-password" }))).await.status,
            403
        );
        assert_eq!(server.send(&set("hub-owner", json!({ "password": "short" }))).await.status, 400);
        assert_eq!(
            server
                .send(&set("hub-other", json!({ "password": "another-password" })))
                .await
                .code(),
            "GAME_ACCOUNT_REQUIRED"
        );

        let kept = set("hub-owner", json!({ "password": "another-password", "revoke_others": false }));
        assert_eq!(server.send(&kept).await.status, 204);
        assert_eq!(server.send(&me).await.status, 200);
        let answer = server
            .send(&set("hub-owner", json!({ "password": "third-password" })).of_client("203.0.113.1"))
            .await;
        assert_eq!(answer.status, 204);
        assert_eq!(server.send(&me).await.status, 401);
        assert_eq!(server.send(&Request::get("/auth/me").session(&page)).await.status, 401);
        assert_eq!(server.send(&Request::get("/auth/me").token(FREE_TOKEN)).await.status, 200);
        for (password, status) in [(PASSWORD, 401), ("another-password", 401), ("third-password", 200)] {
            let sign_in = Request::post("/auth/login").json(json!({ "id": "owner", "password": password }));
            assert_eq!(server.send(&sign_in.of_client("203.0.113.2")).await.status, status);
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn unlinks_an_account_that_can_still_be_used() {
        let server = GameServer::start("rbms_unlink").await;
        let unlink = |session: &str| Request::delete("/fe/account/link").session(session).on_page();
        assert_eq!(server.send(&unlink("hub-owner-stale")).await.code(), "SESSION_NOT_FRESH");
        assert_eq!(server.send(&unlink("hub-other")).await.code(), "GAME_ACCOUNT_REQUIRED");
        let forget = "UPDATE rbms_account SET password = NULL WHERE id = 'rbms-user-owner'";
        sqlx::raw_sql(forget).execute(server.database()).await.unwrap();
        let answer = server.send(&unlink("hub-owner")).await;
        assert_eq!((answer.status, answer.code()), (409, "GAME_PASSWORD_REQUIRED"));
        // Without a password nobody signs in either.
        let sign_in = Request::post("/auth/login").json(json!({ "id": "owner", "password": "x" }));
        assert_eq!(server.send(&sign_in).await.status, 401);

        assert_eq!(server.send(&unlink("hub-admin")).await.status, 204);
        assert_eq!(owner_of(&server, "rbms-user-admin").await, None);
        let answer = server.send(&Request::get("/auth/me").token("rbms_token-of-the-admin")).await;
        assert_eq!(answer.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn other_pages_cannot_change_a_link() {
        let server = GameServer::start("rbms_link_origin").await;
        let requests = [
            link("hub-other", "Kuro_neko", FREE_PASSWORD),
            Request::post("/fe/account")
                .session("hub-other")
                .json(json!({ "id": "a", "password": "local-password-1" })),
            Request::put("/fe/account/password")
                .session("hub-owner")
                .json(json!({ "password": "another-password" })),
            Request::delete("/fe/account/link").session("hub-owner"),
        ];
        for request in requests {
            for origin in ["https://evil.example.test", "null"] {
                let answer = server.send(&request.clone().header("origin", origin)).await;
                assert_eq!((answer.status, answer.code()), (403, "FORBIDDEN"));
            }
        }
        let anonymous = Request::post("/fe/account/link")
            .on_page()
            .json(json!({ "id": "Kuro_neko", "password": FREE_PASSWORD }));
        assert_eq!(server.send(&anonymous).await.status, 401);
        assert_eq!(owner_of(&server, "rbms-user-free").await, None);
        assert_eq!(owner_of(&server, "rbms-user-owner").await.as_deref(), Some("compare-user-normal"));
        server.stop().await;
    }
}
