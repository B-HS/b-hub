//! What questions about memos are answered with: who makes the vectors, the work of those who do, and the parts that fit a question.

use axum::extract::State;

use crate::{
    access::{action, resource},
    error::Result,
    extract::{CurrentUser, Permitted, ValidJson, ValidQuery},
    memo::{
        IndexChoice, IndexModels, IndexReceipt, IndexResults, IndexSettings, Memo, ModelChoice, PassageQuery, Passages, PendingChunks,
        PendingQuery, Work, WorkRequest,
    },
    response::Success,
};

pub async fn settings(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<IndexSettings>> {
    memo.index_settings(&user.id).await.map(Success)
}

pub async fn choose(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(choice): ValidJson<IndexChoice>,
) -> Result<Success<IndexSettings>> {
    memo.choose_indexer(&user.id, &choice).await.map(Success)
}

pub async fn models(_: Permitted<resource::Memo, action::Write>, State(memo): State<Memo>) -> Result<Success<IndexModels>> {
    memo.index_models().await.map(Success)
}

pub async fn choose_model(
    _: Permitted<resource::Memo, action::Write>,
    State(memo): State<Memo>,
    ValidJson(choice): ValidJson<ModelChoice>,
) -> Result<Success<IndexModels>> {
    memo.choose_index_model(&choice).await.map(Success)
}

pub async fn work(
    _: Permitted<resource::Memo, action::Index>,
    State(memo): State<Memo>,
    ValidJson(request): ValidJson<WorkRequest>,
) -> Result<Success<Work>> {
    memo.index_work(&request).await.map(Success)
}

pub async fn store(
    _: Permitted<resource::Memo, action::Index>,
    State(memo): State<Memo>,
    ValidJson(results): ValidJson<IndexResults>,
) -> Result<Success<IndexReceipt>> {
    memo.store_index(results).await.map(Success)
}

pub async fn pending(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(query): ValidQuery<PendingQuery>,
) -> Result<Success<PendingChunks>> {
    memo.pending_chunks(&user.id, &query).await.map(Success)
}

pub async fn store_own(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(results): ValidJson<IndexResults>,
) -> Result<Success<IndexReceipt>> {
    memo.store_own_index(&user.id, results).await.map(Success)
}

pub async fn passages(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(query): ValidJson<PassageQuery>,
) -> Result<Success<Passages>> {
    memo.passages(&user.id, query).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::{HeaderMap, HeaderValue, Method, header};
    use base64::{Engine, prelude::BASE64_STANDARD};
    use serde_json::{Value, json};
    use tokio::time::sleep;

    use crate::{
        routes::memo::tests::{create, post, read, refusal, refused, send, start},
        testing::{Actor, Answer, TestServer},
    };

    const MODEL: &str = "nlpai-lab/KURE-v1";

    /// A vector that points along one of the dimensions.
    fn vector(dimension: usize) -> String {
        let mut bytes = [0; 1024];
        bytes[dimension] = 127;
        BASE64_STANDARD.encode(bytes)
    }

    /// Sends what the console and the index server send. Sites of visitors may not, whoever is signed in there.
    async fn manage(server: &TestServer, method: Method, actor: Actor, path: &str, body: &Value) -> Answer {
        let headers = HeaderMap::from_iter([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))]);
        let path = format!("/api/memo{path}");
        server
            .request_with(method, actor, &path, headers, body.to_string().into_bytes())
            .await
    }

    async fn ask_for_work(server: &TestServer, model: &str, wait: u64) -> Value {
        let body = json!({ "model": model, "waitSeconds": wait });
        let answer = manage(server, Method::POST, Actor::Admin, "/rag/work", &body).await;
        assert!(answer.status.is_success(), "{}", answer.body);
        answer.body["data"].clone()
    }

    async fn store(server: &TestServer, results: Value) -> Value {
        let answer = manage(server, Method::PUT, Actor::Admin, "/rag/results", &results).await;
        assert!(answer.status.is_success(), "{}", answer.body);
        answer.body["data"].clone()
    }

    async fn choose(server: &TestServer, indexer: Value) -> Value {
        let answer = send(server, Method::PUT, Actor::User, "/rag/settings", &json!({ "indexer": indexer })).await;
        assert!(answer.status.is_success(), "{}", answer.body);
        answer.body["data"].clone()
    }

    async fn write(server: &TestServer, title: &str, text: &str) -> String {
        create(server, json!({ "title": title, "markdown": text })).await
    }

    /// Waits until the hub has read so many pages.
    async fn wait_for(server: &TestServer, page_count: usize) {
        for _ in 0..100 {
            if read(server, "/rag/settings").await["pageCount"] == page_count {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("the hub has not read the pages");
    }

    fn found(passages: &Value) -> Vec<&str> {
        let items = passages["items"].as_array().unwrap();
        items.iter().map(|item| item["pageTitle"].as_str().unwrap()).collect()
    }

    #[tokio::test]
    async fn answers_from_the_words_alone_until_somebody_agrees() {
        let server = start("memo_index_words").await;
        write(&server, "회의록", "# 배포\n\nDB 를 먼저 옮기고 서버를 켠다.").await;
        let other = write(&server, "요리", "양파를 볶는다.").await;
        wait_for(&server, 2).await;
        let answer = post(&server, "/passages", json!({ "query": "배포할 때 먼저 옮기는 것" })).await;
        assert_eq!(answer["usedVectors"], false);
        assert_eq!(found(&answer)[0], "회의록");
        assert!(answer["items"][0]["content"].as_str().unwrap().contains("DB 를 먼저"));
        let answer = post(&server, "/passages", json!({ "query": "요리" })).await;
        assert_eq!(found(&answer), ["요리"]);
        let scope = json!({ "query": "배포", "scope": { "pageIds": [other] } });
        assert_eq!(found(&post(&server, "/passages", scope).await), [""; 0]);

        let settings = read(&server, "/rag/settings").await;
        assert_eq!(settings["indexer"], Value::Null);
        assert_eq!(settings["model"], MODEL);
        assert_eq!(settings["pageCount"], 2);
        let work = ask_for_work(&server, MODEL, 0).await;
        assert_eq!(work, json!({ "questions": [], "chunks": [] }), "nobody has agreed");
        assert_eq!(
            refusal(&server, Method::GET, "/embeddings/pending", json!({})).await,
            refused(409, "MEMO_INDEXED_ELSEWHERE")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_what_an_index_server_makes() {
        let server = start("memo_index_server").await;
        let page = write(&server, "회의록", "DB 를 먼저 옮긴다.").await;
        write(&server, "요리", "양파를 볶는다.").await;
        wait_for(&server, 2).await;
        choose(&server, json!("server")).await;

        let answer = manage(&server, Method::POST, Actor::User, "/rag/work", &json!({ "model": MODEL })).await;
        assert_eq!(answer.status, 403);
        let answer = send(&server, Method::POST, Actor::Admin, "/rag/work", &json!({ "model": MODEL })).await;
        assert_eq!(answer.status, 403, "the site of the memos does not manage them");
        let answer = manage(&server, Method::POST, Actor::Admin, "/rag/work", &json!({ "model": "another" })).await;
        assert_eq!(answer.body["error"]["code"], "MEMO_OTHER_MODEL");

        let work = ask_for_work(&server, MODEL, 0).await;
        let chunks = work["chunks"].as_array().unwrap();
        assert_eq!(chunks.len(), 2);
        assert_eq!(ask_for_work(&server, MODEL, 0).await["chunks"], json!([]), "somebody works on them");
        let made = |chunk: &Value| {
            let dimension = usize::from(chunk["text"].as_str().unwrap().starts_with("요리"));
            json!({ "id": chunk["id"], "contentHash": chunk["contentHash"], "vector": vector(dimension) })
        };
        let made: Vec<_> = chunks.iter().map(made).collect();
        let receipt = store(&server, json!({ "model": MODEL, "chunks": made })).await;
        assert_eq!(receipt, json!({ "stored": 2, "stale": 0 }));
        assert_eq!(read(&server, "/rag/settings").await["indexedPageCount"], 2);

        // The question goes to the server that waits, and its answer comes back.
        let question = json!({ "query": "zzz" });
        let (answer, ()) = tokio::join!(post(&server, "/passages", question), async {
            let work = ask_for_work(&server, MODEL, 5).await;
            assert_eq!(work["questions"][0]["text"], "zzz");
            let id = &work["questions"][0]["id"];
            store(&server, json!({ "model": MODEL, "questions": [{ "id": id, "vector": vector(1) }] })).await;
        });
        assert_eq!(answer["usedVectors"], true);
        assert_eq!(found(&answer), ["요리", "회의록"]);

        // Another title makes another text.
        let renamed = send(
            &server,
            Method::PATCH,
            Actor::User,
            &format!("/pages/{page}"),
            &json!({ "title": "주간 회의" }),
        )
        .await;
        assert!(renamed.status.is_success());
        let receipt = store(&server, json!({ "model": MODEL, "chunks": [made[0].clone(), made[1].clone()] })).await;
        assert_eq!(receipt, json!({ "stored": 1, "stale": 1 }));
        let work = ask_for_work(&server, MODEL, 0).await;
        assert_eq!(work["chunks"].as_array().unwrap().len(), 1);
        assert!(work["chunks"][0]["text"].as_str().unwrap().starts_with("주간 회의\n"));

        let settings = choose(&server, Value::Null).await;
        assert_eq!(settings["indexedPageCount"], 0);
        assert_eq!(ask_for_work(&server, MODEL, 0).await["chunks"], json!([]));
        server.stop().await;
    }

    #[tokio::test]
    async fn lets_a_computer_of_the_user_do_it() {
        let server = start("memo_index_device").await;
        write(&server, "회의록", "DB 를 먼저 옮긴다.").await;
        wait_for(&server, 1).await;
        choose(&server, json!("device")).await;
        assert_eq!(
            ask_for_work(&server, MODEL, 0).await["chunks"],
            json!([]),
            "servers get nothing of it"
        );
        let pending = read(&server, "/embeddings/pending?limit=5").await;
        assert_eq!(pending["model"], MODEL);
        let chunk = &pending["chunks"][0];
        let results =
            json!({ "model": MODEL, "chunks": [{ "id": chunk["id"], "contentHash": chunk["contentHash"], "vector": vector(3) }] });
        let answer = send(&server, Method::PUT, Actor::User, "/embeddings", &results).await;
        assert_eq!(answer.body["data"], json!({ "stored": 1, "stale": 0 }));
        assert_eq!(
            store(&server, results).await,
            json!({ "stored": 0, "stale": 1 }),
            "servers write nothing there"
        );
        let answer = post(&server, "/passages", json!({ "query": "zzz", "vector": vector(3) })).await;
        assert_eq!(answer["usedVectors"], true);
        assert_eq!(found(&answer), ["회의록"]);
        server.stop().await;
    }

    #[tokio::test]
    async fn changes_the_model_when_the_new_one_is_ready() {
        let server = start("memo_index_model").await;
        write(&server, "회의록", "DB 를 먼저 옮긴다.").await;
        wait_for(&server, 1).await;
        choose(&server, json!("server")).await;
        let answer = manage(&server, Method::PUT, Actor::Admin, "/rag/model", &json!({ "model": "new" })).await;
        assert_eq!(answer.body["data"]["current"], MODEL);
        assert_eq!(answer.body["data"]["next"], "new");
        let work = ask_for_work(&server, "new", 0).await;
        assert_eq!(
            read(&server, "/rag/settings").await["model"],
            MODEL,
            "the old one answers until then"
        );
        let chunk = &work["chunks"][0];
        let failed = json!([{ "id": chunk["id"], "contentHash": chunk["contentHash"] }]);
        store(&server, json!({ "model": "new", "failed": failed })).await;
        assert_eq!(ask_for_work(&server, "new", 0).await["chunks"], json!([]));
        assert_eq!(read(&server, "/rag/settings").await["model"], "new");
        let answer = manage(&server, Method::POST, Actor::Admin, "/rag/work", &json!({ "model": MODEL })).await;
        assert_eq!(answer.body["error"]["code"], "MEMO_OTHER_MODEL");
        server.stop().await;
    }
}
