use std::{sync::Arc, time::Duration};

use axum::http::{
    HeaderMap, HeaderValue, Method,
    header::{COOKIE, ORIGIN},
};
use futures_util::future::join_all;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, raw_sql};
use tokio::{
    join,
    time::{sleep, timeout},
};

use super::super::tests::agree;
use crate::{
    AppState, Config,
    testing::{TestServer, config},
    trip::{JobOutcome, StandIn, Trip, TripConfig},
};

const SITE: &str = "https://trip.gumyo.net";
const UNKNOWN: &str = "3f1a2b6c-4d5e-4f70-8a9b-0c1d2e3f4a5b";
/// The key with which trip has encrypted those of users itself before, and one that it has encrypted.
const ENCRYPTION_KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const SEALED: (&str, &str, &str) = ("5qbqroL1eKbtdnHGOwTRKMNFSQ==", "5EFrxEO48tsKbQ/e", "OrrFL/ykvAf5DG9bWDZpzw==");
const SECRET: &str = "sk-compare-key-1234";
const PEOPLE: &str = "
    INSERT INTO trip_profile (user_id, name) VALUES
        ('compare-user-admin', '주인'), ('compare-user-normal', '편집자'), ('test-user-editor', '구경꾼'), ('compare-user-other', '남');
";

/// Users of the sample data: their identifiers and their sessions. The names say what they are to the trip of the tests.
type Person = (&'static str, &'static str);
const NOBODY: Person = ("", "");
const OWNER: Person = ("compare-user-admin", "compare-session-token-admin-0001");
const EDITOR: Person = ("compare-user-normal", "compare-session-token-user-00001");
const VIEWER: Person = ("test-user-editor", "test-session-token-editor");
const STRANGER: Person = ("compare-user-other", "compare-session-token-other-0001");
/// Is signed in, but has not agreed to the terms.
const NEWCOMER: Person = ("test-user-operator", "test-session-token-operator");

struct Site {
    server: Box<TestServer>,
    client: reqwest::Client,
    stand_in: StandIn,
    /// A trip with a day on which there is one entry.
    trip_id: String,
}

struct Reply {
    status: u16,
    body: Value,
}

impl Reply {
    #[track_caller]
    fn data(&self) -> Value {
        assert_eq!(self.status, 200, "{}", self.body);
        self.body["data"].clone()
    }

    fn failure(&self) -> (u16, &str, &str) {
        let text = |name: &str| self.body["error"][name].as_str().unwrap_or_default();
        (self.status, text("code"), text("message"))
    }
}

fn configure(config: &mut Config, stand_in: &StandIn, has_assistant: bool) {
    config.stand_in = Some(stand_in.url.clone());
    config.ai_encryption_key = has_assistant.then(|| "only-for-tests".to_owned());
    config.apps.trip = Ok(TripConfig {
        encryption_key: Some(ENCRYPTION_KEY.to_owned()),
        ..TripConfig::default()
    });
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn template() -> Value {
    json!({
        "title": "도쿄 여행", "destination": "Tokyo", "startDate": "2026-04-01", "endDate": "2026-04-02",
        "destinations": [{ "countryCode": "JP" }],
        "scheduleKinds": [{ "key": "planned", "label": "계획", "legendLabel": "계획 일정" }, { "key": "food", "label": "식사", "legendLabel": "식사" }],
        "days": [
            { "date": "2026-04-01", "shortLabel": "1일차", "title": "도착",
              "scheduleItems": [{ "timeLabel": "10:00", "title": "공항", "note": "메모", "bufferNote": "여유", "kind": "planned" }] },
            { "date": "2026-04-02", "shortLabel": "2일차", "title": "\"출발\"" },
        ],
        "bookings": [{ "title": "호텔", "whenLabel": "4월", "planStatus": null }],
    })
}

impl Site {
    async fn start(name: &str) -> Self {
        Self::start_with(name, true).await
    }

    /// Starts a server on which the owner, the editor and the viewer have a key for `OpenAI`.
    async fn start_with(name: &str, has_assistant: bool) -> Self {
        let stand_in = StandIn::start().await;
        let server = TestServer::start_configured(&format!("trip_ai_{name}"), |config| configure(config, &stand_in, has_assistant)).await;
        server.switch("trip", "on").await;
        let mut site = Self {
            server: Box::new(server),
            client: reqwest::Client::new(),
            stand_in,
            trip_id: String::new(),
        };
        site.run(PEOPLE).await;
        // Users of the sample data have some already.
        site.run("DELETE FROM ai_providers").await;
        agree(&site.server.database).await;
        let created = site.send(OWNER, Method::POST, "/trips/from-template", template()).await;
        site.trip_id = text(&created.data()["id"]);
        for ((user_id, _), role) in [(EDITOR, "editor"), (VIEWER, "viewer")] {
            let sql = format!(
                "INSERT INTO trip_member (trip_id, user_id, role) VALUES ('{}', '{user_id}', '{role}')",
                site.trip_id
            );
            site.run(&sql).await;
        }
        for (user_id, _) in [OWNER, EDITOR, VIEWER] {
            let (ciphertext, iv, tag) = SEALED;
            let sql = format!(
                "INSERT INTO trip_ai_key (user_id, provider, ciphertext, iv, tag, hint)
                 VALUES ('{user_id}', 'openai', '{ciphertext}', '{iv}', '{tag}', '1234')"
            );
            site.run(&sql).await;
        }
        site.trip().hand_over_ai_keys().await.unwrap();
        site
    }

    fn trip(&self) -> &Trip {
        &self.server.state.apps.trip
    }

    /// Another server on the same database, as while one is replaced by the next.
    fn second_server(&self) -> AppState {
        let mut config = config(self.server.database_url.to_string());
        configure(&mut config, &self.stand_in, true);
        AppState::new(config).unwrap()
    }

    async fn run(&self, sql: &str) {
        raw_sql(AssertSqlSafe(sql.to_owned())).execute(&self.server.database).await.unwrap();
    }

    /// The only value that a query finds, written as text.
    async fn find(&self, sql: &str) -> Option<String> {
        let sql = format!("SELECT CAST(({sql}) AS CHAR)");
        sqlx::query_scalar(AssertSqlSafe(sql))
            .fetch_one(&self.server.database)
            .await
            .unwrap()
    }

    fn request(&self, (_, token): Person, method: Method, path: &str, body: &Value) -> reqwest::RequestBuilder {
        let url = format!("http://{}/api/trip{path}", self.server.address);
        let mut request = self.client.request(method, url).header(ORIGIN, SITE);
        if !token.is_empty() {
            let cookie = self.server.state.auth.session_cookie(token);
            request = request.header(COOKIE, cookie.to_str().unwrap().split(';').next().unwrap());
        }
        if body.is_null() { request } else { request.json(body) }
    }

    async fn send(&self, person: Person, method: Method, path: &str, body: Value) -> Reply {
        let response = self.request(person, method, path, &body).send().await.unwrap();
        assert_eq!(response.headers()["cache-control"], "private, no-store");
        Reply {
            status: response.status().as_u16(),
            body: response.json().await.unwrap(),
        }
    }

    async fn get(&self, person: Person, path: &str) -> Reply {
        self.send(person, Method::GET, path, Value::Null).await
    }

    async fn post(&self, person: Person, path: &str, body: Value) -> Reply {
        self.send(person, Method::POST, path, body).await
    }

    fn question(&self, more: &Value) -> Value {
        let mut question = json!({ "tripId": self.trip_id, "provider": "openai", "model": "gpt-5", "prompt": "첫 질문" });
        for (name, value) in more.as_object().unwrap() {
            question[name] = value.clone();
        }
        question
    }

    /// Asks something and waits until that has been answered or has failed.
    async fn ask(&self, person: Person, more: Value) -> (Value, Value) {
        let queued = self.post(person, "/ai/jobs", self.question(&more)).await.data();
        let path = format!("/ai/conversations/{}", text(&queued["conversationId"]));
        for _ in 0..500 {
            let dispatch = format!(
                "SELECT status FROM trip_ai_dispatch WHERE job_id = '{}'",
                queued["jobId"].as_str().unwrap()
            );
            if matches!(self.find(&dispatch).await.as_deref(), Some("sent" | "failed")) {
                return (queued, self.get(person, &path).await.data());
            }
            sleep(Duration::from_millis(20)).await;
        }
        panic!("the job did not end");
    }

    /// Waits until the services were asked this often.
    async fn wait_for_questions(&self, count: usize) {
        for _ in 0..1000 {
            if self.stand_in.count_questions() >= count {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("nobody asked anything");
    }

    /// Waits until only this many runs of the queue are left on the first server.
    async fn wait_for_queue(&self, count: usize) {
        for _ in 0..1000 {
            let running = self.server.state.background.running();
            if running.get("trip-ai-queue").copied().unwrap_or_default() == count {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("the queue did not end");
    }

    /// Stores jobs that nobody has started, the first one being the oldest.
    async fn queue(&self, count: usize) -> Vec<String> {
        self.queue_from(0, count).await
    }

    async fn queue_from(&self, first: usize, count: usize) -> Vec<String> {
        let conversation_id = "0c000000-0000-4000-8000-000000000001";
        self.run(&format!(
            "INSERT IGNORE INTO trip_ai_conversation (id, user_id, trip_id, provider, model)
             VALUES ('{conversation_id}', '{}', '{}', 'openai', 'gpt-5')",
            OWNER.0, self.trip_id
        ))
        .await;
        let ids: Vec<_> = (first..first + count)
            .map(|index| format!("0d000000-0000-4000-8000-{index:012}"))
            .collect();
        for (index, id) in (first..).zip(&ids) {
            let created_at = format!("NOW(3) - INTERVAL {} SECOND", 1000 - index);
            self.run(&format!(
                "INSERT INTO trip_ai_message (id, conversation_id, role, content, created_at)
                     VALUES ('{id}', '{conversation_id}', 'user', '질문 {index}', {created_at});
                 INSERT INTO trip_ai_job (id, conversation_id, user_message_id, kind) VALUES ('{id}', '{conversation_id}', '{id}', 'question');
                 INSERT INTO trip_ai_dispatch (job_id, created_at) VALUES ('{id}', {created_at});"
            ))
            .await;
        }
        ids
    }

    /// The states of a job and of its row in the queue, how often it ran, and why it has failed.
    async fn state_of(&self, job_id: &str) -> String {
        let sql = format!(
            "SELECT CONCAT_WS(' ', job.status, dispatch.status, dispatch.attempts, dispatch.next_attempt_at IS NOT NULL, job.error)
             FROM trip_ai_job AS job JOIN trip_ai_dispatch AS dispatch ON dispatch.job_id = job.id WHERE job.id = '{job_id}'"
        );
        self.find(&sql).await.unwrap()
    }

    async fn detail(&self) -> Value {
        self.get(OWNER, &format!("/trips/{}", self.trip_id)).await.data()
    }

    /// Lets a model propose something and returns the identifier of the proposal.
    async fn propose(&self, person: Person, changes: Value) -> String {
        self.stand_in.write_next(&json!({ "changes": changes }).to_string());
        let (_, conversation) = self.ask(person, json!({ "kind": "proposal" })).await;
        text(&conversation["proposals"][0]["id"])
    }

    async fn decide(&self, person: Person, id: &str, decision: &str) -> Reply {
        self.post(person, &format!("/ai/proposals/{id}/decision"), json!({ "decision": decision }))
            .await
    }

    async fn apply(&self, person: Person, id: &str) -> Reply {
        self.post(person, &format!("/ai/proposals/{id}/apply"), Value::Null).await
    }

    async fn stop(self) {
        let Self { server, .. } = self;
        Box::pin(async move { server.stop().await }).await;
    }
}

#[tokio::test]
async fn keeps_keys_to_itself() {
    let site = Site::start("keys").await;
    let put = |key: Value| site.send(STRANGER, Method::PUT, "/ai/keys/ollama", json!({ "key": key }));
    assert_eq!(site.get(STRANGER, "/ai/keys").await.data(), json!([]));
    let saved = put(json!("  ollama-key-abcd  ")).await.data();
    assert_eq!(saved, json!({ "provider": "ollama", "hint": "abcd" }));
    let first = site.find("SELECT credentials FROM ai_providers WHERE provider = 'ollama'").await;
    assert_eq!(put(json!("ollama-key-efgh")).await.data()["hint"], "efgh");
    assert_ne!(
        site.find("SELECT credentials FROM ai_providers WHERE provider = 'ollama'").await,
        first
    );
    site.send(STRANGER, Method::PUT, "/ai/keys/anthropic", json!({ "key": "sk-ant-12345" }))
        .await
        .data();
    let keys = json!([{ "provider": "anthropic", "hint": "2345" }, { "provider": "ollama", "hint": "efgh" }]);
    assert_eq!(site.get(STRANGER, "/ai/keys").await.data(), keys);

    for key in [json!("  short  "), json!(null), json!("k".repeat(501))] {
        assert_eq!(put(key).await.failure(), (400, "VALIDATION_ERROR", "error.invalidInput"));
    }
    for method in [Method::PUT, Method::DELETE] {
        let reply = site.send(STRANGER, method, "/ai/keys/codex", json!({ "key": "12345678" })).await;
        assert_eq!(reply.failure(), (400, "VALIDATION_ERROR", "error.invalidInput"));
    }
    // One that is not there anymore can be removed too.
    for _ in 0..2 {
        let removed = site.send(STRANGER, Method::DELETE, "/ai/keys/ollama", Value::Null).await;
        assert_eq!(removed.data(), json!({ "provider": "ollama" }));
    }
    assert_eq!(site.get(STRANGER, "/ai/keys").await.data().as_array().unwrap().len(), 1);
    assert_eq!(
        site.get(OWNER, "/ai/keys").await.data(),
        json!([{ "provider": "openai", "hint": "1234" }])
    );
    site.stop().await;
}

#[tokio::test]
async fn hands_the_keys_that_it_has_stored_itself_over_to_the_hub() {
    let site = Site::start("former_keys").await;
    let hints = async || site.get(OWNER, "/ai/keys").await.data();
    assert_eq!(hints().await, json!([{ "provider": "openai", "hint": "1234" }]));

    // One that was removed does not come back.
    site.send(OWNER, Method::DELETE, "/ai/keys/openai", Value::Null).await.data();
    site.trip().hand_over_ai_keys().await.unwrap();
    assert_eq!(hints().await, json!([]));

    // What the user has stored for all applications since then counts.
    site.run("UPDATE trip_ai_key SET moved_at = NULL").await;
    let newer = json!({ "key": "sk-newer-5678" });
    site.send(OWNER, Method::PUT, "/ai/keys/openai", newer).await.data();
    site.trip().hand_over_ai_keys().await.unwrap();
    assert_eq!(hints().await, json!([{ "provider": "openai", "hint": "5678" }]));
    assert_eq!(
        site.find("SELECT COUNT(*) FROM trip_ai_key WHERE moved_at IS NULL")
            .await
            .as_deref(),
        Some("0")
    );

    // A key that the service refuses does not take the place of one that works.
    site.stand_in.list_next(401, "{}");
    let refused = site
        .send(OWNER, Method::PUT, "/ai/keys/openai", json!({ "key": "sk-wrong-0000" }))
        .await;
    assert_eq!(refused.failure().1, "AI_KEY_REJECTED");
    assert_eq!(hints().await[0]["hint"], "5678");
    site.stop().await;
}

#[tokio::test]
async fn remembers_the_models_of_a_key() {
    let site = Site::start("models").await;
    let list = |query: &'static str| site.get(OWNER, query);
    let models = list("/ai/models?provider=openai").await.data();
    let thinker = json!({ "id": "gpt-5", "displayName": "gpt-5", "provider": "openai", "reasoningEfforts": ["low", "medium", "high"] });
    assert_eq!(models[0], thinker);
    // The original has encrypted this key.
    assert_eq!(site.stand_in.take_asked()[0].headers["authorization"], format!("Bearer {SECRET}"));

    list("/ai/models?provider=openai&refresh=0").await.data();
    assert!(site.stand_in.take_asked().is_empty());
    list("/ai/models?provider=openai&refresh=1").await.data();
    assert_eq!(site.stand_in.take_asked().len(), 1);
    site.send(OWNER, Method::PUT, "/ai/keys/openai", json!({ "key": "another-key" }))
        .await
        .data();
    site.stand_in.take_asked();
    list("/ai/models?provider=openai").await.data();
    assert_eq!(site.stand_in.take_asked()[0].headers["authorization"], "Bearer another-key");

    for (status, expected) in [
        (401, (403, "AI_KEY_REJECTED", "error.aiKeyRejected")),
        (500, (503, "AI_PROVIDER_UNAVAILABLE", "error.aiProviderUnavailable")),
    ] {
        site.stand_in.list_next(status, SECRET);
        let reply = list("/ai/models?provider=openai&refresh=1").await;
        assert_eq!(reply.failure(), expected);
        assert!(!reply.body.to_string().contains(SECRET));
    }
    assert_eq!(
        list("/ai/models?provider=ollama").await.failure(),
        (403, "AI_KEY_REQUIRED", "error.aiKeyRequired")
    );
    for query in ["/ai/models", "/ai/models?provider=", "/ai/models?provider=OpenAI"] {
        assert_eq!(
            list(query).await.failure(),
            (400, "VALIDATION_ERROR", "error.invalidInput"),
            "{query}"
        );
    }
    site.send(OWNER, Method::DELETE, "/ai/keys/openai", Value::Null).await.data();
    assert_eq!(list("/ai/models?provider=openai").await.failure().1, "AI_KEY_REQUIRED");
    site.stop().await;
}

#[tokio::test]
async fn answers_a_question_and_the_next_one() {
    let site = Site::start("conversation").await;
    let (first, conversation) = site.ask(VIEWER, json!({ "reasoningEffort": "low" })).await;
    let messages = conversation["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(
        (&messages[0]["id"], &messages[0]["role"], &messages[0]["jobId"]),
        (&first["messageId"], &json!("user"), &Value::Null)
    );
    assert_eq!(
        (&messages[1]["content"], &messages[1]["role"], &messages[1]["jobId"]),
        (&json!("답"), &json!("assistant"), &first["jobId"])
    );
    let job = &conversation["jobs"][0];
    assert_eq!(
        *job,
        json!({
            "id": first["jobId"], "userMessageId": first["messageId"], "kind": "question", "status": "done", "errorCode": null,
            "proposalId": null, "createdAt": job["createdAt"],
        })
    );
    assert_eq!(conversation["proposals"], json!([]));

    let detail = site.detail().await;
    let (kinds, day) = (&detail["scheduleKinds"], &detail["days"][0]);
    let context = json!({
        "title": "도쿄 여행", "destination": "Tokyo", "dates": ["2026-04-01", "2026-04-02"],
        "kinds": [{ "id": kinds[0]["id"], "label": "계획" }, { "id": kinds[1]["id"], "label": "식사" }],
        "days": [
            { "dayIndex": 0, "date": "2026-04-01", "title": "도착", "items": [
                { "id": day["scheduleItems"][0]["id"], "time": "10:00", "title": "공항", "note": "메모", "kindId": kinds[0]["id"] },
            ] },
            { "dayIndex": 1, "date": "2026-04-02", "title": "\"출발\"", "items": [] },
        ],
        "bookings": [{ "title": "호텔", "when": "4월", "status": null }],
    });
    let sent: Value = serde_json::from_str(&site.stand_in.take_asked().pop().unwrap().body).unwrap();
    let instruction =
        "You answer questions about the provided trip context. Do not claim facts that are not in the context. Keep the answer concise.";
    let expected = format!("{instruction}\nTrip context:\n{context}\nConversation:\nUser request: 첫 질문");
    assert_eq!(sent["input"][0]["content"][0]["text"], expected);
    assert_eq!(sent["reasoning"]["effort"], "low");

    let next = json!({ "conversationId": first["conversationId"], "prompt": "다음 질문", "model": "gpt-4o" });
    let (second, conversation) = site.ask(VIEWER, next).await;
    assert_eq!(second["conversationId"], first["conversationId"]);
    assert_eq!(conversation["messages"].as_array().unwrap().len(), 4);
    assert_eq!(conversation["jobs"][0]["id"], second["jobId"]);
    let sent: Value = serde_json::from_str(&site.stand_in.take_asked().pop().unwrap().body).unwrap();
    let prompt = text(&sent["input"][0]["content"][0]["text"]);
    assert!(
        prompt.ends_with("Conversation:\nuser: 첫 질문\nassistant: 답\nUser request: 다음 질문"),
        "{prompt}"
    );
    let usage = site
        .find("SELECT CONCAT(calls, ' ', input_tokens, '/', output_tokens) FROM ai_usage WHERE consumer = 'trip'")
        .await;
    assert_eq!(usage.unwrap(), "2 6/8");
    let current = site
        .find("SELECT CONCAT(model, IFNULL(reasoning_effort, '-')) FROM trip_ai_conversation")
        .await;
    assert_eq!(current.unwrap(), "gpt-4o-");
    site.stop().await;
}

#[tokio::test]
async fn refuses_questions_that_cannot_be_answered() {
    let site = Site::start("refusals").await;
    let (first, _) = site.ask(OWNER, json!({})).await;
    let conversation = &first["conversationId"];
    let other_trip = site.post(OWNER, "/trips/from-template", template()).await.data()["id"].clone();
    let before = site.find("SELECT COUNT(*) FROM trip_ai_message").await;
    for (person, more, expected) in [
        (
            OWNER,
            json!({ "model": "gpt-6" }),
            (400, "AI_MODEL_NOT_FOUND", "error.aiModelNotFound"),
        ),
        (
            OWNER,
            json!({ "model": "gpt-4o", "reasoningEffort": "low" }),
            (400, "VALIDATION_ERROR", "error.aiReasoningUnsupported"),
        ),
        (
            OWNER,
            json!({ "provider": "ollama" }),
            (403, "AI_KEY_REQUIRED", "error.aiKeyRequired"),
        ),
        (OWNER, json!({ "prompt": " " }), (400, "VALIDATION_ERROR", "error.invalidInput")),
        (OWNER, json!({ "tripId": UNKNOWN }), (404, "NOT_FOUND", "error.tripNotFound")),
        (STRANGER, json!({}), (404, "NOT_FOUND", "error.tripNotFound")),
        (
            OWNER,
            json!({ "conversationId": UNKNOWN }),
            (404, "NOT_FOUND", "error.aiConversationNotFound"),
        ),
        // A conversation of somebody else, and one about another trip.
        (
            EDITOR,
            json!({ "conversationId": conversation }),
            (404, "NOT_FOUND", "error.aiConversationNotFound"),
        ),
        (
            OWNER,
            json!({ "conversationId": conversation, "tripId": other_trip }),
            (404, "NOT_FOUND", "error.aiConversationNotFound"),
        ),
        (NOBODY, json!({}), (401, "UNAUTHORIZED", "error.unauthorized")),
        (NEWCOMER, json!({}), (403, "PROFILE_REQUIRED", "error.forbidden")),
    ] {
        let reply = site.post(person, "/ai/jobs", site.question(&more)).await;
        assert_eq!(reply.failure(), expected, "{more}");
    }
    assert_eq!(site.find("SELECT COUNT(*) FROM trip_ai_message").await, before);
    site.stop().await;
}

#[tokio::test]
async fn shows_nothing_to_others() {
    let site = Site::start("permissions").await;
    let id = site.propose(VIEWER, json!([])).await;
    let conversation = site.find("SELECT id FROM trip_ai_conversation").await.unwrap();
    let job = site.find("SELECT id FROM trip_ai_job").await.unwrap();
    let decision = json!({ "decision": "approve" });
    let requests = [
        (Method::GET, "/ai/keys".to_owned(), Value::Null),
        (Method::GET, "/ai/models?provider=openai".to_owned(), Value::Null),
        (Method::GET, format!("/ai/conversations/{conversation}"), Value::Null),
        (Method::PUT, "/ai/keys/openai".to_owned(), json!({ "key": "12345678" })),
        (Method::DELETE, "/ai/keys/openai".to_owned(), Value::Null),
        (Method::POST, "/ai/jobs".to_owned(), site.question(&json!({}))),
        (Method::POST, format!("/ai/jobs/{job}/retry"), Value::Null),
        (Method::POST, format!("/ai/proposals/{id}/decision"), decision.clone()),
        (Method::POST, format!("/ai/proposals/{id}/apply"), Value::Null),
    ];
    for (method, path, body) in requests {
        let reply = site.send(NOBODY, method.clone(), &path, body.clone()).await;
        assert_eq!(reply.failure(), (401, "UNAUTHORIZED", "error.unauthorized"), "{path}");
        // The cookie of another application is none here.
        let request = site.request(NOBODY, method.clone(), &path, &body);
        let request = request.header(COOKIE, format!("__Host-iidx.session={}", OWNER.1));
        assert_eq!(request.send().await.unwrap().status(), 401, "{path}");
        if method != Method::GET {
            let reply = site.send(NEWCOMER, method.clone(), &path, body.clone()).await;
            assert_eq!(reply.failure(), (403, "PROFILE_REQUIRED", "error.forbidden"), "{path}");
            let elsewhere = HeaderMap::from_iter([(ORIGIN, HeaderValue::from_static("https://evil.example.test"))]);
            let request = site.request(OWNER, method, &path, &body).headers(elsewhere);
            assert_eq!(request.send().await.unwrap().status(), 403, "{path}");
        }
    }

    // Not even the owner of the trip sees what somebody else has asked about it.
    for person in [OWNER, STRANGER] {
        let reply = site.get(person, &format!("/ai/conversations/{conversation}")).await;
        assert_eq!(reply.failure(), (404, "NOT_FOUND", "error.aiConversationNotFound"));
        let reply = site.post(person, &format!("/ai/jobs/{job}/retry"), Value::Null).await;
        assert_eq!(reply.failure(), (404, "NOT_FOUND", "error.aiJobNotFound"));
        for reply in [site.decide(person, &id, "approve").await, site.apply(person, &id).await] {
            assert_eq!(reply.failure(), (404, "NOT_FOUND", "error.aiProposalNotFound"));
        }
    }
    // Whoever may only look at the trip can neither accept nor decline what a model proposed to them.
    for reply in [
        site.decide(VIEWER, &id, "approve").await,
        site.decide(VIEWER, &id, "reject").await,
        site.apply(VIEWER, &id).await,
    ] {
        assert_eq!(reply.failure(), (403, "FORBIDDEN", "error.forbidden"));
    }
    assert_eq!(site.find("SELECT status FROM trip_ai_proposal").await.unwrap(), "pending");

    for path in ["/ai/jobs/1/retry", "/ai/proposals/1/decision", "/ai/proposals/1/apply"] {
        let reply = site.post(OWNER, path, decision.clone()).await;
        assert_eq!(reply.failure(), (400, "VALIDATION_ERROR", "error.invalidInput"), "{path}");
    }
    assert_eq!(site.decide(OWNER, &id, "applied").await.failure().0, 400);
    site.run("DELETE FROM trip_member").await;
    let retry = site.post(VIEWER, &format!("/ai/jobs/{job}/retry"), Value::Null).await;
    assert_eq!(retry.failure(), (404, "NOT_FOUND", "error.tripNotFound"));
    site.stop().await;
}

#[tokio::test]
async fn runs_nothing_without_the_key_of_the_server() {
    let site = Site::start_with("not_configured", false).await;
    let expected = (503, "AI_NOT_CONFIGURED", "error.aiNotConfigured");
    assert!(!site.trip().has_assistant());
    let saved = site.send(OWNER, Method::PUT, "/ai/keys/openai", json!({ "key": "12345678" })).await;
    assert_eq!(saved.failure(), expected);
    assert_eq!(site.get(OWNER, "/ai/models?provider=openai").await.failure(), expected);
    assert_eq!(site.post(OWNER, "/ai/jobs", site.question(&json!({}))).await.failure(), expected);
    assert_eq!(site.get(OWNER, "/ai/keys").await.data(), json!([]));
    let ids = site.queue(1).await;
    assert_eq!(site.trip().run_ai_job(&ids[0]).await, JobOutcome::Failed);
    assert_eq!(site.state_of(&ids[0]).await, "failed failed 1 0 AI_JOB_FAILED");
    // The rest of the application does not need it.
    assert_eq!(site.detail().await["title"], "도쿄 여행");
    site.stop().await;
}

#[tokio::test]
async fn asks_once_even_with_two_servers() {
    let site = Site::start("two_servers").await;
    let second = site.second_server();
    let ids = site.queue(9).await;
    let (first, other) = (site.trip(), &second.apps.trip);
    // Every server that hears of a job goes for it, more than once if it hears of it again.
    let outcomes = join_all([first, other, first, other].map(|trip| trip.run_ai_job(&ids[0]))).await;
    assert_eq!(
        outcomes.iter().filter(|outcome| **outcome == JobOutcome::Busy).count(),
        3,
        "{outcomes:?}"
    );
    assert_eq!(site.stand_in.count_questions(), 1);

    // Both empty the queue at the same time, while the answers take long.
    site.stand_in.hold();
    let release = async {
        site.wait_for_questions(5).await;
        sleep(Duration::from_millis(200)).await;
        // Each server asks two questions at once.
        assert_eq!(site.stand_in.count_questions(), 5);
        site.stand_in.let_go();
    };
    let (one, two, ()) = join!(first.run_waiting_ai_jobs(), other.run_waiting_ai_jobs(), release);
    one.unwrap();
    two.unwrap();
    // A server that is about to end begins no more jobs.
    site.wait_for_questions(ids.len()).await;
    site.server.settle().await;
    second.background.finish(Duration::from_secs(10)).await;
    assert_eq!(site.stand_in.count_questions(), ids.len());
    for id in &ids {
        assert_eq!(site.state_of(id).await, "done sent 1 0");
    }
    let answers = "SELECT CONCAT(COUNT(*), '/', COUNT(DISTINCT job_id)) FROM trip_ai_message WHERE role = 'assistant'";
    assert_eq!(site.find(answers).await.unwrap(), "9/9");
    assert_eq!(site.find("SELECT SUM(input_tokens) FROM ai_usage").await.unwrap(), "27");
    site.stop().await;
}

#[tokio::test]
async fn leaves_jobs_alone_that_are_not_waiting() {
    let site = Site::start("not_waiting").await;
    let id = site.queue(1).await.remove(0);
    for (change, expected) in [
        (
            "trip_ai_dispatch SET status = 'sending', attempts = 1, lease_expires_at = NOW(3) + INTERVAL 1 MINUTE",
            "queued sending 1 0",
        ),
        (
            "trip_ai_dispatch SET status = 'failed', attempts = 1, next_attempt_at = NOW(3) + INTERVAL 1 MINUTE",
            "queued failed 1 1",
        ),
        ("trip_ai_dispatch SET status = 'failed', attempts = 1", "queued failed 1 0"),
        (
            "trip_ai_dispatch SET status = 'sending', attempts = 4, lease_expires_at = NOW(3) - INTERVAL 1 MINUTE",
            "queued sending 4 0",
        ),
        (
            "trip_ai_job SET status = 'running', lease_expires_at = NOW(3) + INTERVAL 1 MINUTE",
            "running queued 0 0",
        ),
    ] {
        site.run(
            "UPDATE trip_ai_dispatch SET status = 'queued', attempts = 0, lease_expires_at = NULL, next_attempt_at = NULL;
             UPDATE trip_ai_job SET status = 'queued', lease_expires_at = NULL",
        )
        .await;
        site.run(&format!("UPDATE {change}")).await;
        assert_eq!(site.trip().run_ai_job(&id).await, JobOutcome::Busy, "{change}");
        assert_eq!(site.state_of(&id).await, expected);
    }
    assert_eq!(site.trip().run_ai_job(UNKNOWN).await, JobOutcome::Busy);
    site.run("UPDATE trip_ai_job SET status = 'done'").await;
    assert_eq!(site.trip().run_ai_job(&id).await, JobOutcome::Done);
    assert_eq!(site.state_of(&id).await, "done sent 0 0");
    assert_eq!(site.stand_in.count_questions(), 0);

    // A run that was cut off is taken up again once its lease has ended.
    site.run(
        "UPDATE trip_ai_dispatch SET status = 'sending', attempts = 1, lease_id = 'old', lease_expires_at = NOW(3) - INTERVAL 1 SECOND;
         UPDATE trip_ai_job SET status = 'running', lease_id = 'old', lease_expires_at = NOW(3) - INTERVAL 1 SECOND",
    )
    .await;
    assert_eq!(site.trip().run_ai_job(&id).await, JobOutcome::Done);
    assert_eq!(site.state_of(&id).await, "done sent 2 0");
    site.stop().await;
}

#[tokio::test]
async fn stores_nothing_after_it_lost_the_lease() {
    let site = Site::start("lost_lease").await;
    let id = site.queue(1).await.remove(0);
    for status in [200, 500] {
        site.run("UPDATE trip_ai_dispatch SET status = 'queued'; UPDATE trip_ai_job SET status = 'queued'")
            .await;
        let asked = site.stand_in.count_questions();
        site.stand_in.hold();
        site.stand_in
            .answer_next(status, r#"{ "output": [], "usage": { "input_tokens": 1, "output_tokens": 1 } }"#);
        let take_over = async {
            site.wait_for_questions(asked + 1).await;
            site.run("UPDATE trip_ai_dispatch SET lease_id = 'other'; UPDATE trip_ai_job SET lease_id = 'other'")
                .await;
            site.stand_in.let_go();
        };
        let (outcome, ()) = join!(site.trip().run_ai_job(&id), take_over);
        assert_eq!(outcome, JobOutcome::Busy);
        assert_eq!(
            site.find("SELECT CONCAT(status, lease_id) FROM trip_ai_job").await.unwrap(),
            "runningother"
        );
        assert_eq!(site.find("SELECT COUNT(*) FROM ai_usage").await.unwrap(), "0");
        assert_eq!(
            site.find("SELECT COUNT(*) FROM trip_ai_message WHERE role = 'assistant'")
                .await
                .unwrap(),
            "0"
        );
    }
    site.stop().await;
}

#[tokio::test]
async fn tries_again_only_where_that_can_help() {
    let site = Site::start("retries").await;
    let id = site.queue(1).await.remove(0);
    let now = "UPDATE trip_ai_dispatch SET next_attempt_at = NOW(3) WHERE next_attempt_at IS NOT NULL";
    for attempt in 1..=4 {
        site.stand_in.answer_next(503, SECRET);
        assert_eq!(site.trip().run_ai_job(&id).await, JobOutcome::Failed);
        if attempt < 4 {
            assert_eq!(site.state_of(&id).await, format!("queued failed {attempt} 1"));
            let wait = "SELECT TIMESTAMPDIFF(SECOND, NOW(3), next_attempt_at) FROM trip_ai_dispatch";
            let wait: i32 = site.find(wait).await.unwrap().parse().unwrap();
            assert!((55..=60).contains(&wait), "{wait}");
            site.run(now).await;
        }
    }
    assert_eq!(site.state_of(&id).await, "failed failed 4 0 AI_PROVIDER_UNAVAILABLE");
    assert_eq!(site.stand_in.count_questions(), 4);

    let again = async || {
        let retried = site.trip().retry_ai_job(OWNER.0, &id).await.unwrap();
        assert_eq!(retried.job_id, id);
        assert_eq!(site.state_of(&id).await, "queued queued 0 0");
    };
    for (status, code) in [(401, "AI_KEY_REJECTED"), (404, "AI_MODEL_NOT_FOUND")] {
        again().await;
        site.stand_in.answer_next(status, SECRET);
        assert_eq!(site.trip().run_ai_job(&id).await, JobOutcome::Failed);
        assert_eq!(site.state_of(&id).await, format!("failed failed 1 0 {code}"));
    }

    // An answer without a word costs something as well.
    again().await;
    for expected in ["queued failed 1 1", "failed failed 2 0 AI_JOB_FAILED"] {
        site.stand_in.write_next(" ");
        assert_eq!(site.trip().run_ai_job(&id).await, JobOutcome::Failed);
        assert_eq!(site.state_of(&id).await, expected);
        site.run(now).await;
    }
    assert_eq!(
        site.find("SELECT CONCAT(input_tokens, '/', output_tokens) FROM ai_usage")
            .await
            .unwrap(),
        "6/8"
    );
    again().await;
    site.run("UPDATE trip_ai_job SET kind = 'proposal'").await;
    for expected in ["queued failed 1 1", "failed failed 2 0 AI_PROPOSAL_UNREADABLE"] {
        site.stand_in.write_next("제안이 없습니다");
        assert_eq!(site.trip().run_ai_job(&id).await, JobOutcome::Failed);
        assert_eq!(site.state_of(&id).await, expected);
        site.run(now).await;
    }

    // Whoever has left the trip does not get an answer about it anymore.
    let asked = site.stand_in.count_questions();
    again().await;
    site.run(&format!("UPDATE trip_ai_conversation SET user_id = '{}'", STRANGER.0))
        .await;
    assert_eq!(site.trip().run_ai_job(&id).await, JobOutcome::Failed);
    assert_eq!(site.state_of(&id).await, "failed failed 1 0 AI_JOB_FAILED");
    assert_eq!(site.stand_in.count_questions(), asked);
    let stored = "SELECT CONCAT_WS(' ', job.error, dispatch.last_error) FROM trip_ai_job AS job JOIN trip_ai_dispatch AS dispatch";
    assert_eq!(site.find(stored).await.unwrap(), "AI_JOB_FAILED AI_JOB_FAILED");
    site.stop().await;
}

#[tokio::test]
async fn empties_the_queue() {
    let site = Site::start("queue").await;
    let ids = site.queue(4).await;
    site.run(&format!(
        "UPDATE trip_ai_dispatch SET status = 'sending', attempts = 4, lease_expires_at = NOW(3) - INTERVAL 1 SECOND WHERE job_id = '{}';
         UPDATE trip_ai_job SET status = 'running' WHERE id = '{}';
         UPDATE trip_ai_dispatch SET status = 'failed', attempts = 1, next_attempt_at = NOW(3) + INTERVAL 1 MINUTE WHERE job_id = '{}'",
        ids[0], ids[0], ids[1]
    ))
    .await;
    let written = async |run| serde_json::to_value(run).unwrap();
    let preview = site.trip().count_waiting_ai_jobs().await.unwrap();
    assert_eq!(written(preview).await, json!({ "exhausted": 1, "waiting": 2 }));
    let run = site.trip().run_waiting_ai_jobs().await.unwrap();
    assert_eq!(written(run).await, json!({ "exhausted": 1, "waiting": 2 }));
    site.wait_for_queue(0).await;
    let states = [
        "failed failed 4 0 AI_JOB_FAILED",
        "queued failed 1 1",
        "done sent 1 0",
        "done sent 1 0",
    ];
    for (id, expected) in ids.iter().zip(states) {
        assert_eq!(site.state_of(id).await, expected);
    }
    let run = site.trip().run_waiting_ai_jobs().await.unwrap();
    assert_eq!(written(run).await, json!({ "exhausted": 0, "waiting": 0 }));
    site.stop().await;
}

#[tokio::test]
async fn does_not_let_a_long_answer_hold_up_the_queue() {
    let site = Site::start("long_answer").await;
    let ids = site.queue(2).await;
    let later = |time: &str| {
        format!(
            "UPDATE trip_ai_dispatch SET status = 'failed', attempts = 1, next_attempt_at = {time} WHERE job_id = '{}'",
            ids[1]
        )
    };
    site.run(&later("NOW(3) + INTERVAL 1 HOUR")).await;
    site.stand_in.hold();
    // The run ends while the first question still waits for its answer.
    timeout(Duration::from_secs(10), site.trip().run_waiting_ai_jobs())
        .await
        .expect("the run waits for the answer")
        .unwrap();
    site.wait_for_questions(1).await;
    site.run(&later("NOW(3)")).await;
    site.trip().run_waiting_ai_jobs().await.unwrap();
    site.wait_for_questions(2).await;
    assert_eq!(site.state_of(&ids[0]).await, "running sending 1 0");
    assert_eq!(site.state_of(&ids[1]).await, "running sending 2 0");

    // Without a free turn, a job is left as it is.
    let third = site.queue_from(2, 1).await.remove(0);
    site.trip().run_waiting_ai_jobs().await.unwrap();
    site.wait_for_queue(2).await;
    assert_eq!(site.state_of(&third).await, "queued queued 0 0");
    site.stand_in.let_go();
    site.wait_for_queue(0).await;
    site.trip().run_waiting_ai_jobs().await.unwrap();
    site.wait_for_queue(0).await;
    assert_eq!(site.stand_in.count_questions(), 3);
    for (id, expected) in [(&ids[0], "done sent 1 0"), (&ids[1], "done sent 2 0"), (&third, "done sent 1 0")] {
        assert_eq!(site.state_of(id).await, expected);
    }
    site.stop().await;
}

#[tokio::test]
async fn looks_after_the_queue_by_itself() {
    let site = Site::start("clock").await;
    let ids = site.queue(3).await;
    site.stand_in.hold();
    let run = async |id: &str| site.trip().run_ai_job(id).await;
    let state = site.server.state.clone();
    let clock = tokio::spawn(async move { state.keep_trip_ai_queue().await });
    site.wait_for_questions(2).await;
    let fourth = site.queue_from(3, 1).await.remove(0);
    assert_eq!(run(&fourth).await, JobOutcome::Busy, "there is no free turn");
    // Nobody asks for the job again, but it begins as soon as another one has ended.
    site.stand_in.let_go();
    site.wait_for_questions(4).await;
    clock.abort();
    site.wait_for_queue(0).await;
    for id in ids.iter().chain([&fourth]) {
        assert_eq!(site.state_of(id).await, "done sent 1 0");
    }
    site.stop().await;
}

#[tokio::test]
async fn begins_nothing_that_it_cannot_end() {
    let site = Site::start("turns").await;
    let ids = site.queue(3).await;
    site.stand_in.hold();
    let trip = Arc::new(site.trip().clone());
    let running: Vec<_> = ids[..2]
        .iter()
        .map(|id| {
            let (trip, id) = (trip.clone(), id.clone());
            tokio::spawn(async move { trip.run_ai_job(&id).await })
        })
        .collect();
    site.wait_for_questions(2).await;
    assert_eq!(trip.run_ai_job(&ids[2]).await, JobOutcome::Busy);
    site.stand_in.let_go();
    for run in running {
        assert_eq!(run.await.unwrap(), JobOutcome::Done);
    }

    // The next server takes what comes after the signal to stop.
    site.server.state.background.close();
    assert_eq!(trip.run_ai_job(&ids[2]).await, JobOutcome::Busy);
    assert_eq!(site.state_of(&ids[2]).await, "queued queued 0 0");
    let second = site.second_server();
    assert_eq!(second.apps.trip.run_ai_job(&ids[2]).await, JobOutcome::Done);
    site.stop().await;
}

#[tokio::test]
async fn asks_again_when_the_user_wants_it() {
    let site = Site::start("asked_again").await;
    site.stand_in.answer_next(401, "");
    let (queued, conversation) = site.ask(OWNER, json!({})).await;
    assert_eq!(conversation["jobs"][0]["status"], "failed");
    assert_eq!(conversation["jobs"][0]["errorCode"], "AI_KEY_REJECTED");
    let id = text(&queued["jobId"]);
    let path = format!("/ai/jobs/{id}/retry");
    let expected = json!({ "jobId": id, "conversationId": queued["conversationId"] });
    assert_eq!(site.post(OWNER, &path, Value::Null).await.data(), expected);
    for _ in 0..500 {
        if site.state_of(&id).await == "done sent 1 0" {
            break;
        }
        sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(site.state_of(&id).await, "done sent 1 0");
    // Only a job that has failed runs again.
    assert_eq!(site.post(OWNER, &path, Value::Null).await.data(), expected);
    site.server.settle().await;
    assert_eq!(site.stand_in.count_questions(), 2);
    site.stop().await;
}

#[tokio::test]
async fn writes_an_accepted_proposal_into_the_trip() {
    let site = Site::start("proposal").await;
    let before = site.detail().await;
    let (item, food) = (&before["days"][0]["scheduleItems"][0], &before["scheduleKinds"][1]["id"]);
    let changes = json!([
        { "operation": "add", "dayIndex": 1, "timeLabel": "12:00", "title": "점심", "note": null, "kindId": food },
        { "operation": "update", "dayIndex": 0, "itemId": item["id"], "title": "새 제목", "kindId": food },
        { "operation": "add", "dayIndex": 0, "timeLabel": "18:00", "title": "저녁", "kindId": food },
    ]);
    let id = site.propose(EDITOR, changes.clone()).await;
    let conversation = site.find("SELECT id FROM trip_ai_conversation").await.unwrap();
    let show = async || site.get(EDITOR, &format!("/ai/conversations/{conversation}")).await.data()["proposals"][0].clone();
    let shown = show().await;
    assert_eq!(
        (&shown["status"], &shown["changes"], &shown["tripId"]),
        (&json!("pending"), &changes, &json!(site.trip_id))
    );

    let not_accepted = (400, "VALIDATION_ERROR", "error.aiProposalApprovalRequired");
    assert_eq!(site.apply(EDITOR, &id).await.failure(), not_accepted);
    assert_eq!(site.decide(EDITOR, &id, "approve").await.data(), json!({ "status": "approved" }));
    let decided = (400, "VALIDATION_ERROR", "error.aiProposalAlreadyDecided");
    assert_eq!(site.decide(EDITOR, &id, "reject").await.failure(), decided);
    let applied = json!({ "status": "applied", "tripId": site.trip_id });
    assert_eq!(site.apply(EDITOR, &id).await.data(), applied);

    let after = site.detail().await;
    // Every day that has changed raises the revision, as if it had been saved on the page.
    assert_eq!(after["revision"].as_i64().unwrap(), before["revision"].as_i64().unwrap() + 2);
    let items = |detail: &Value, day: usize| {
        let items = detail["days"][day]["scheduleItems"].as_array().unwrap().clone();
        let fields = |item: &Value| ["timeLabel", "title", "note", "bufferNote"].map(|name| item[name].clone());
        json!(items.iter().map(fields).collect::<Vec<_>>())
    };
    assert_eq!(
        items(&after, 0),
        json!([["10:00", "새 제목", "메모", "여유"], ["18:00", "저녁", null, null]])
    );
    assert_eq!(items(&after, 1), json!([["12:00", "점심", null, null]]));
    assert_eq!(after["days"][0]["scheduleItems"][0]["id"], item["id"]);
    assert_eq!(after["days"][0]["scheduleItems"][0]["kindId"], *food);
    assert_eq!(show().await["status"], "applied");
    // Asked twice, it is written once.
    assert_eq!(site.apply(EDITOR, &id).await.data(), applied);
    assert_eq!(site.detail().await["revision"], after["revision"]);
    site.stop().await;
}

#[tokio::test]
async fn does_not_write_what_does_not_fit_the_trip() {
    let site = Site::start("unfit").await;
    let before = site.detail().await;
    let (item, kind) = (
        before["days"][0]["scheduleItems"][0]["id"].clone(),
        before["scheduleKinds"][0]["id"].clone(),
    );
    let remove = json!({ "operation": "delete", "dayIndex": 0, "itemId": item });
    let add = json!({ "operation": "add", "dayIndex": 0, "timeLabel": "1", "title": "x", "kindId": kind });
    let id = site.propose(OWNER, json!([remove])).await;
    let set = async |changes: Value, status: &str, more: &str| {
        let changes = changes.to_string().replace('\'', "''");
        site.run(&format!(
            "UPDATE trip_ai_proposal SET status = '{status}', changes = '{changes}', lease_expires_at = NULL, base_trip_revision = {} {more}",
            before["revision"]
        ))
        .await;
    };
    let unfit = (400, "VALIDATION_ERROR", "error.aiProposalUnreadable");
    let stale = (412, "PRECONDITION_FAILED", "error.aiProposalStale");
    let decided = (400, "VALIDATION_ERROR", "error.aiProposalAlreadyDecided");
    let invalid = (400, "VALIDATION_ERROR", "error.invalidInput");
    for (changes, status, more, expected) in [
        (
            json!([{ "operation": "delete", "dayIndex": 2, "itemId": item }]),
            "approved",
            "",
            unfit,
        ),
        (
            json!([{ "operation": "delete", "dayIndex": 1, "itemId": item }]),
            "approved",
            "",
            unfit,
        ),
        (json!([remove, remove]), "approved", "", unfit),
        (
            json!([remove, { "operation": "delete", "dayIndex": 1, "itemId": "unknown" }]),
            "approved",
            "",
            unfit,
        ),
        (
            json!([{ "operation": "update", "dayIndex": 0, "itemId": item, "kindId": UNKNOWN }]),
            "approved",
            "",
            unfit,
        ),
        (json!([{ "operation": "add", "dayIndex": 0 }]), "approved", "", unfit),
        (json!([{ "operation": "delete", "dayIndex": 0 }]), "approved", "", unfit),
        (json!(vec![add; 200]), "approved", "", invalid),
        (json!([remove]), "approved", ", base_trip_revision = 99", stale),
        (
            json!([remove]),
            "rejected",
            "",
            (400, "VALIDATION_ERROR", "error.aiProposalApprovalRequired"),
        ),
        (
            json!([remove]),
            "applying",
            ", lease_expires_at = NOW(3) + INTERVAL 1 MINUTE",
            decided,
        ),
    ] {
        set(changes.clone(), status, more).await;
        assert_eq!(site.apply(OWNER, &id).await.failure(), expected, "{changes} {more}");
        assert_eq!(site.find("SELECT status FROM trip_ai_proposal").await.unwrap(), status);
    }
    assert_eq!(site.detail().await, before);

    // The original left this behind when it was cut off.
    set(
        json!([remove]),
        "applying",
        ", lease_expires_at = '2026-01-01', base_trip_revision = NULL",
    )
    .await;
    site.apply(OWNER, &id).await.data();
    assert_eq!(site.detail().await["days"][0]["scheduleItems"], json!([]));
    site.stop().await;
}

#[tokio::test]
async fn does_not_overwrite_what_changed_meanwhile() {
    let site = Site::start("stale").await;
    let item = site.detail().await["days"][0]["scheduleItems"][0]["id"].clone();
    site.stand_in.hold();
    let change = json!({ "operation": "delete", "dayIndex": 0, "itemId": item });
    site.stand_in.write_next(&json!({ "changes": [change] }).to_string());
    let sidebar = json!({ "sidebarNote": "바뀜", "links": [] });
    let edit = async {
        site.wait_for_questions(1).await;
        let path = format!("/trips/{}/sidebar", site.trip_id);
        site.send(EDITOR, Method::PUT, &path, sidebar).await.data();
        site.stand_in.let_go();
    };
    let ((_, conversation), ()) = join!(site.ask(OWNER, json!({ "kind": "proposal" })), edit);
    let id = text(&conversation["proposals"][0]["id"]);
    site.decide(OWNER, &id, "approve").await.data();
    assert_eq!(
        site.apply(OWNER, &id).await.failure(),
        (412, "PRECONDITION_FAILED", "error.aiProposalStale")
    );
    assert_eq!(site.detail().await["days"][0]["scheduleItems"][0]["id"], item);

    // Of several requests at the same time, one decides and one writes.
    let id = site.propose(OWNER, json!([change])).await;
    let decisions = join_all([1, 2, 3].map(|_| site.decide(OWNER, &id, "approve"))).await;
    assert_eq!(decisions.iter().filter(|reply| reply.status == 200).count(), 1);
    let revision = site.detail().await["revision"].as_i64().unwrap();
    for reply in join_all([1, 2, 3].map(|_| site.apply(OWNER, &id))).await {
        reply.data();
    }
    assert_eq!(site.detail().await["revision"].as_i64().unwrap(), revision + 1);
    site.stop().await;
}
