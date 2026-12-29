//! What people say about pages.

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{delete, get, patch, post, put},
};
use uuid::Uuid;

use super::limit;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{CommentText, Memo, NewComment, NewThread, Thread, ThreadChange, ThreadList, ThreadQuery},
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let changing = Router::new()
        .route("/pages/{id}/threads", post(start_thread))
        .route("/threads/{id}", patch(settle_thread))
        .route("/threads/{id}/comments", post(reply))
        .route("/comments/{id}", patch(change_comment))
        .route("/comments/{id}/reactions/{emoji}", put(react).delete(take_back))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/pages/{id}/threads", get(threads))
        .route("/threads/{id}", get(thread).delete(delete_thread))
        .route("/comments/{id}", delete(delete_comment))
        .merge(changing)
}

async fn threads(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidQuery(query): ValidQuery<ThreadQuery>,
) -> Result<Success<ThreadList>> {
    memo.threads(&user.id, page_id, &query).await.map(Success)
}

async fn thread(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Thread>> {
    memo.thread(&user.id, id).await.map(Success)
}

async fn start_thread(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewThread>,
) -> Result<(StatusCode, Success<Thread>)> {
    let thread = memo.start_thread(&user, page_id, new).await?;
    Ok((StatusCode::CREATED, Success(thread)))
}

async fn settle_thread(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(change): ValidJson<ThreadChange>,
) -> Result<Success<Thread>> {
    memo.settle_thread(&user, id, change).await.map(Success)
}

async fn delete_thread(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.delete_thread(&user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reply(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(new): ValidJson<NewComment>,
) -> Result<(StatusCode, Success<Thread>)> {
    let thread = memo.reply(&user, id, new).await?;
    Ok((StatusCode::CREATED, Success(thread)))
}

async fn change_comment(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(text): ValidJson<CommentText>,
) -> Result<Success<Thread>> {
    memo.change_comment(&user, id, text).await.map(Success)
}

async fn delete_comment(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.delete_comment(&user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn react(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id((id, emoji)): Id<(Uuid, String)>) -> Result<Success<Thread>> {
    memo.react(&user, id, &emoji, true).await.map(Success)
}

async fn take_back(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((id, emoji)): Id<(Uuid, String)>,
) -> Result<Success<Thread>> {
    memo.react(&user, id, &emoji, false).await.map(Success)
}

#[cfg(test)]
mod tests {
    use axum::http::Method;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::{
            databases::tests::{add, create_database},
            sharing::tests::{GUEST, guest, let_in, see},
            tests::{create, id, post, read, refusal, refused, send, start},
        },
        testing::{Actor, TestServer},
    };

    const OWNER: &str = "compare-user-normal";

    async fn as_owner(server: &TestServer, method: Method, path: &str, body: Value) -> Value {
        let answer = send(server, method, Actor::User, path, &body).await;
        assert!(answer.status.is_success(), "{path}: {}", answer.body);
        answer.body.get("data").cloned().unwrap_or_default()
    }

    /// What somebody has heard of, the latest first.
    fn kinds(notifications: &Value) -> Vec<&str> {
        let items = notifications["items"].as_array().unwrap().iter();
        items.map(|item| item["kind"].as_str().unwrap()).collect()
    }

    fn texts(thread: &Value) -> Vec<&str> {
        let comments = thread["comments"].as_array().unwrap().iter();
        comments.map(|comment| comment["text"].as_str().unwrap()).collect()
    }

    #[tokio::test]
    async fn lets_people_talk_about_a_page() {
        let server = start("memo_comment").await;
        let trip = create(&server, json!({ "title": "오사카", "markdown": "우유" })).await;
        let block = read(&server, &format!("/pages/{trip}/blocks")).await[0]["id"].clone();
        let_in(&server, &trip, "commenter").await;
        let threads = format!("/pages/{trip}/threads");

        let name = id();
        let new = json!({ "id": name, "blockId": block, "anchor": { "quote": "우유" }, "comment": { "text": "두 팩 살까요?" } });
        let (status, thread) = guest(&server, Method::POST, &threads, new.clone()).await;
        assert_eq!((status, &thread["author"]["id"]), (201, &json!(GUEST)));
        assert_eq!((&thread["anchor"]["quote"], &thread["blockId"]), (&json!("우유"), &block));
        assert_eq!(
            guest(&server, Method::POST, &threads, new).await.1["comments"],
            thread["comments"],
            "only once"
        );
        let heard = read(&server, "/notifications").await;
        assert_eq!(kinds(&heard)[0], "comment");
        let first = &heard["items"][0];
        assert_eq!(
            [
                &first["actor"]["id"],
                &first["data"]["threadId"],
                &first["data"]["text"],
                &first["pageTitle"]
            ],
            [&json!(GUEST), &json!(name), &json!("두 팩 살까요?"), &json!("오사카")]
        );

        let answer = post(&server, &format!("/threads/{name}/comments"), json!({ "text": "네" })).await;
        assert_eq!(texts(&answer), ["두 팩 살까요?", "네"]);
        assert_eq!(kinds(&see(&server, "/notifications").await)[0], "reply");
        let comment = answer["comments"][1]["id"].as_str().unwrap().to_owned();
        let first = answer["comments"][0]["id"].as_str().unwrap().to_owned();
        let not_allowed = (403, json!("MEMO_NOT_ALLOWED"));
        let path = format!("/comments/{comment}");
        assert_eq!(guest(&server, Method::PATCH, &path, json!({ "text": "아니요" })).await, not_allowed);
        assert_eq!(guest(&server, Method::DELETE, &path, json!({})).await, not_allowed);
        let called = json!({ "text": format!("네, [@관리자](/app/u/{GUEST}) 부탁해요") });
        let changed = as_owner(&server, Method::PATCH, &path, called).await;
        assert!(changed["comments"][1]["editedAt"].is_string());
        assert_eq!(kinds(&see(&server, "/notifications").await)[0], "mention");

        let sign = format!("{path}/reactions/%F0%9F%91%8D");
        let (status, thread) = guest(&server, Method::PUT, &sign, json!({})).await;
        assert_eq!(status, 200);
        assert_eq!(thread["comments"][1]["reactions"][0]["emoji"], "\u{1F44D}");
        assert_eq!(thread["comments"][1]["reactions"][0]["people"][0]["id"], GUEST);
        assert_eq!(kinds(&read(&server, "/notifications").await)[0], "reaction");
        let (_, thread) = guest(&server, Method::DELETE, &sign, json!({})).await;
        assert_eq!(thread["comments"][1]["reactions"], json!([]));

        let settled = guest(&server, Method::PATCH, &format!("/threads/{name}"), json!({ "isResolved": true }))
            .await
            .1;
        assert_eq!(settled["resolvedBy"]["id"], GUEST);
        assert_eq!(read(&server, &threads).await["items"], json!([]));
        assert_eq!(read(&server, &format!("{threads}?state=resolved")).await["items"][0]["id"], name);

        // What was said is gone with the comment, also where somebody has heard of it.
        for id in [&comment, &first] {
            as_owner(&server, Method::DELETE, &format!("/comments/{id}"), json!({})).await;
        }
        assert_eq!(read(&server, &format!("{threads}?state=all")).await["items"], json!([]));
        assert!(!see(&server, "/notifications").await.to_string().contains("부탁해요"));
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_only_who_wants_to_hear() {
        let server = start("memo_comment_notify").await;
        let trip = create(&server, json!({ "title": "오사카" })).await;
        let_in(&server, &trip, "viewer").await;
        let threads = format!("/pages/{trip}/threads");
        let refused_to_guest = guest(&server, Method::POST, &threads, json!({ "comment": { "text": "안녕" } })).await;
        assert_eq!(refused_to_guest, (403, json!("MEMO_NOT_ALLOWED")));
        let count = async || see(&server, "/notifications").await["items"].as_array().unwrap().len();

        let before = count().await;
        post(&server, &threads, json!({ "comment": { "text": "혼잣말" } })).await;
        assert_eq!(count().await, before, "they have nothing to do with it");
        let state = format!("/pages/{trip}/state");
        let page = guest(&server, Method::PUT, &state, json!({ "notify": "all" })).await.1;
        assert_eq!(page["notify"], "all");
        assert_eq!(read(&server, &format!("/pages/{trip}")).await["notify"], Value::Null);
        post(&server, &threads, json!({ "comment": { "text": "둘째" } })).await;
        assert_eq!(count().await, before + 1);
        guest(&server, Method::PATCH, "/settings", json!({ "mutesMentions": true })).await;
        guest(&server, Method::PUT, &state, json!({ "notify": null })).await;
        post(&server, &threads, json!({ "comment": { "text": "[@모두](/app/u/all) 봐요" } })).await;
        assert_eq!(count().await, before + 1, "nobody can call them");
        guest(&server, Method::PATCH, "/settings", json!({ "mutesMentions": false })).await;
        post(&server, &threads, json!({ "comment": { "text": "[@모두](/app/u/all) 봐요" } })).await;
        assert_eq!(count().await, before + 2);

        // Whoever has to leave does not learn what the page is called later.
        as_owner(&server, Method::DELETE, &format!("/pages/{trip}/access/{GUEST}"), json!({})).await;
        assert_eq!(see(&server, "/notifications").await["items"][0]["pageTitle"], Value::Null);
        let last = read(&server, &threads).await["items"][0]["id"].clone();
        let path = format!("/threads/{}", last.as_str().unwrap());
        assert_eq!(
            guest(&server, Method::GET, &path, json!({})).await,
            (404, json!("MEMO_COMMENT_NOT_FOUND"))
        );
        let folder = create(&server, json!({ "kind": "folder", "title": "여행" })).await;
        let new = json!({ "comment": { "text": "안녕" } });
        assert_eq!(
            refusal(&server, Method::POST, &format!("/pages/{folder}/threads"), new).await,
            refused(409, "MEMO_PAGE_HAS_NO_TEXT")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn carries_out_what_others_suggest() {
        let server = start("memo_suggestion").await;
        let trip = create(&server, json!({ "title": "장보기", "markdown": "우유 한 팩\n\n빵" })).await;
        let blocks = read(&server, &format!("/pages/{trip}/blocks")).await;
        let (milk, bread) = (&blocks[0]["id"], &blocks[1]["id"]);
        let_in(&server, &trip, "commenter").await;
        let threads = format!("/pages/{trip}/threads");
        let suggest = async |body: Value| {
            let (status, thread) = guest(&server, Method::POST, &threads, body).await;
            assert_eq!(status, 201, "{thread}");
            format!("/threads/{}", thread["id"].as_str().unwrap())
        };
        let edit = suggest(json!({ "blockId": milk, "suggestion": { "type": "edit", "text": "우유 두 팩" } })).await;
        assert_eq!(kinds(&read(&server, "/notifications").await)[0], "suggestion");
        let add = suggest(json!({ "suggestion": { "type": "insert", "markdown": "달걀", "position": { "after": bread } } })).await;
        let drop = suggest(json!({ "blockId": bread, "suggestion": { "type": "delete" }, "comment": { "text": "집에 있어요" } })).await;
        let stale = suggest(json!({ "blockId": milk, "suggestion": { "type": "edit", "text": "두유" } })).await;
        let accept = json!({ "outcome": "accepted" });
        assert_eq!(
            guest(&server, Method::PATCH, &edit, accept.clone()).await,
            (403, json!("MEMO_NOT_ALLOWED"))
        );
        let missing = json!({ "blockId": "none", "suggestion": { "type": "delete" } });
        assert_eq!(
            guest(&server, Method::POST, &threads, missing).await,
            (404, json!("MEMO_BLOCK_NOT_FOUND"))
        );

        for thread in [&edit, &add, &drop] {
            let settled = as_owner(&server, Method::PATCH, thread, accept.clone()).await;
            assert_eq!(
                (&settled["outcome"], &settled["resolvedBy"]["id"]),
                (&json!("accepted"), &json!(OWNER))
            );
        }
        let text = read(&server, &format!("/pages/{trip}/markdown")).await;
        assert_eq!(text["markdown"], "우유 두 팩\n\n달걀\n");
        as_owner(&server, Method::PATCH, &edit, accept.clone()).await;
        assert_eq!(read(&server, &format!("/pages/{trip}/markdown")).await, text, "only once");
        assert_eq!(see(&server, "/notifications").await["items"][0]["data"]["outcome"], "accepted");
        assert_eq!(
            refusal(&server, Method::PATCH, &stale, accept).await,
            refused(409, "MEMO_SUGGESTION_STALE")
        );
        let rejected = guest(&server, Method::PATCH, &stale, json!({ "outcome": "rejected" })).await;
        assert_eq!((rejected.0, &rejected.1["outcome"]), (200, &json!("rejected")), "it was their own");
        server.stop().await;
    }
    #[tokio::test]
    async fn calls_people_in_a_text() {
        let server = start("memo_mention").await;
        let trip = create(&server, json!({ "title": "오사카" })).await;
        let_in(&server, &trip, "viewer").await;
        let mentions = async || {
            server.state.memo.resume().await.unwrap();
            let heard = see(&server, "/notifications").await;
            let items = heard["items"].as_array().unwrap().iter();
            items.filter(|item| item["kind"] == "mention").cloned().collect::<Vec<_>>()
        };
        let blocks = format!("/pages/{trip}/blocks");
        let text = format!("[@관리자](/app/u/{GUEST}) 숙소 봐 주세요, [@나](/app/u/{OWNER})");
        let written = as_owner(&server, Method::POST, &blocks, json!({ "markdown": text })).await;
        let called = mentions().await;
        assert_eq!(called.len(), 1);
        assert_eq!(
            [&called[0]["data"]["blockId"], &called[0]["actor"]["id"], &called[0]["data"]["text"]],
            [&written["blockIds"][0], &json!(OWNER), &json!("@관리자 숙소 봐 주세요, @나")]
        );
        assert_eq!(
            read(&server, &format!("/pages/{trip}/markdown")).await["markdown"],
            format!("{text}\n")
        );
        as_owner(&server, Method::POST, &blocks, json!({ "markdown": "다른 글" })).await;
        assert_eq!(mentions().await.len(), 1, "they know of it");
        as_owner(&server, Method::POST, &blocks, json!({ "markdown": "[@모두](/app/u/all) 모여요" })).await;
        assert_eq!(mentions().await.len(), 2);
        assert_eq!(
            kinds(&read(&server, "/notifications").await),
            Vec::<&str>::new(),
            "nobody calls themselves"
        );

        // Visitors see the name, and not whose it is.
        let site = as_owner(
            &server,
            Method::PUT,
            &format!("/pages/{trip}/publication"),
            json!({ "audience": "anyone" }),
        )
        .await;
        let page = read(&server, &format!("/public/{}", site["slug"].as_str().unwrap()))
            .await
            .to_string();
        assert!(page.contains("@관리자") && !page.contains(GUEST), "{page}");
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_whom_a_row_is_given_to() {
        let server = start("memo_assigned").await;
        let (database, source) = create_database(&server, "할 일").await;
        let who = add(&server, &source, json!({ "name": "담당", "type": "person" })).await;
        let who = who["id"].as_str().unwrap();
        let row = create(&server, json!({ "title": "청소", "sourceId": source })).await;
        let given = |ids: Value| json!({ "values": { who: { "person": ids } } });
        let path = format!("/pages/{row}/values");
        assert_eq!(
            refusal(&server, Method::PATCH, &path, given(json!([GUEST]))).await,
            refused(400, "MEMO_VALUE_INVALID"),
            "they cannot see it"
        );
        let_in(&server, &database, "content_editor").await;
        as_owner(&server, Method::PATCH, &path, given(json!([GUEST]))).await;
        let heard = see(&server, "/notifications").await;
        assert_eq!(kinds(&heard)[0], "assigned");
        assert_eq!(
            (&heard["items"][0]["pageTitle"], &heard["items"][0]["data"]["text"]),
            (&json!("청소"), &json!("담당"))
        );
        as_owner(&server, Method::PATCH, &path, given(json!([GUEST, OWNER]))).await;
        assert_eq!(
            see(&server, "/notifications").await["items"],
            heard["items"],
            "it was theirs already"
        );
        let new = json!({ "title": "빨래", "sourceId": source, "values": { who: { "person": [OWNER] } } });
        assert_eq!(guest(&server, Method::POST, "/pages", new).await.0, 201);
        assert_eq!(kinds(&read(&server, "/notifications").await)[0], "assigned");
        server.stop().await;
    }
}
