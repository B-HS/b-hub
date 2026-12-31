//! Locked pages, and the keys that open them on the devices of the user. The hub reads neither.

use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header::IF_MATCH},
    middleware::from_fn_with_state,
    routing::{get, post, put},
};
use uuid::Uuid;

use super::{limit, limit_writing};
use crate::{
    AppState,
    error::{AppError, Result},
    extract::{CurrentSession, CurrentUser, Id, ValidJson},
    memo::{LockedContent, Memo, NewLock, NewPassword, NewVault, Receipt, Unlock, Vault},
    response::Success,
};

/// The largest text in base64, with what is around it.
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

pub fn router(state: &AppState) -> Router<AppState> {
    let texts = Router::new()
        .route("/pages/{id}/document", put(write))
        .route("/pages/{id}/lock", post(lock))
        .route("/pages/{id}/unlock", post(unlock))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(from_fn_with_state(state.clone(), limit_writing));
    let changing = Router::new()
        .route("/vault", post(create).patch(change_password))
        .route("/vault/reset", post(reset))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new().route("/vault", get(show)).merge(changing).merge(texts)
}

async fn show(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<Vault>> {
    memo.vault(&user.id).await.map(Success)
}

async fn create(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewVault>,
) -> Result<(StatusCode, Success<Vault>)> {
    let vault = memo.create_vault(&user.id, &new).await?;
    Ok((StatusCode::CREATED, Success(vault)))
}

async fn change_password(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewPassword>,
) -> Result<Success<Vault>> {
    memo.change_password(&user.id, &new).await.map(Success)
}

async fn reset(
    CurrentSession(current): CurrentSession,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewVault>,
) -> Result<Success<Vault>> {
    memo.reset_vault(&current.user.id, &new, current.session.created_at)
        .await
        .map(Success)
}

async fn lock(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewLock>,
) -> Result<Success<Receipt>> {
    memo.lock(&user.id, page_id, new).await.map(Success)
}

/// Writes the text of a locked page. `If-Match` names the revision that the device has read.
async fn write(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    headers: HeaderMap,
    ValidJson(new): ValidJson<LockedContent>,
) -> Result<Success<Receipt>> {
    let revision = headers
        .get(IF_MATCH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().trim_matches('"').parse().ok())
        .ok_or(AppError::MemoStaleDocument)?;
    memo.write_locked(&user.id, page_id, revision, new).await.map(Success)
}

async fn unlock(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<Unlock>,
) -> Result<Success<Receipt>> {
    memo.unlock(&user.id, page_id, new).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::{HeaderValue, Method, header};
    use base64::{Engine, prelude::BASE64_STANDARD};
    use serde_json::{Value, json};
    use sqlx::{AssertSqlSafe, query, query_scalar};
    use tokio::time::sleep;
    use yrs::{Doc, ReadTxn, StateVector, Transact, WriteTxn, Xml, XmlElementPrelim, XmlFragment, XmlTextPrelim};

    use crate::{
        routes::memo::tests::{become_a, create, id, origin, post, read, refusal, refused, start},
        testing::{Actor, Answer, TestServer},
    };

    fn key(byte: u8) -> String {
        BASE64_STANDARD.encode([byte; 60])
    }

    fn vault(byte: u8) -> Value {
        json!({
            "id": id(), "hint": "처음 산 책",
            "derivation": { "algorithm": "PBKDF2-SHA256", "iterations": 600_000, "salt": BASE64_STANDARD.encode([byte; 16]) },
            "wrappedKey": key(byte), "recoveryKey": key(byte + 1),
        })
    }

    async fn new_vault(server: &TestServer, path: &str, byte: u8) -> Value {
        post(server, path, vault(byte)).await["keys"][0].clone()
    }

    fn secret(key_id: &Value, revision: u32, content: &str) -> Value {
        let encryption = json!({ "keyId": key_id, "wrappedKey": key(9) });
        json!({ "encryption": encryption, "revision": revision, "content": BASE64_STANDARD.encode(content) })
    }

    /// Whatever the hub still has that shows a word.
    async fn traces(server: &TestServer, page: &str, word: &str) -> i64 {
        let word = format!("%{word}%");
        let mut count = 0;
        for statement in [
            "SELECT COUNT(*) FROM memo_block WHERE page_id = ? AND text LIKE ?",
            "SELECT COUNT(*) FROM memo_chunk WHERE page_id = ? AND content LIKE ?",
            "SELECT COUNT(*) FROM memo_search WHERE page_id = ? AND CONCAT(body, file_text) LIKE ?",
            "SELECT COUNT(*) FROM memo_document WHERE page_id = ? AND (snippet LIKE ? OR INSTR(state, '비밀') > 0)",
            "SELECT COUNT(*) FROM memo_document_update WHERE page_id = ? AND ? <> ''",
            "SELECT COUNT(*) FROM memo_version WHERE page_id = ? AND ? <> ''",
            "SELECT COUNT(*) FROM memo_link WHERE page_id = ? AND ? <> ''",
        ] {
            let found = query_scalar::<_, i64>(statement).bind(page).bind(&word);
            count += found.fetch_one(&server.database).await.unwrap();
        }
        count
    }

    async fn wait_for_snippet(server: &TestServer, page: &str, snippet: &str) -> Value {
        for _ in 0..200 {
            let page = read(server, &format!("/pages/{page}")).await;
            if page["snippet"] == snippet {
                return page;
            }
            sleep(Duration::from_millis(25)).await;
        }
        panic!("the page never shows {snippet:?}");
    }

    async fn write(server: &TestServer, page: &str, revision: Option<&'static str>, content: &str) -> Answer {
        let mut headers = axum::http::HeaderMap::from_iter([
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::ORIGIN, HeaderValue::from_static("https://memo.example.test")),
        ]);
        if let Some(revision) = revision {
            headers.insert(header::IF_MATCH, HeaderValue::from_static(revision));
        }
        let body = json!({ "content": BASE64_STANDARD.encode(content) }).to_string().into_bytes();
        let path = format!("/api/memo/pages/{page}/document");
        server.request_with(Method::PUT, Actor::User, &path, headers, body).await
    }

    fn whole_text(text: &str) -> String {
        let doc = Doc::new();
        {
            let mut transaction = doc.transact_mut();
            let body = transaction.get_or_insert_xml_fragment("body");
            let paragraph = body.push_back(&mut transaction, XmlElementPrelim::empty("paragraph"));
            paragraph.insert_attribute(&mut transaction, "id", id());
            paragraph.push_back(&mut transaction, XmlTextPrelim::new(text));
        }
        BASE64_STANDARD.encode(doc.transact().encode_state_as_update_v1(&StateVector::default()))
    }

    #[tokio::test]
    async fn forgets_what_is_locked() {
        let server = start("memo_lock").await;
        let current = new_vault(&server, "/vault", 1).await;
        become_a(&server, "admin").await;
        let page = create(&server, json!({ "title": "일기", "markdown": "비밀 이야기", "origin": origin() })).await;
        let before = wait_for_snippet(&server, &page, "비밀 이야기").await;
        assert_eq!(before["origin"], origin());
        post(&server, &format!("/pages/{page}/versions"), json!({ "name": "처음" })).await;
        assert!(traces(&server, &page, "비밀").await > 0);
        let revision = u32::try_from(before["documentRevision"].as_u64().unwrap()).unwrap();
        let path = format!("/pages/{page}/lock");
        let sealed = "sealed by the device, version one";
        let stale = refusal(&server, Method::POST, &path, secret(&current["id"], revision + 1, sealed)).await;
        assert_eq!(stale, refused(412, "MEMO_STALE_DOCUMENT"));
        let foreign = refusal(&server, Method::POST, &path, secret(&json!(id()), revision, sealed)).await;
        assert_eq!(foreign, refused(404, "MEMO_VAULT_NOT_FOUND"));

        let receipt = post(&server, &path, secret(&current["id"], revision, sealed)).await;
        assert_eq!(receipt["revision"], revision + 1);
        assert_eq!(traces(&server, &page, "비밀").await, 0);
        let locked = read(&server, &format!("/pages/{page}")).await;
        assert_eq!(
            (&locked["title"], &locked["snippet"], &locked["encryption"]["keyId"]),
            (&json!("일기"), &json!(""), &current["id"])
        );
        let document = read(&server, &format!("/pages/{page}/document")).await;
        assert_eq!(document["content"], BASE64_STANDARD.encode(sealed));
        assert_eq!(document["encryption"], locked["encryption"]);
        assert_eq!(locked["origin"], Value::Null);
        assert_eq!(read(&server, "/search?q=비밀").await["items"], json!([]));
        assert_eq!(read(&server, "/search?q=일기").await["items"][0]["id"], page);
        assert_eq!(read(&server, "/vault").await["keys"][0]["pageCount"], 1);

        // Nobody writes to it as if it were open.
        let shut = refused(409, "MEMO_PAGE_LOCKED");
        assert_eq!(
            refusal(&server, Method::PATCH, &format!("/pages/{page}"), json!({ "origin": origin() })).await,
            shut
        );
        let update = json!({ "id": id(), "schemaVersion": 2, "update": whole_text("새 글") });
        assert_eq!(
            refusal(&server, Method::POST, &format!("/pages/{page}/document/updates"), update).await,
            shut
        );
        for (method, path) in [
            (Method::GET, "blocks"),
            (Method::GET, "markdown"),
            (Method::POST, "duplicate"),
            (Method::PUT, "publication"),
            (Method::POST, "versions"),
        ] {
            assert_eq!(
                refusal(&server, method, &format!("/pages/{page}/{path}"), json!({})).await,
                shut,
                "{path}"
            );
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn writes_and_opens_what_is_locked() {
        let server = start("memo_unlock").await;
        let current = new_vault(&server, "/vault", 1).await;
        let page = create(&server, json!({ "title": "일기" })).await;
        let path = format!("/pages/{page}");
        let open = refused(409, "MEMO_PAGE_NOT_LOCKED");
        let unlock = json!({ "revision": 0, "schemaVersion": 2, "update": whole_text("다시 연 글") });
        assert_eq!(refusal(&server, Method::POST, &format!("{path}/unlock"), unlock).await, open);

        post(
            &server,
            &format!("{path}/lock"),
            secret(&current["id"], 0, "sealed by the device, version one"),
        )
        .await;
        let revision = read(&server, &format!("{path}/document")).await["revision"].as_u64().unwrap();
        assert_eq!(revision, 1);
        let second = "sealed by the device, version two";
        assert_eq!(write(&server, &page, None, second).await.status, 412);
        assert_eq!(write(&server, &page, Some("\"7\""), second).await.status, 412);
        let written = write(&server, &page, Some("\"1\""), second).await;
        assert_eq!((written.status.as_u16(), &written.body["data"]["revision"]), (200, &json!(2)));
        assert_eq!(write(&server, &page, Some("\"1\""), second).await.status, 412);
        let document = read(&server, &format!("{path}/document")).await;
        assert_eq!(document["content"], BASE64_STANDARD.encode(second));
        assert_eq!(document["encryption"]["wrappedKey"], key(9));

        let nonsense = json!({ "revision": 2, "schemaVersion": 2, "update": BASE64_STANDARD.encode("nonsense") });
        let invalid = refused(400, "MEMO_INVALID_UPDATE");
        assert_eq!(refusal(&server, Method::POST, &format!("{path}/unlock"), nonsense).await, invalid);
        let unlock = json!({ "revision": 2, "schemaVersion": 2, "update": whole_text("다시 연 글") });
        post(&server, &format!("{path}/unlock"), unlock).await;
        let opened = wait_for_snippet(&server, &page, "다시 연 글").await;
        assert_eq!(opened["encryption"], Value::Null);
        assert_eq!(read(&server, "/search?q=다시").await["items"][0]["id"], page);
        let kinds = read(&server, &format!("{path}/history")).await;
        let kinds: Vec<_> = kinds["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["kind"].clone())
            .collect();
        assert!(kinds.contains(&json!("locked")) && kinds.contains(&json!("unlocked")), "{kinds:?}");
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_keys_that_it_cannot_use() {
        let server = start("memo_vault").await;
        assert_eq!(read(&server, "/vault").await["keys"], json!([]));
        let mut weak = vault(1);
        weak["derivation"]["iterations"] = json!(1000);
        assert_eq!(refusal(&server, Method::POST, "/vault", weak).await.0, 400);
        let first = new_vault(&server, "/vault", 1).await;
        assert_eq!((&first["wrappedKey"], &first["revision"]), (&json!(key(1)), &json!(1)));
        let exists = refused(409, "MEMO_VAULT_EXISTS");
        assert_eq!(refusal(&server, Method::POST, "/vault", vault(3)).await, exists);

        let mut password = vault(5);
        password["revision"] = json!(1);
        password.as_object_mut().unwrap().remove("recoveryKey");
        let changed = refusal(&server, Method::PATCH, "/vault", password.clone()).await;
        assert_eq!(changed, refused(200, ""));
        let current = read(&server, "/vault").await["keys"][0].clone();
        assert_eq!(
            (
                &current["id"],
                &current["wrappedKey"],
                &current["recoveryKey"],
                &current["revision"]
            ),
            (&first["id"], &json!(key(5)), &json!(key(2)), &json!(2))
        );
        let late = refusal(&server, Method::PATCH, "/vault", password).await;
        assert_eq!(late, refused(409, "MEMO_CONFLICT"));

        // What is locked with the old key stays, and nothing else is locked with it.
        let page = create(&server, json!({ "title": "옛 일기" })).await;
        post(
            &server,
            &format!("/pages/{page}/lock"),
            secret(&first["id"], 0, "sealed by the device, version one"),
        )
        .await;
        let session = |created_at: &str| query(AssertSqlSafe(format!("UPDATE session SET created_at = {created_at}")));
        session("NOW(3)").execute(&server.database).await.unwrap();
        let second = new_vault(&server, "/vault/reset", 7).await;
        let keys = read(&server, "/vault").await["keys"].clone();
        assert_eq!((&keys[0]["id"], &keys[0]["isCurrent"]), (&second["id"], &json!(true)));
        assert_eq!((&keys[1]["id"], &keys[1]["pageCount"]), (&first["id"], &json!(1)));
        let other = create(&server, json!({ "title": "새 일기" })).await;
        let old = secret(&first["id"], 0, "sealed by the device, version one");
        let refusal_of_old = refusal(&server, Method::POST, &format!("/pages/{other}/lock"), old).await;
        assert_eq!(refusal_of_old, refused(404, "MEMO_VAULT_NOT_FOUND"));

        session("NOW(3) - INTERVAL 1 HOUR").execute(&server.database).await.unwrap();
        let tired = refusal(&server, Method::POST, "/vault/reset", vault(11)).await;
        assert_eq!(tired, refused(403, "MEMO_SIGN_IN_AGAIN"));
        server.stop().await;
    }

    #[tokio::test]
    async fn locks_nothing_that_others_see() {
        let server = start("memo_lock_refused").await;
        let current = new_vault(&server, "/vault", 1).await;
        let folder = create(&server, json!({ "kind": "folder", "title": "여행" })).await;
        let shown = create(&server, json!({ "title": "일정", "parentId": folder })).await;
        let tagged = create(&server, json!({ "title": "장보기", "markdown": "우유 #집" })).await;
        let revision = wait_for_snippet(&server, &tagged, "우유 #집").await["documentRevision"]
            .as_u64()
            .unwrap();
        let revision = u32::try_from(revision).unwrap();
        let answer = refusal(&server, Method::PUT, &format!("/pages/{folder}/publication"), json!({})).await;
        assert_eq!(answer.0, 200);
        let sealed = "sealed by the device, version one";
        let no = refused(409, "MEMO_CANNOT_LOCK");
        for (page, revision) in [(&shown, 0), (&tagged, revision)] {
            let body = secret(&current["id"], revision, sealed);
            assert_eq!(refusal(&server, Method::POST, &format!("/pages/{page}/lock"), body).await, no);
        }
        let body = secret(&current["id"], 0, sealed);
        let folder_has_no_text = refusal(&server, Method::POST, &format!("/pages/{folder}/lock"), body).await;
        assert_eq!(folder_has_no_text, refused(409, "MEMO_PAGE_HAS_NO_TEXT"));
        server.stop().await;
    }
}
