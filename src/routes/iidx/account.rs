//! The account of somebody who is signed in, and how users of the hub get one.

use axum::{
    Router,
    extract::State,
    routing::{get, post, put},
};
use serde::Serialize;

use crate::{
    AppState,
    extract::{ForwardedFor, SiteAccount},
    iidx::{
        Iidx, LinkedAccount, Result,
        extract::{HubOwner, HubSession, IidxJson},
        input::{Credentials, NewName, NewPassword},
        limits::Limit,
    },
    mask::masked,
    response::Success,
    site::Site,
    site_session::{SignedIn, Visitor},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/account", get(show).post(create))
        .route("/account/link", post(link).delete(unlink))
        .route("/account/password", put(set_password))
}

/// Shows people whom they are about to link before they do it. Every change answers with what it is like now.
#[derive(Serialize)]
struct Connection {
    /// Missing for those who signed in with a password.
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

impl From<Visitor> for HubIdentity {
    fn from(visitor: Visitor) -> Self {
        Self {
            mark: visitor.mark(Site::Iidx),
            email: masked(&visitor.user.email),
            name: visitor.user.name,
        }
    }
}

async fn show(State(iidx): State<Iidx>, visitor: SiteAccount<Iidx>) -> Result<Success<Connection>> {
    let account = match visitor.account {
        Some(account) => iidx.accounts.describe(&account.id).await?,
        None => None,
    };
    let hub = match visitor.signed_in {
        SignedIn::Hub(visitor) => Some(HubIdentity::from(*visitor)),
        SignedIn::Account(_) => None,
    };
    Ok(Success(Connection { hub, account }))
}

async fn connection(iidx: &Iidx, visitor: Visitor) -> Result<Success<Connection>> {
    let account = match iidx.accounts.of_user(&visitor.user.id).await? {
        Some(account) => iidx.accounts.describe(&account.id).await?,
        None => None,
    };
    Ok(Success(Connection {
        hub: Some(visitor.into()),
        account,
    }))
}

async fn create(
    State(iidx): State<Iidx>,
    HubSession(visitor): HubSession,
    IidxJson(input): IidxJson<NewName>,
) -> Result<Success<Connection>> {
    iidx.accounts.create_for_user(&visitor.user.id, &input.name).await?;
    connection(&iidx, visitor).await
}

/// Counts everything that takes the time of a password.
fn admit(iidx: &Iidx, client: &ForwardedFor, visitor: &Visitor) -> Result<()> {
    iidx.limits.count_client(Limit::SignIn, client)?;
    iidx.limits.count(Limit::ChangeAccount, &visitor.user.id)
}

async fn link(
    State(iidx): State<Iidx>,
    HubSession(visitor): HubSession,
    client: ForwardedFor,
    IidxJson(input): IidxJson<Credentials>,
) -> Result<Success<Connection>> {
    admit(&iidx, &client, &visitor)?;
    let verified = iidx.accounts.sign_in(&input.email, &input.password, &client).await?;
    iidx.accounts.link(&visitor.user.id, &verified).await?;
    connection(&iidx, visitor).await
}

async fn unlink(State(iidx): State<Iidx>, HubOwner(session): HubOwner) -> Result<Success<Connection>> {
    session.require_fresh()?;
    iidx.accounts.unlink(&session.0.user.id).await?;
    connection(&iidx, session.0).await
}

async fn set_password(
    State(iidx): State<Iidx>,
    HubOwner(session): HubOwner,
    client: ForwardedFor,
    IidxJson(input): IidxJson<NewPassword>,
) -> Result<Success<Connection>> {
    session.require_fresh()?;
    admit(&iidx, &client, &session.0)?;
    iidx.accounts
        .set_password(&session.0.user.id, input.password, input.revoke_others)
        .await?;
    connection(&iidx, session.0).await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};
    use sqlx::{AssertSqlSafe, raw_sql};
    use tokio::time::sleep;

    use crate::iidx::testing::{ADMIN, FREE, FREE_PASSWORD, IidxServer, OWNER, PASSWORD, Request, SOCIAL};

    fn link(session: &str, email: &str, password: &str) -> Request {
        let body = json!({ "email": email, "password": password });
        Request::post("/account/link").session(session).on_page().json(body)
    }

    fn create(session: &str, name: &str) -> Request {
        Request::post("/account").session(session).on_page().json(json!({ "name": name }))
    }

    fn set_password(session: &str, body: Value) -> Request {
        Request::put("/account/password").session(session).on_page().json(body)
    }

    fn unlink(session: &str) -> Request {
        Request::delete("/account/link").session(session).on_page()
    }

    /// The accounts with their users.
    async fn owners(server: &IidxServer) -> Vec<(String, Option<String>)> {
        let rows = sqlx::query!("SELECT id, user_id FROM iidx_account ORDER BY id");
        let rows = rows.fetch_all(server.database()).await.unwrap().into_iter();
        rows.map(|row| (row.id, row.user_id)).collect()
    }

    async fn owner_of(server: &IidxServer, account_id: &str) -> Option<String> {
        let owners = owners(server).await.into_iter();
        owners.filter(|(id, _)| id == account_id).find_map(|(_, owner)| owner)
    }

    #[tokio::test]
    async fn shows_who_somebody_is() {
        let server = IidxServer::start("iidx_account").await;
        let show = |session: &str| Request::get("/account").session(session);
        let account = json!({
            "handle": "owner", "email": "owner@example.test", "hasPassword": true, "linkedAt": "2026-01-02T00:00:00.000Z", "isEmpty": false
        });
        let answer = server.send(&show("hub-owner")).await;
        let mark = answer.body["data"]["hub"]["mark"].as_str().unwrap();
        assert_eq!(mark.len(), 32);
        assert!(!answer.body.to_string().contains("compare-user"));
        let hub = json!({ "name": "일반 사용자", "email": "us***@example.test", "mark": mark });
        assert_eq!(
            answer.body.to_string(),
            json!({ "success": true, "data": { "hub": hub, "account": account } }).to_string()
        );
        let page = server.sign_in(OWNER).await;
        assert_eq!(
            server.send(&show(&page)).await.body["data"],
            json!({ "hub": null, "account": account })
        );
        let answer = server.send(&show("hub-other")).await;
        assert_eq!((answer.status, &answer.body["data"]["account"]), (200, &Value::Null));
        assert_eq!(answer.body["data"]["hub"]["email"], "ot***@example.test");
        assert_ne!(answer.body["data"]["hub"]["mark"], hub["mark"]);
        for request in [Request::get("/account"), show("unknown")] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (401, "AUTH_REQUIRED"));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn users_of_the_hub_begin_an_account() {
        let server = IidxServer::start("iidx_account_create").await;
        for body in [
            json!({}),
            json!({ "name": "" }),
            json!({ "name": "\u{feff} " }),
            json!({ "name": "a".repeat(41) }),
            json!({ "name": "a", "email": "a@example.test" }),
        ] {
            let request = Request::post("/account").session("hub-other").on_page().json(body);
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (400, "INVALID_INPUT"));
        }
        assert_eq!(owner_of(&server, OWNER).await.as_deref(), Some("compare-user-normal"));

        let (first, second) = (create("hub-other", " 새 이름 "), create("hub-other", "둘째"));
        let (first, second) = tokio::join!(server.send(&first), server.send(&second));
        let (made, refused) = if first.status == 200 { (first, second) } else { (second, first) };
        assert_eq!((refused.status, refused.code()), (409, "ACCOUNT_LINKED"));
        let account = &made.body["data"]["account"];
        assert_eq!(
            (&account["email"], &account["hasPassword"], &account["isEmpty"]),
            (&Value::Null, &json!(false), &json!(true))
        );
        assert!(account["linkedAt"].is_string());
        let id = server.who("hub-other").await.unwrap();
        assert_eq!(id.len(), 36);
        let shown = server.send(&Request::get("/auth/get-session").session("hub-other")).await;
        assert_eq!(shown.body["user"]["email"], "other@example.test");
        assert!(["새 이름", "둘째"].contains(&shown.body["user"]["name"].as_str().unwrap()));
        assert_eq!(server.send(&create("hub-owner", "a")).await.code(), "ACCOUNT_LINKED");

        // Without an address nobody could use a password, and without a password nobody could come back.
        let answer = server
            .send(&set_password("hub-other", json!({ "password": "another-password" })))
            .await;
        assert_eq!((answer.status, answer.code()), (409, "EMAIL_REQUIRED"));
        let answer = server.send(&unlink("hub-other")).await;
        assert_eq!((answer.status, answer.code()), (409, "PASSWORD_REQUIRED"));
        server.stop().await;
    }

    /// Another tab may have signed in as somebody else after the page was shown.
    #[tokio::test]
    async fn changes_nothing_for_somebody_else_than_the_page_shows() {
        let server = IidxServer::start("iidx_account_viewer").await;
        let mark_of = async |session: &str| {
            let shown = server.send(&Request::get("/account").session(session)).await;
            shown.body["data"]["hub"]["mark"].as_str().unwrap().to_owned()
        };
        let (owner, other) = (mark_of("hub-owner").await, mark_of("hub-other").await);
        let before = owners(&server).await;
        let password = || set_password("hub-owner", json!({ "password": "another-password" }));
        for request in [
            create("hub-other", "새 이름").header("x-hub-viewer", &owner),
            link("hub-other", "free@example.test", FREE_PASSWORD).header("x-hub-viewer", &owner),
            create("hub-other", "새 이름").header("x-hub-viewer", ""),
            unlink("hub-owner").header("x-hub-viewer", &other),
            unlink("hub-owner").header("x-viewer-id", ADMIN),
            unlink("hub-other").header("x-viewer-id", OWNER),
            unlink("hub-owner").header("x-viewer-id", OWNER).header("x-hub-viewer", &other),
            password().header("x-hub-viewer", &other),
            password().header("x-viewer-id", ADMIN),
            // It says so even if the session is too old for the change.
            set_password("hub-owner-stale", json!({ "password": "another-password" })).header("x-viewer-id", ADMIN),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (409, "VIEWER_CHANGED"), "{request:?}");
        }
        assert_eq!(owners(&server).await, before);
        server.sign_in(OWNER).await;

        // Both name whoever is signed in, so everything goes on as without them.
        let mine = |request: Request| request.header("x-hub-viewer", &owner).header("x-viewer-id", OWNER);
        assert_eq!(server.send(&mine(password())).await.status, 200);
        assert_eq!(server.send(&mine(unlink("hub-owner"))).await.status, 200);
        assert_eq!(owner_of(&server, OWNER).await, None);
        let created = create("hub-other", "새 이름").header("x-hub-viewer", &other);
        assert_eq!(server.send(&created).await.status, 200);
        let linked = link("hub-other", "free@example.test", FREE_PASSWORD).header("x-hub-viewer", &other);
        assert_eq!(server.send(&linked).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn links_an_account_to_whom_knows_its_password() {
        let server = IidxServer::start("iidx_account_link").await;
        let before = owners(&server).await;
        for (number, (email, password, expected)) in [
            ("free@example.test", "wrong", (401, "INVALID_EMAIL_OR_PASSWORD")),
            ("nobody@example.test", FREE_PASSWORD, (401, "INVALID_EMAIL_OR_PASSWORD")),
            ("social@example.test", FREE_PASSWORD, (401, "INVALID_EMAIL_OR_PASSWORD")),
            ("owner@example.test", PASSWORD, (409, "ACCOUNT_LINKED")),
        ]
        .into_iter()
        .enumerate()
        {
            let request = link("hub-other", email, password).of_client(&format!("203.0.113.{number}"));
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), expected, "{email}");
            assert!(!answer.body.to_string().contains("compare-user"));
        }
        assert_eq!(owners(&server).await, before);

        let answer = server
            .send(&link("hub-other", "FREE@example.test", FREE_PASSWORD).of_client("203.0.113.9"))
            .await;
        assert_eq!(answer.status, 200);
        assert_eq!(answer.body["data"]["account"]["handle"], "free");
        assert_eq!(server.who("hub-other").await.as_deref(), Some(FREE));
        // The password still works, for the same account.
        let sign_in = Request::post("/auth/sign-in/email")
            .on_page()
            .json(json!({ "email": "free@example.test", "password": FREE_PASSWORD }));
        assert_eq!(server.send(&sign_in).await.body["user"]["id"], FREE);
        // Each user of the hub tries five times a minute, wherever they are.
        let answer = server
            .send(&link("hub-other", "free@example.test", FREE_PASSWORD).of_client("203.0.113.10"))
            .await;
        assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
        assert!(answer.body["error"]["details"]["retryAfter"].is_u64());
        server.stop().await;
    }

    #[tokio::test]
    async fn an_empty_account_makes_way_for_an_old_one() {
        let server = IidxServer::start("iidx_account_replace").await;
        server.send(&create("hub-other", "새 계정")).await;
        let new = server.who("hub-other").await.unwrap();
        let statements = [
            "INSERT INTO iidx_record (account_id, chart_id, lamp, updated_at) VALUES ('{new}', 'chart-1', 'CLEAR', NOW())",
            "INSERT INTO iidx_record_history (account_id, chart_id, lamp, source, recorded_at) VALUES ('{new}', 'chart-1', 'CLEAR', 'manual', NOW())",
            "INSERT INTO iidx_import (account_id, channel, game_version, style, generated_at, received_count, matched_count, changed_count, created_at)
                VALUES ('{new}', 'web', 1, 0, NOW(), 0, 0, 0, NOW())",
            "INSERT INTO iidx_post (id, author_id, kind, title, content, created_at, updated_at) VALUES ('own', '{new}', 'general', '', '', NOW(), NOW())",
            "INSERT INTO iidx_comment (id, post_id, author_id, content, created_at) VALUES ('own', 'foreign', '{new}', '', NOW())",
            "INSERT INTO iidx_file (`key`, owner_id, purpose, content_type, size, created_at) VALUES ('board/a.png', '{new}', 'board', 'image/png', 1, NOW())",
            "INSERT INTO iidx_follow (follower_id, followee_id, created_at) VALUES ('{new}', '{other}', NOW())",
            "INSERT INTO iidx_follow (follower_id, followee_id, created_at) VALUES ('{other}', '{new}', NOW())",
            "INSERT INTO iidx_block (blocker_id, blocked_id, created_at) VALUES ('{new}', '{other}', NOW())",
            "INSERT INTO iidx_block (blocker_id, blocked_id, created_at) VALUES ('{other}', '{new}', NOW())",
        ];
        let run = async |statement: &str| {
            let statement = statement.replace("{new}", &new).replace("{other}", OWNER);
            raw_sql(AssertSqlSafe(statement)).execute(server.database()).await.unwrap();
        };
        run("INSERT INTO iidx_post (id, author_id, kind, title, content, created_at, updated_at) VALUES ('foreign', '{other}', 'general', '', '', NOW(), NOW())").await;
        let accounts = &server.iidx().accounts;
        let client = crate::extract::ForwardedFor(None);
        let verified = accounts.sign_in("free@example.test", FREE_PASSWORD, &client).await.ok().unwrap();
        for statement in statements {
            run(statement).await;
            let refusal = accounts.link("compare-user-other", &verified).await.unwrap_err();
            assert_eq!(refusal.code(), "ACCOUNT_LINKED", "{statement}");
            assert_eq!(owner_of(&server, FREE).await, None);
            for (table, column) in [
                ("record", "account_id"),
                ("record_history", "account_id"),
                ("import", "account_id"),
                ("post", "author_id"),
                ("comment", "author_id"),
                ("file", "owner_id"),
                ("follow", "follower_id = '{new}' OR followee_id"),
                ("block", "blocker_id = '{new}' OR blocked_id"),
            ] {
                run(&format!("DELETE FROM iidx_{table} WHERE {column} = '{{new}}'")).await;
            }
        }
        let answer = server.send(&link("hub-other", "free@example.test", FREE_PASSWORD)).await;
        assert_eq!((answer.status, &answer.body["data"]["account"]["handle"]), (200, &json!("free")));
        let left: Vec<_> = owners(&server).await.into_iter().map(|(id, _)| id).collect();
        assert_eq!(left, [OWNER, FREE, ADMIN, SOCIAL]);
        assert_eq!(server.who("hub-other").await.as_deref(), Some(FREE));
        // One with a password is not replaced, even if nothing is stored in it.
        let answer = server.send(&link("hub-owner", "admin@example.test", PASSWORD)).await;
        assert_eq!((answer.status, answer.code()), (409, "ACCOUNT_LINKED"));
        server.stop().await;
    }

    #[tokio::test]
    async fn what_is_stored_while_somebody_links_is_kept() {
        let server = IidxServer::start("iidx_account_link_late").await;
        server.send(&create("hub-other", "새 계정")).await;
        let new = server.who("hub-other").await.unwrap();
        // This is what saving a record does.
        let mut saving = server.database().begin().await.unwrap();
        let locked = sqlx::query_scalar!("SELECT id FROM iidx_account WHERE id = ? FOR UPDATE", new);
        locked.fetch_one(&mut *saving).await.unwrap();
        let save = async {
            loop {
                let waiting: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM performance_schema.data_locks WHERE OBJECT_SCHEMA = DATABASE() AND LOCK_STATUS = 'WAITING'",
                )
                .fetch_one(server.database())
                .await
                .unwrap();
                if waiting > 0 {
                    break;
                }
                sleep(Duration::from_millis(10)).await;
            }
            let record = sqlx::query!(
                "INSERT INTO iidx_record (account_id, chart_id, lamp, updated_at) VALUES (?, 'chart-1', 'CLEAR', NOW())",
                new
            );
            record.execute(&mut *saving).await.unwrap();
            saving.commit().await.unwrap();
        };
        let request = link("hub-other", "free@example.test", FREE_PASSWORD);
        let (answer, ()) = tokio::join!(server.send(&request), save);
        assert_eq!((answer.status, answer.code()), (409, "ACCOUNT_LINKED"));
        assert_eq!(server.who("hub-other").await.as_deref(), Some(&*new));
        let records = sqlx::query_scalar!("SELECT COUNT(*) FROM iidx_record WHERE account_id = ?", new);
        assert_eq!(records.fetch_one(server.database()).await.unwrap(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn two_users_cannot_link_the_same_account() {
        let server = IidxServer::start("iidx_account_link_race").await;
        server
            .run("UPDATE iidx_account SET user_id = NULL WHERE user_id = 'compare-user-admin'")
            .await;
        for session in ["hub-other", "hub-admin"] {
            assert_eq!(server.send(&create(session, "새 계정")).await.status, 200);
        }
        let first = link("hub-other", "free@example.test", FREE_PASSWORD).of_client("203.0.113.1");
        let second = link("hub-admin", "free@example.test", FREE_PASSWORD).of_client("203.0.113.2");
        let (first, second) = tokio::join!(server.send(&first), server.send(&second));
        let mut statuses = [first.status, second.status];
        statuses.sort_unstable();
        assert_eq!(statuses, [200, 409]);
        // Whoever was too late keeps the account that they had.
        assert_eq!(owners(&server).await.len(), 5);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_new_password_ends_what_was_signed_in() {
        let server = IidxServer::start("iidx_account_password").await;
        let page = server.sign_in(OWNER).await;
        for (request, expected) in [
            (
                set_password("hub-owner-stale", json!({ "password": "another-password" })),
                (403, "SESSION_NOT_FRESH"),
            ),
            (
                set_password(&page, json!({ "password": "another-password" })),
                (403, "HUB_SESSION_REQUIRED"),
            ),
            (
                set_password("hub-other", json!({ "password": "another-password" })),
                (404, "ACCOUNT_REQUIRED"),
            ),
            (set_password("hub-owner", json!({ "password": "1234567" })), (400, "INVALID_INPUT")),
            (
                set_password("hub-owner", json!({ "password": "a".repeat(129) })),
                (400, "INVALID_INPUT"),
            ),
            (
                set_password("hub-owner", json!({ "password": "another-password", "more": 1 })),
                (400, "INVALID_INPUT"),
            ),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), expected);
        }
        let kept = json!({ "password": "another-password", "revokeOthers": false });
        assert_eq!(server.send(&set_password("hub-owner", kept)).await.status, 200);
        assert_eq!(server.who(&page).await.as_deref(), Some(OWNER));
        let request = set_password("hub-owner", json!({ "password": "third-password" })).of_client("203.0.113.1");
        assert_eq!(server.send(&request).await.status, 200);
        assert_eq!(server.who(&page).await, None);
        assert_eq!(server.who("hub-owner").await.as_deref(), Some(OWNER));
        for (password, status) in [(PASSWORD, 401), ("another-password", 401), ("third-password", 200)] {
            let sign_in = Request::post("/auth/sign-in/email")
                .on_page()
                .json(json!({ "email": "owner@example.test", "password": password }));
            assert_eq!(server.send(&sign_in.of_client("203.0.113.2")).await.status, status);
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn unlinks_an_account_that_can_still_be_used() {
        let server = IidxServer::start("iidx_account_unlink").await;
        assert_eq!(server.send(&unlink("hub-owner-stale")).await.code(), "SESSION_NOT_FRESH");
        let answer = server.send(&unlink("hub-other")).await;
        assert_eq!((answer.status, answer.code()), (404, "ACCOUNT_REQUIRED"));
        let page = server.sign_in(OWNER).await;
        let answer = server.send(&unlink("hub-owner")).await;
        assert_eq!((answer.status, &answer.body["data"]["account"]), (200, &Value::Null));
        assert_eq!(server.who("hub-owner").await, None);
        assert_eq!(server.who(&page).await.as_deref(), Some(OWNER));
        assert_eq!(owner_of(&server, OWNER).await, None);
        server.stop().await;
    }

    #[tokio::test]
    async fn only_the_site_and_the_hub_change_a_link() {
        let server = IidxServer::start("iidx_account_origin").await;
        let page = server.sign_in(FREE).await;
        let before = owners(&server).await;
        let requests = |session: &str| {
            [
                link(session, "free@example.test", FREE_PASSWORD),
                create(session, "a"),
                set_password(session, json!({ "password": "another-password" })),
                unlink(session),
            ]
        };
        for request in requests("hub-other").into_iter().chain(requests("hub-owner")) {
            for origin in ["https://evil.example.test", "null", ""] {
                let answer = server.send(&request.clone().header("origin", origin)).await;
                assert_eq!((answer.status, answer.code()), (403, "ORIGIN_NOT_ALLOWED"));
            }
        }
        for (session, expected) in [
            ("unknown", (401, "AUTH_REQUIRED")),
            (&page, (403, "HUB_SESSION_REQUIRED")),
            ("hub-looking", (403, "IMPERSONATING")),
        ] {
            for request in requests(session) {
                let answer = server.send(&request).await;
                assert_eq!((answer.status, answer.code()), expected, "{request:?}");
            }
        }
        // The session of another application is none here.
        for request in requests("unknown") {
            let request = request.header(
                "cookie",
                "__Host-rbms.session=hub-owner; better-auth.session_token=hub-session-owner",
            );
            assert_eq!(server.send(&request).await.status, 401);
        }
        let form = link("hub-other", "free@example.test", FREE_PASSWORD).header("content-type", "text/plain");
        assert_eq!(server.send(&form).await.code(), "UNSUPPORTED_MEDIA_TYPE");
        let broken = create("hub-other", "").text("{");
        assert_eq!(server.send(&broken).await.code(), "MALFORMED_JSON");
        let large = create("hub-other", &"a".repeat(5000));
        let answer = server.send(&large).await;
        assert_eq!((answer.status, answer.code()), (413, "PAYLOAD_TOO_LARGE"));
        assert_eq!(owners(&server).await, before);
        server.stop().await;
    }
}
