use axum::http::{Method, header::COOKIE};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, query_scalar, raw_sql};
use tokio::join;

use super::super::tests::agree;
use crate::{golden, testing::TestServer, token, trip::etag};

const ORIGIN: &str = "https://trip.gumyo.net";
/// Users of the sample data with their sessions.
const OWNER: (&str, &str) = ("compare-user-admin", "compare-session-token-admin-0001");
const OTHER: (&str, &str) = ("compare-user-normal", "compare-session-token-user-00001");
/// Is signed in, but has not agreed to the terms.
const NEWCOMER: (&str, &str) = ("test-user-operator", "test-session-token-operator");

/// Everything that a token may be allowed to do.
const ALL: &str = r#"["trips:read","trips:write","token:inspect"]"#;

struct Api {
    server: Box<TestServer>,
    client: reqwest::Client,
}

struct Reply {
    status: u16,
    headers: reqwest::header::HeaderMap,
    text: String,
}

impl Reply {
    fn body(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }

    #[track_caller]
    fn data(&self) -> Value {
        assert!(self.status < 300, "{} {}", self.status, self.text);
        self.body()["data"].clone()
    }

    fn failure(&self) -> (u16, String, String) {
        let body = self.body();
        assert_eq!(body["success"], false);
        let text = |name: &str| body["error"][name].as_str().unwrap().to_owned();
        (self.status, text("code"), text("message"))
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|value| value.to_str().unwrap())
    }
}

#[track_caller]
fn assert_refused(reply: &Reply, (status, code, message): (u16, &str, &str)) {
    assert_eq!(reply.failure(), (status, code.to_owned(), message.to_owned()));
}

impl Api {
    /// Starts a server on which the owner and the other user have a token named after them.
    async fn start(name: &str) -> Self {
        let server = TestServer::start(&format!("trip_api_{name}")).await;
        server.switch("trip", "on").await;
        let api = Self {
            server: Box::new(server),
            client: reqwest::Client::new(),
        };
        api.run("INSERT INTO trip_profile (user_id, name) VALUES ('compare-user-admin', '주인'), ('compare-user-normal', '남')")
            .await;
        agree(&api.server.database).await;
        api.add_token("owner", OWNER.0, ALL).await;
        api.add_token("other", OTHER.0, ALL).await;
        api
    }

    async fn run(&self, sql: &str) {
        raw_sql(AssertSqlSafe(sql.to_owned())).execute(&self.server.database).await.unwrap();
    }

    async fn count(&self, table: &str) -> i64 {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        query_scalar(AssertSqlSafe(sql)).fetch_one(&self.server.database).await.unwrap()
    }

    async fn add_token(&self, name: &str, user_id: &str, scopes: &str) {
        let hash = token::hash(&format!("trip_pat_{name}"));
        self.run(&format!(
            "INSERT INTO trip_developer_api_token (id, user_id, token_hash, token_prefix, token_last4, label, scopes, created_at)
             VALUES ('{name}', '{user_id}', '{hash}', 'trip_pat_abcdefgh', 'last', 'CI', '{scopes}', '2026-01-02 03:04:05.678')"
        ))
        .await;
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("http://{}/api/trip{path}", self.server.address))
    }

    async fn send(&self, method: Method, path: &str, headers: &[(&str, &str)], body: &Value) -> Reply {
        let mut request = self.request(method, path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if !body.is_null() {
            request = request.body(body.to_string());
        }
        Self::reply(request).await
    }

    async fn reply(request: reqwest::RequestBuilder) -> Reply {
        let response = request.send().await.unwrap();
        Reply {
            status: response.status().as_u16(),
            headers: response.headers().clone(),
            text: response.text().await.unwrap(),
        }
    }

    async fn get(&self, token: &str, path: &str) -> Reply {
        let authorization = format!("Bearer trip_pat_{token}");
        self.send(Method::GET, path, &[("authorization", &authorization)], &Value::Null)
            .await
    }

    async fn create(&self, token: &str, key: &str, body: &Value) -> Reply {
        let authorization = format!("bearer trip_pat_{token}");
        let headers = [("authorization", authorization.as_str()), ("idempotency-key", key)];
        self.send(Method::POST, "/v1/trips", &headers, body).await
    }

    /// Replaces a trip, or removes it without a body.
    async fn change(&self, token: &str, key: &str, id: &str, tag: &str, body: &Value) -> Reply {
        let authorization = format!("Bearer trip_pat_{token}");
        let (method, confirmation) = if body.is_null() {
            (Method::DELETE, "delete")
        } else {
            (Method::PUT, " Replace ")
        };
        let headers = [
            ("authorization", authorization.as_str()),
            ("idempotency-key", key),
            ("x-trip-confirm", confirmation),
            ("if-match", tag),
        ];
        self.send(method, &format!("/v1/trips/{id}"), &headers, body).await
    }

    async fn visit(&self, (_, session): (&str, &str), method: Method, path: &str, body: &Value) -> Reply {
        let cookie = self.server.state.auth.session_cookie(session);
        let request = self.request(method, path).header("origin", ORIGIN);
        let request = request.header(COOKIE, cookie.to_str().unwrap().split(';').next().unwrap());
        Self::reply(if body.is_null() { request } else { request.json(body) }).await
    }

    async fn stop(self) {
        let Self { server, .. } = self;
        Box::pin(async move { server.stop().await }).await;
    }
}

fn beginning() -> Value {
    json!({
        "title": "Kyoto", "destination": "Kyoto", "startDate": "2026-12-25", "endDate": "2026-12-27",
        "destinations": [{ "countryCode": "JP", "city": "Kyoto" }],
    })
}

/// Sample content of the original, as its schema reads it.
fn sample() -> Value {
    let (_, output) = golden::cases(include_str!("../../../../tools/compare/golden/trip/templates.json")).remove(0);
    output["value"].clone()
}

fn id_of(reply: &Reply) -> String {
    reply.data()["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn only_lets_in_tokens_that_work() {
    let api = Api::start("tokens").await;
    let refusal = (401, "UNAUTHORIZED", "error.invalidApiToken");
    api.run(
        "INSERT INTO trip_developer_api_token (id, user_id, token_hash, token_prefix, token_last4, label, scopes, expires_at, revoked_at)
         VALUES ('expired', 'compare-user-admin', SHA2('trip_pat_expired', 256), '', '', '', '[]', NOW(3) - INTERVAL 1 SECOND, NULL),
                ('revoked', 'compare-user-admin', SHA2('trip_pat_revoked', 256), '', '', '', '[]', NULL, NOW(3))",
    )
    .await;
    for token in ["unknown", "expired", "revoked"] {
        assert_refused(&api.get(token, "/v1/token").await, refusal);
    }
    let nobody = api.send(Method::GET, "/v1/trips", &[], &Value::Null).await;
    assert_refused(&nobody, refusal);
    assert_eq!(nobody.header("x-ratelimit-limit"), None);
    assert_eq!(nobody.header("cache-control"), Some("private, no-store"));
    // Cookies of the site and of the hub are no tokens.
    for (method, path) in [
        (Method::GET, "/v1/token"),
        (Method::GET, "/v1/trips"),
        (Method::POST, "/v1/trips"),
        (Method::GET, "/v1/trips/a"),
        (Method::PUT, "/v1/trips/a"),
        (Method::DELETE, "/v1/trips/a"),
    ] {
        assert_refused(&api.visit(OWNER, method, path, &Value::Null).await, refusal);
    }
    let trip = &api.server.state.apps.trip;
    for is_reading in [true, false] {
        let usage = trip.count_program_request("owner", is_reading);
        assert_eq!(usage.remaining() + 1, usage.limit(), "refused requests do not count");
    }

    // A ban ends the access here as well as in the hub, and only for as long as it lasts.
    for (ban, lift) in [
        ("UPDATE trip_profile SET banned = 1", "UPDATE trip_profile SET banned = 0"),
        ("UPDATE user SET banned = 1", "UPDATE user SET banned = 0"),
        (
            "UPDATE user SET banned = 1, ban_expires = NOW(3) + INTERVAL 1 HOUR",
            "UPDATE user SET ban_expires = NOW(3) - INTERVAL 1 HOUR",
        ),
    ] {
        api.run(ban).await;
        assert_refused(&api.get("owner", "/v1/token").await, refusal);
        api.run(lift).await;
        assert_eq!(api.get("owner", "/v1/token").await.status, 200, "{lift}");
    }
    api.stop().await;
}

#[tokio::test]
async fn describes_the_token_and_the_addresses() {
    let api = Api::start("describe").await;
    let first = api.get("owner", "/v1/token").await;
    let expected = json!({
        "token": {
            "id": "owner", "label": "CI", "scopes": ["trips:read", "trips:write", "token:inspect"], "prefix": "trip_pat_abcdefgh",
            "last4": "last", "createdAt": "2026-01-02T03:04:05.678Z", "expiresAt": null, "lastUsedAt": null,
        },
        "capabilities": ["trips:read", "trips:write", "token:inspect"],
        "subject": { "userId": "compare-user-admin" },
    });
    assert_eq!(first.text, json!({ "success": true, "data": expected }).to_string());
    api.server.settle().await;
    let used: i64 = query_scalar("SELECT COUNT(*) FROM trip_developer_api_token WHERE last_used_at IS NOT NULL")
        .fetch_one(&api.server.database)
        .await
        .unwrap();
    assert_eq!(used, 1);

    let document = api.send(Method::GET, "/v1/openapi.json", &[], &Value::Null).await;
    assert_eq!(document.header("cache-control"), Some("public, max-age=300"));
    assert_eq!(document.header("content-type"), Some("application/json"));
    let paths: Vec<_> = document.body()["paths"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(paths, ["/token", "/trips", "/trips/{tripId}"]);
    assert_refused(&api.get("owner", "/v1/nothing").await, (404, "NOT_FOUND", "error.notFound"));
    let wrong = api.send(Method::PATCH, "/v1/trips", &[], &Value::Null).await;
    assert_refused(&wrong, (405, "METHOD_NOT_ALLOWED", "error.notFound"));
    api.stop().await;
}

#[tokio::test]
async fn counts_requests_of_each_token() {
    let api = Api::start("limits").await;
    let first = api.get("owner", "/v1/trips").await;
    assert_eq!(
        (first.header("x-ratelimit-limit"), first.header("x-ratelimit-remaining")),
        (Some("60"), Some("59"))
    );
    let head = api
        .request(Method::HEAD, "/v1/trips")
        .header("authorization", "Bearer trip_pat_owner");
    assert_eq!(Api::reply(head).await.header("x-ratelimit-remaining"), Some("58"));
    // Requests count even if they are refused, but then nothing says how many are left.
    let refused = api.create("owner", "", &beginning()).await;
    assert_refused(&refused, (400, "VALIDATION_ERROR", "error.idempotencyKeyRequired"));
    assert_eq!(refused.header("x-ratelimit-limit"), None);
    for _ in 0..18 {
        api.server.state.apps.trip.count_program_request("owner", false);
    }
    let last = api.create("owner", "a", &beginning()).await;
    assert_eq!((last.status, last.header("x-ratelimit-remaining")), (201, Some("0")));

    let over = api.create("owner", "b", &beginning()).await;
    assert_refused(&over, (429, "RATE_LIMITED", "error.rateLimited"));
    let details = over.body()["error"]["details"].clone();
    assert_eq!(over.header("x-ratelimit-limit"), Some("20"));
    assert_eq!(over.header("x-ratelimit-remaining"), Some("0"));
    assert_eq!(over.header("x-ratelimit-reset"), Some(details["reset"].to_string().as_str()));
    assert_eq!(over.header("retry-after"), Some(details["retryAfter"].to_string().as_str()));
    assert!((1..=60).contains(&details["retryAfter"].as_i64().unwrap()), "{details}");
    assert_eq!(api.count("trip_trip").await, 1);

    assert_eq!(api.create("other", "b", &beginning()).await.status, 201);
    api.server.state.apps.trip.forget_program_requests();
    let next = api.create("owner", "b", &beginning()).await;
    assert_eq!((next.status, next.header("x-ratelimit-remaining")), (201, Some("19")));

    // First requests that come at once are all counted.
    api.server.state.apps.trip.forget_program_requests();
    let replies = join!(
        api.get("owner", "/v1/trips"),
        api.get("owner", "/v1/trips"),
        api.get("owner", "/v1/trips"),
        api.get("owner", "/v1/trips")
    );
    let mut left: Vec<_> = [&replies.0, &replies.1, &replies.2, &replies.3]
        .map(|reply| reply.header("x-ratelimit-remaining").unwrap().to_owned())
        .into();
    left.sort();
    assert_eq!(left, ["56", "57", "58", "59"]);
    api.stop().await;
}

#[tokio::test]
async fn only_does_what_the_token_is_for() {
    let api = Api::start("scopes").await;
    let refusal = (403, "FORBIDDEN", "error.apiTokenScopeRequired");
    let id = id_of(&api.create("owner", "a", &beginning()).await);
    let path = format!("/v1/trips/{id}");
    for (name, scope) in [("reads", "trips:read"), ("writes", "trips:write"), ("inspects", "token:inspect")] {
        api.add_token(name, OWNER.0, &format!(r#"["{scope}"]"#)).await;
        for (path, needed) in [("/v1/token", "token:inspect"), ("/v1/trips", "trips:read"), (&path, "trips:read")] {
            let reply = api.get(name, path).await;
            if needed == scope {
                assert_eq!(reply.status, 200, "{name} {path}");
            } else {
                assert_refused(&reply, refusal);
            }
        }
        if name != "writes" {
            // Nothing else about the request is looked at before.
            assert_refused(&api.create(name, "", &json!(1)).await, refusal);
            assert_refused(&api.change(name, "", &id, "", &json!(1)).await, refusal);
            assert_refused(&api.change(name, "", &id, "", &Value::Null).await, refusal);
        }
    }
    assert_eq!(api.count("trip_trip").await, 1);
    api.stop().await;
}

#[tokio::test]
async fn lists_trips_of_the_owner_in_pages() {
    let api = Api::start("pages").await;
    let empty = api.get("owner", "/v1/trips?page=9&page_size=10").await;
    assert_eq!(
        empty.text,
        r#"{"success":true,"data":{"items":[],"page":1,"pageSize":10,"total":0,"pageCount":1,"offset":0}}"#
    );
    for month in 1..=3 {
        let mut body = beginning();
        body["startDate"] = format!("2026-0{month}-01").into();
        api.create("owner", &month.to_string(), &body).await.data();
    }
    // Others may take part in a trip, which does not make it theirs.
    let shared = id_of(&api.create("other", "a", &beginning()).await);
    let member = format!("INSERT INTO trip_member (trip_id, user_id, role) VALUES ('{shared}', 'compare-user-admin', 'editor')");
    api.run(&member).await;

    let page = api.get("owner", "/v1/trips?page=99&page_size=2").await.data();
    let summary = |name: &str| page[name].as_i64().unwrap();
    assert_eq!(["page", "pageSize", "total", "pageCount", "offset"].map(summary), [2, 2, 3, 2, 2]);
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["startDate"], "2026-01-01");
    // The documents of this API name every field, and there is no such one.
    assert_eq!(page["items"][0].get("isPublic"), None);
    assert_eq!(page["items"][0]["destinations"], json!([{ "countryCode": "JP", "city": "Kyoto" }]));
    for query in ["page=0", "page_size=101", "page=1000001", "page=a"] {
        let reply = api.get("owner", &format!("/v1/trips?{query}")).await;
        assert_refused(&reply, (400, "VALIDATION_ERROR", "error.invalidPagination"));
    }
    let shared = format!("/v1/trips/{shared}");
    assert_refused(&api.get("owner", &shared).await, (403, "FORBIDDEN", "error.forbidden"));
    api.run("DELETE FROM trip_member WHERE user_id = 'compare-user-admin' AND role = 'editor'")
        .await;
    for path in [&shared, "/v1/trips/a", "/v1/trips/00000000-0000-0000-0000-000000000000"] {
        assert_refused(&api.get("owner", path).await, (404, "NOT_FOUND", "error.tripNotFound"));
    }
    api.stop().await;
}

#[tokio::test]
async fn takes_back_what_it_has_shown() {
    let api = Api::start("round_trip").await;
    let id = id_of(&api.create("owner", "a", &sample()).await);
    let path = format!("/v1/trips/{id}");
    let shown = api.get("owner", &path).await;
    assert_eq!(shown.header("etag"), Some(etag(0).as_str()));
    let compressed = api.request(Method::GET, &path).header("accept-encoding", "gzip");
    let compressed = Api::reply(compressed.header("authorization", "Bearer trip_pat_owner")).await;
    assert_eq!(compressed.header("content-encoding"), Some("gzip"));
    assert_eq!(compressed.header("etag"), Some(etag(0).as_str()));
    let trip = shown.data();
    let mut expected = sample();
    let of_the_trip = trip
        .as_object()
        .unwrap()
        .iter()
        .filter(|(name, _)| expected.get(name.as_str()).is_some());
    let content: Value = Value::Object(of_the_trip.map(|(name, value)| (name.clone(), value.clone())).collect());
    assert_eq!(content, expected);

    // What names nothing is left out, also below the trip.
    assert!(!shown.text.contains("sortOrder") && !shown.text.contains("kindId") && !shown.text.contains("tripId"));
    let replaced = api.change("owner", "b", &id, &etag(0), &trip).await;
    assert_eq!(replaced.data(), json!({ "id": id }));
    assert_eq!(replaced.header("etag"), Some(etag(1).as_str()));
    let again = api.get("owner", &path).await;
    assert_eq!(again.header("etag"), Some(etag(1).as_str()));
    let mut again = again.data();
    for name in ["revision", "updatedAt"] {
        again[name] = trip[name].clone();
    }
    assert_eq!(again, trip);

    // The kinds of a trip that has only begun have English names.
    let id = id_of(&api.create("owner", "c", &beginning()).await);
    let trip = api.get("owner", &format!("/v1/trips/{id}")).await.data();
    assert_eq!(trip["scheduleKinds"][0]["label"], "Planned");
    expected["destinations"] = json!([]);
    let reply = api.create("owner", "d", &expected).await;
    assert_refused(&reply, (400, "VALIDATION_ERROR", "error.invalidInput"));
    api.stop().await;
}

#[tokio::test]
async fn makes_a_change_once() {
    let api = Api::start("replay").await;
    let first = api.create("owner", " key ", &beginning()).await;
    let again = api.create("owner", "key", &beginning()).await;
    assert_eq!((first.status, &first.text), (201, &again.text));
    assert_eq!(again.status, 201);
    assert_eq!(again.header("x-ratelimit-remaining"), Some("18"));
    assert_eq!(api.count("trip_trip").await, 1);
    let mut other = beginning();
    other["title"] = "Osaka".into();
    let conflict = (400, "VALIDATION_ERROR", "error.idempotencyKeyConflict");
    assert_refused(&api.create("owner", "key", &other).await, conflict);
    // Keys belong to a token.
    assert_eq!(api.create("other", "key", &other).await.status, 201);

    let id = id_of(&first);
    let replaced = api.change("owner", "replace", &id, &etag(0), &other).await;
    // The trip is another one by now, but the answer stays the same.
    let again = api.change("owner", "replace", &id, "old", &other).await;
    assert_eq!((again.status, &again.text), (200, &replaced.text));
    assert_eq!(again.header("etag"), Some(etag(1).as_str()));
    let removed = api.change("owner", "remove", &id, &etag(1), &Value::Null).await;
    assert_eq!(removed.data(), json!({ "id": id, "deleted": true }));
    let again = api.change("owner", "remove", &id, &etag(1), &Value::Null).await;
    assert_eq!((again.status, &again.text), (200, &removed.text));
    assert_eq!(api.count("trip_trip").await, 1);

    // A request that failed did not use its key.
    assert_refused(
        &api.create("owner", "retry", &json!({})).await,
        (400, "VALIDATION_ERROR", "error.invalidInput"),
    );
    assert_eq!(api.create("owner", "retry", &beginning()).await.status, 201);

    let body = beginning();
    let replies = join!(
        api.create("owner", "twice", &body),
        api.create("owner", "twice", &body),
        api.create("owner", "twice", &body)
    );
    assert_eq!(replies.0.data(), replies.1.data());
    assert_eq!(replies.1.data(), replies.2.data());
    assert_eq!(api.count("trip_trip").await, 3);

    // Another server may have left a claim behind.
    let unfinished = "UPDATE trip_developer_api_idempotency SET status = 'processing', response = NULL, claimed_at = NOW(3) - INTERVAL";
    api.run(&format!("{unfinished} 9 MINUTE WHERE idempotency_key = 'twice'")).await;
    let waiting = (400, "VALIDATION_ERROR", "error.idempotencyInProgress");
    assert_refused(&api.create("owner", "twice", &beginning()).await, waiting);
    api.run(&format!("{unfinished} 11 MINUTE WHERE idempotency_key = 'twice'")).await;
    assert_eq!(api.create("owner", "twice", &beginning()).await.status, 201);
    assert_eq!(api.count("trip_trip").await, 4);
    api.stop().await;
}

#[tokio::test]
async fn refuses_changes_in_the_order_of_the_original() {
    let api = Api::start("refusals").await;
    let id = id_of(&api.create("owner", "a", &sample()).await);
    let theirs = id_of(&api.create("other", "a", &beginning()).await);
    api.run(&format!(
        "INSERT INTO trip_member (trip_id, user_id, role) VALUES ('{theirs}', 'compare-user-admin', 'editor')"
    ))
    .await;
    let nothing = json!({});
    let invalid = |message| (400, "VALIDATION_ERROR", message);
    let missing = (404, "NOT_FOUND", "error.tripNotFound");
    let stale = (412, "PRECONDITION_FAILED", "error.staleResource");
    let unconditional = (428, "PRECONDITION_REQUIRED", "error.ifMatchRequired");
    for (method, confirmation) in [(Method::PUT, "replace"), (Method::DELETE, "delete")] {
        for (key, confirmation, trip, tag, expected) in [
            ("", "", "a", "", invalid("error.idempotencyKeyRequired")),
            ("b", "", "a", "", invalid("error.confirmationRequired")),
            ("b", "yes", &id, "", invalid("error.confirmationRequired")),
            ("b", confirmation, "a", "", missing),
            ("b", confirmation, &theirs, "", (403, "FORBIDDEN", "error.forbidden")),
            ("b", confirmation, &id, "", unconditional),
            ("b", confirmation, &id, &etag(1), stale),
        ] {
            let headers = [
                ("authorization", "Bearer trip_pat_owner"),
                ("idempotency-key", key),
                ("x-trip-confirm", confirmation),
                ("if-match", tag),
            ];
            let reply = api.send(method.clone(), &format!("/v1/trips/{trip}"), &headers, &nothing).await;
            assert_refused(&reply, expected);
        }
        api.server.state.apps.trip.forget_program_requests();
    }
    assert_refused(
        &api.change("owner", "b", &id, &etag(0), &nothing).await,
        invalid("error.invalidInput"),
    );
    assert_refused(&api.change("other", "b", &id, &etag(0), &sample()).await, missing);
    assert_refused(&api.change("other", "b", &id, &etag(0), &Value::Null).await, missing);

    let authorized = |path: &str| {
        let request = api.request(Method::POST, path).header("authorization", "Bearer trip_pat_owner");
        request.header("idempotency-key", "c")
    };
    for body in ["", "{", "[1,]"] {
        let reply = Api::reply(authorized("/v1/trips").body(body)).await;
        assert_refused(&reply, invalid("error.invalidJson"));
    }
    let large = Api::reply(authorized("/v1/trips").body("x".repeat(1024 * 1024 + 1))).await;
    assert_refused(&large, (413, "PAYLOAD_TOO_LARGE", "error.requestTooLarge"));
    // Nothing of this was stored.
    assert_eq!(api.count("trip_developer_api_idempotency").await, 2);
    assert_eq!(
        api.get("owner", &format!("/v1/trips/{id}")).await.header("etag"),
        Some(etag(0).as_str())
    );

    // Programs may send what a browser would only send from another site.
    let request = authorized("/v1/trips")
        .header("origin", "https://evil.test")
        .header("cookie", "a=1");
    assert_eq!(Api::reply(request.json(&beginning())).await.status, 201);
    api.stop().await;
}

#[tokio::test]
async fn hands_out_tokens_on_the_site() {
    let api = Api::start("issue").await;
    let new = json!({ "label": " My CI ", "scopes": ["trips:read", "trips:write", "trips:read"], "expiresAt": "2036-01-01T23:59:59.000Z" });
    let issued = api.visit(OWNER, Method::POST, "/developer-tokens", &new).await;
    assert_eq!(issued.status, 201);
    let mut issued = issued.data();
    let names: Vec<_> = issued.as_object().unwrap().keys().map(String::as_str).collect();
    let expected = [
        "id",
        "tokenPrefix",
        "tokenLast4",
        "label",
        "scopes",
        "expiresAt",
        "lastUsedAt",
        "revokedAt",
        "createdAt",
        "token",
    ];
    assert_eq!(names, expected);
    let token = issued.as_object_mut().unwrap().remove("token").unwrap();
    let name = token.as_str().unwrap().strip_prefix("trip_pat_").unwrap();
    assert_eq!(issued["tokenPrefix"], format!("trip_pat_{}", &name[..8]));
    assert_eq!(issued["tokenLast4"], name[name.len() - 4..]);
    assert_eq!(
        (&issued["label"], &issued["scopes"]),
        (&json!("My CI"), &json!(["trips:read", "trips:write"]))
    );
    let listed = api.visit(OWNER, Method::GET, "/developer-tokens", &Value::Null).await.data();
    assert_eq!(listed["items"][0], issued);
    assert_eq!(listed["items"].as_array().unwrap().len(), 2);
    assert_eq!(api.get(name, "/v1/trips").await.status, 200);

    let path = format!("/developer-tokens/{}", issued["id"].as_str().unwrap());
    let missing = (404, "NOT_FOUND", "error.apiTokenNotFound");
    assert_refused(&api.visit(OTHER, Method::DELETE, &path, &Value::Null).await, missing);
    assert_eq!(api.get(name, "/v1/trips").await.status, 200);
    let revoked = api.visit(OWNER, Method::DELETE, &path, &Value::Null).await;
    assert_eq!(revoked.data(), json!({ "revoked": true }));
    assert_refused(&api.visit(OWNER, Method::DELETE, &path, &Value::Null).await, missing);
    assert_eq!(api.get(name, "/v1/trips").await.status, 401);

    let tokens = "/developer-tokens";
    for (body, message) in [
        (json!({ "label": "", "scopes": ["trips:read"] }), "error.invalidInput"),
        (json!({ "label": "a", "scopes": ["admin"] }), "error.invalidApiTokenScopes"),
        (
            json!({ "label": "a", "scopes": ["trips:read"], "expiresAt": "2020-01-01T00:00:00Z" }),
            "error.invalidApiTokenExpiry",
        ),
    ] {
        let reply = api.visit(OWNER, Method::POST, tokens, &body).await;
        assert_refused(&reply, (400, "VALIDATION_ERROR", message));
    }
    for method in [Method::GET, Method::POST] {
        let reply = api.send(method, tokens, &[], &Value::Null).await;
        assert_refused(&reply, (401, "UNAUTHORIZED", "error.unauthorized"));
    }
    // Unlike the addresses for programs, this one only listens to the pages of the site.
    let from = |origin: &'static str, format: &'static str| {
        let cookie = api.server.state.auth.session_cookie(OWNER.1);
        let request = api
            .request(Method::POST, tokens)
            .header("origin", origin)
            .header("content-type", format);
        let request = request.header(COOKIE, cookie.to_str().unwrap().split(';').next().unwrap());
        Api::reply(request.body(new.to_string()))
    };
    let reply = from(ORIGIN, "text/plain").await;
    assert_refused(&reply, (400, "VALIDATION_ERROR", "error.invalidInput"));
    assert_eq!(from("https://blog.gumyo.net", "application/json").await.status, 403);
    // A token does not make others.
    assert_refused(&api.get("owner", tokens).await, (401, "UNAUTHORIZED", "error.unauthorized"));
    assert_eq!(
        api.visit(NEWCOMER, Method::GET, tokens, &Value::Null).await.data(),
        json!({ "items": [] })
    );
    let reply = api.visit(NEWCOMER, Method::POST, tokens, &new).await;
    assert_refused(&reply, (403, "PROFILE_REQUIRED", "error.forbidden"));
    api.stop().await;
}

#[tokio::test]
async fn limits_the_tokens_of_a_user() {
    let api = Api::start("token_limit").await;
    // Those that were revoked do not count. The user has one more already.
    for number in 0..18 {
        api.add_token(&format!("old{number}"), OWNER.0, ALL).await;
    }
    api.add_token("revoked", OWNER.0, ALL).await;
    api.run("UPDATE trip_developer_api_token SET revoked_at = NOW(3) WHERE id = 'revoked'")
        .await;
    let new = json!({ "label": "a", "scopes": ["trips:read"] });
    let replies = join!(
        api.visit(OWNER, Method::POST, "/developer-tokens", &new),
        api.visit(OWNER, Method::POST, "/developer-tokens", &new)
    );
    let mut statuses = [replies.0.status, replies.1.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 400]);
    let reply = api.visit(OWNER, Method::POST, "/developer-tokens", &new).await;
    assert_refused(&reply, (400, "VALIDATION_ERROR", "error.apiTokenLimit"));
    assert_eq!(api.visit(OTHER, Method::POST, "/developer-tokens", &new).await.status, 201);
    api.stop().await;
}
