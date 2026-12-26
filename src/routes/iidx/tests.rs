//! What holds for every address of the community: who may use it, and how it answers when the database does not.

use serde_json::json;

use crate::iidx::testing::{ADMIN, FREE, IidxServer, OWNER, Request};

const POST: &str = "0c000000-0000-4000-8000-000000000001";
const COMMENT: &str = "0d000000-0000-4000-8000-000000000001";

/// Every request that changes something, each of which would succeed for the owner of the account.
fn writes() -> Vec<Request> {
    let content = json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "본문" }] }] });
    vec![
        Request::patch("/profiles/me")
            .json(json!({ "name": "새 이름", "handle": "owner", "bio": "", "isPublic": true, "avatarKey": null })),
        Request::put("/profiles/free/follow"),
        Request::delete("/profiles/free/follow"),
        Request::put("/blocks/free"),
        Request::delete("/blocks/free"),
        Request::patch("/preferences/display").json(json!({ "versionDisplay": "title", "logoOpacity": 1 })),
        Request::post("/uploads").form(&[("file", Some("a.png"), b"\x89PNG\r\n\x1a\n"), ("purpose", None, b"board")]),
        Request::post("/board/posts").json(json!({ "kind": "general", "title": "제목", "content": content })),
        Request::patch(&format!("/board/posts/{POST}")).json(json!({ "title": "제목", "content": content })),
        Request::post(&format!("/board/posts/{POST}/comments")).json(json!({ "content": "댓글" })),
        Request::delete(&format!("/board/comments/{COMMENT}")),
        Request::delete(&format!("/board/posts/{POST}")),
    ]
}

fn personal_reads() -> [Request; 4] {
    ["/profiles/me", "/blocks", "/preferences/display", "/board/mine"].map(Request::get)
}

async fn start(name: &str) -> IidxServer {
    let server = IidxServer::start(name).await;
    server
        .run(
            "UPDATE iidx_profile SET is_public = TRUE;
             INSERT INTO iidx_post (id, author_id, kind, title, content, comment_count, created_at, updated_at) VALUES
                 ('0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000001', 'general', '글', '{}', 1, '2026-01-01', '2026-01-01');
             INSERT INTO iidx_comment (id, post_id, author_id, content, created_at) VALUES
                 ('0d000000-0000-4000-8000-000000000001', '0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000001', '댓글', '2026-01-01')",
        )
        .await;
    server
}

/// Everything that the requests could have changed.
async fn state(server: &IidxServer) -> (String, i64) {
    let rows = sqlx::query!(
        r#"SELECT CONCAT_WS(' ',
                (SELECT GROUP_CONCAT(name ORDER BY id) FROM iidx_account), (SELECT GROUP_CONCAT(title) FROM iidx_post),
                (SELECT GROUP_CONCAT(content) FROM iidx_comment)) AS "texts!",
            (SELECT COUNT(*) FROM iidx_follow) + (SELECT COUNT(*) FROM iidx_block) + (SELECT COUNT(*) FROM iidx_display_preference)
                + (SELECT COUNT(*) FROM iidx_file) AS "rows!""#
    );
    let state = rows.fetch_one(server.database()).await.unwrap();
    (state.texts, state.rows)
}

#[tokio::test]
async fn only_the_page_of_an_account_changes_something() {
    let server = start("iidx_community_guards").await;
    let page = server.sign_in(OWNER).await;
    let before = state(&server).await;
    for request in writes() {
        for (request, expected) in [
            (request.clone().session(&page), (403, "ORIGIN_NOT_ALLOWED")),
            (
                request.clone().session(&page).header("origin", "https://evil.example.test"),
                (403, "ORIGIN_NOT_ALLOWED"),
            ),
            (request.clone().on_page(), (401, "AUTH_REQUIRED")),
            (request.clone().on_page().session("unknown"), (401, "AUTH_REQUIRED")),
            // Somebody who has not chosen an account yet.
            (request.clone().on_page().session("hub-other"), (401, "AUTH_REQUIRED")),
            (
                request.clone().on_page().header(
                    "cookie",
                    &format!("__Host-rbms.session={page}; __Secure-better-auth.session_token=hub-session-owner; better-auth.session_token=hub-session-owner"),
                ),
                (401, "AUTH_REQUIRED"),
            ),
            (
                request.clone().on_page().session(&page).header("x-viewer-id", ADMIN),
                (409, "VIEWER_CHANGED"),
            ),
            (request.clone().on_page().session("hub-looking"), (403, "IMPERSONATING")),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), expected, "{request:?}");
            assert_eq!(answer.headers["cache-control"], "private, no-store");
        }
    }
    assert_eq!(state(&server).await, before);
    for request in personal_reads() {
        for request in [
            request.clone(),
            request.clone().session("hub-other"),
            request.clone().header("cookie", &format!("__Host-rbms.session={page}")),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (401, "AUTH_REQUIRED"), "{request:?}");
        }
        assert_eq!(server.send(&request.session("hub-looking")).await.status, 200);
    }
    // The same requests work for the owner, apart from the one that needs a storage.
    for request in writes() {
        let answer = server
            .send(&request.clone().on_page().session(&page).header("x-viewer-id", OWNER))
            .await;
        let expected = if format!("{request:?}").contains("/uploads") { 503 } else { 200 };
        assert_eq!(answer.status, expected, "{request:?} {}", answer.body);
    }
    server.stop().await;
}

#[tokio::test]
async fn bodies_are_refused_in_the_words_of_their_part() {
    let server = start("iidx_community_bodies").await;
    let page = server.sign_in(OWNER).await;
    let post = format!("/board/posts/{POST}");
    let comments = format!("{post}/comments");
    for (request, invalid, max_bytes) in [
        (Request::patch("/profiles/me"), "INVALID_INPUT", 4096),
        (Request::patch("/preferences/display"), "INVALID_INPUT", 4096),
        (Request::post("/board/posts"), "VALIDATION_ERROR", 204 * 1024),
        (Request::patch(&post), "VALIDATION_ERROR", 204 * 1024),
        (Request::post(&comments), "VALIDATION_ERROR", 4096),
    ] {
        let request = request.on_page().session(&page);
        let largest = json!({ "more": "a".repeat(max_bytes - r#"{"more":""}"#.len()) }).to_string();
        for (body, content_type, expected) in [
            ("{}", "text/plain", (415, "UNSUPPORTED_MEDIA_TYPE")),
            ("", "application/json", (400, "MALFORMED_JSON")),
            ("{", "application/json", (400, "MALFORMED_JSON")),
            ("{}", "application/json", (400, invalid)),
            ("[]", "application/json", (400, invalid)),
            ("null", "application/json", (400, invalid)),
            (&largest, "application/json", (400, invalid)),
            (&format!("{largest} "), "application/json", (413, "PAYLOAD_TOO_LARGE")),
        ] {
            let answer = server.send(&request.clone().text(body).header("content-type", content_type)).await;
            assert_eq!((answer.status, answer.code()), expected, "{body:.40} {content_type}");
        }
    }
    server.stop().await;
}

#[tokio::test]
async fn every_part_has_a_code_for_a_failed_server() {
    let server = start("iidx_community_failures").await;
    let page = server.sign_in(FREE).await;
    server
        .run("RENAME TABLE iidx_profile TO iidx_hidden_profile, iidx_display_preference TO iidx_hidden_preference, iidx_block TO iidx_hidden_block")
        .await;
    for (path, expected) in [
        ("/profiles/me", (503, "PROFILE_UNAVAILABLE")),
        ("/profiles/owner", (503, "PROFILE_UNAVAILABLE")),
        ("/profiles/owner/records", (503, "PROFILE_UNAVAILABLE")),
        ("/users", (503, "USERS_UNAVAILABLE")),
        ("/preferences/display", (503, "PREFERENCES_UNAVAILABLE")),
        ("/blocks", (500, "INTERNAL_ERROR")),
        ("/board/posts", (500, "INTERNAL_ERROR")),
        ("/board/mine", (500, "INTERNAL_ERROR")),
        ("/sitemap", (500, "INTERNAL_ERROR")),
    ] {
        let answer = server.send(&Request::get(path).session(&page)).await;
        assert_eq!((answer.status, answer.code()), expected, "{path}");
        assert!(!answer.body.to_string().contains("iidx_"), "{path}");
    }
    server.stop().await;
}
