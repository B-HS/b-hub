use std::collections::BTreeMap;

use axum::{
    body::Bytes,
    extract::{FromRequest, Request, State},
    http::HeaderMap,
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AppState,
    access::{Action, Resource},
    error::{AppError, Result},
    extract::{Requester, header, parse_json, read_body},
    logs::{Logs, NewLogEvent, Severity},
    response::Success,
    time::Timestamp,
    trender::{Ingested, SignedHeaders, Trender},
};

const TIMESTAMP: &str = "x-trender-timestamp";
const CONTENT_HASH: &str = "x-trender-content-sha256";
const SIGNATURE: &str = "x-trender-signature";
const MAX_ITEMS: usize = 50;
const MAX_URLS: usize = 200;

/// The body of a request from the collector, or from a program that may store articles. It is not read unless the signature in the headers
/// is valid or the token of the program permits it.
pub struct Signed(Bytes);

fn signed_headers(headers: &HeaderMap) -> SignedHeaders<'_> {
    let text = |name| header(headers, name).unwrap_or_default();
    SignedHeaders {
        timestamp: text(TIMESTAMP),
        content_hash: text(CONTENT_HASH),
        signature: text(SIGNATURE),
    }
}

impl FromRequest<AppState> for Signed {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &AppState) -> Result<Self> {
        // Those who are signed in cannot store articles, whatever their roles are. Only programs are known here already.
        let requester = request.extensions().get::<Requester>();
        if requester.is_some_and(|requester| requester.is_program() && requester.can(Resource::Trender, Action::Write)) {
            return read_body(request, state).await.map(Self);
        }
        let content_hash = state.trender.verify_sender(&signed_headers(request.headers()), Timestamp::now())?;
        let body = read_body(request, state).await?;
        content_hash.check(&body)?;
        Ok(Self(body))
    }
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct Batch {
    #[garde(length(chars, min = 1, max = 64))]
    provider_id: String,
    /// Checked one by one, because a mistake in one of them must not hold back the others.
    items: Vec<Value>,
}

#[derive(Deserialize, Validate)]
struct Listing {
    #[garde(length(min = 1))]
    urls: Vec<String>,
}

#[derive(Serialize)]
pub struct Missing {
    missing: Vec<String>,
}

/// Stores what the collector found at one source.
pub async fn receive(State(trender): State<Trender>, State(logs): State<Logs>, Signed(body): Signed) -> Result<Success<Ingested>> {
    let Batch { provider_id, items } = parse_json(&body)?;
    let count = items.len();
    if count > MAX_ITEMS {
        return Err(AppError::TrenderBatchTooLarge);
    }
    let ingested = trender.ingest(provider_id.clone(), items).await?;
    if !ingested.rejected.is_empty() {
        logs.record_later(rejection(&provider_id, count, &ingested));
    }
    Ok(Success(ingested))
}

/// Tells the collector which articles it still has to download.
pub async fn check(State(trender): State<Trender>, Signed(body): Signed) -> Result<Success<Missing>> {
    let listing: Listing = parse_json(&body)?;
    if listing.urls.len() > MAX_URLS {
        return Err(AppError::TrenderBatchTooLarge);
    }
    let missing = trender.missing_urls(&listing.urls).await?;
    Ok(Success(Missing { missing }))
}

/// The request succeeds, so this is the only trace of the articles that are missing.
fn rejection(provider_id: &str, count: usize, ingested: &Ingested) -> NewLogEvent {
    let mut fields: BTreeMap<&str, u32> = BTreeMap::new();
    for rejected in &ingested.rejected {
        *fields.entry(rejected.field.into()).or_default() += 1;
    }
    NewLogEvent {
        service: "b-hub-trender".to_owned(),
        error_code: "TRENDER_ITEMS_REJECTED".to_owned(),
        error_description: Some(format!("수집한 항목 {count}개 중 {}개를 거절했습니다", ingested.rejected.len())),
        severity: Severity::Warn as i16,
        source: Some("server".to_owned()),
        details: Some(json!({ "providerId": provider_id, "fields": fields })),
        ..NewLogEvent::default()
    }
}

#[cfg(test)]
mod tests {
    use std::{pin::pin, time::Duration};

    use axum::http::{HeaderName, HeaderValue, StatusCode, header::CACHE_CONTROL};
    use chrono::TimeDelta;
    use futures_util::future::join_all;
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::{Digest, Sha256};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpStream,
        time::{sleep, timeout},
    };

    use super::*;
    use crate::testing::{Actor, Answer, TestServer, WEBHOOK_SECRET};

    const INGEST: &str = "/api/trender/ingest";
    const CHECK: &str = "/api/trender/ingest/check";

    /// Signs a body as the collector does.
    fn signed_at(sent_at: Timestamp, secret: &str, body: &[u8]) -> HeaderMap {
        let timestamp = sent_at.millis().to_string();
        let content_hash = hex::encode(Sha256::digest(body));
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{timestamp}.{content_hash}").as_bytes());
        let signature = hex::encode(mac.finalize().into_bytes());
        [(TIMESTAMP, timestamp), (CONTENT_HASH, content_hash), (SIGNATURE, signature)]
            .map(|(name, value)| (HeaderName::from_static(name), value.try_into().unwrap()))
            .into_iter()
            .collect()
    }

    fn signed(body: &[u8]) -> HeaderMap {
        signed_at(Timestamp::now(), WEBHOOK_SECRET, body)
    }

    async fn deliver(server: &TestServer, path: &str, body: impl Into<Vec<u8>>) -> Answer {
        let body = body.into();
        server.post(path, signed(&body), body).await
    }

    async fn ingest(server: &TestServer, provider_id: &str, items: impl Serialize) -> Answer {
        let batch = json!({ "providerId": provider_id, "items": items });
        deliver(server, INGEST, batch.to_string()).await
    }

    fn item(url: &str) -> Value {
        json!({ "url": url, "titleOriginal": "제목", "lang": "ko" })
    }

    fn items(site: &str, numbers: std::ops::Range<u32>) -> Vec<Value> {
        numbers
            .map(|number| item(&format!("https://{site}.example.test/{number}")))
            .collect()
    }

    /// Everything that a request from the collector can change.
    async fn stored(server: &TestServer) -> (String, String) {
        let articles = sqlx::query!("SELECT * FROM trender_articles ORDER BY id");
        let sources = sqlx::query!("SELECT * FROM trender_sources ORDER BY id");
        let articles = articles.fetch_all(&server.database).await.unwrap();
        let sources = sources.fetch_all(&server.database).await.unwrap();
        (format!("{articles:?}"), format!("{sources:?}"))
    }

    async fn article_count(server: &TestServer) -> i64 {
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM trender_articles");
        count.fetch_one(&server.database).await.unwrap()
    }

    async fn last_received_at(server: &TestServer, provider_id: &str) -> Option<Timestamp> {
        let received = sqlx::query_scalar!(
            r#"SELECT last_received_at AS "at: Timestamp" FROM trender_sources WHERE provider_key = ?"#,
            provider_id
        );
        received.fetch_one(&server.database).await.unwrap()
    }

    #[tokio::test]
    async fn accepts_only_what_the_collector_has_signed() {
        let server = TestServer::start("ingest_signatures").await;
        for (path, body) in [
            (INGEST, json!({ "providerId": "sample-news", "items": items("signed", 0..1) })),
            (CHECK, json!({ "urls": ["https://signed.example.test/0"] })),
        ] {
            let before = stored(&server).await;
            let body = body.to_string().into_bytes();
            let now = Timestamp::now();
            let sent = |difference| signed_at(now + difference, WEBHOOK_SECRET, &body);
            let without = |name: &str| {
                let mut headers = signed(&body);
                headers.remove(name);
                headers
            };
            let with = |name: &'static str, value: &'static str| {
                let mut headers = signed(&body);
                headers.insert(name, HeaderValue::from_static(value));
                headers
            };
            for (case, headers) in [
                ("no headers", HeaderMap::new()),
                ("no timestamp", without(TIMESTAMP)),
                ("no hash", without(CONTENT_HASH)),
                ("no signature", without(SIGNATURE)),
                ("another timestamp", with(TIMESTAMP, "1798156800000")),
                ("a malformed hash", with(CONTENT_HASH, "a")),
                ("a malformed signature", with(SIGNATURE, "a")),
                ("another body", signed(b"{}")),
                ("another secret", signed_at(now, "another-secret", &body)),
                ("an old request", sent(TimeDelta::seconds(-301))),
                ("a request from the future", sent(TimeDelta::seconds(310))),
            ] {
                let answer = server.post(path, headers, body.clone()).await;
                assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{path}: {case}");
                assert_eq!(answer.body["error"]["code"], "TRENDER_SIGNATURE_INVALID", "{path}: {case}");
                assert!(answer.body.get("data").is_none(), "{path}: {case}");
            }
            // Nobody else gets in, whatever they may do elsewhere. Reading is not an option either.
            let answer = server.request(reqwest::Method::POST, Actor::Admin, path).await;
            assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(answer.body["error"]["code"], "TRENDER_SIGNATURE_INVALID", "{path}");
            let answer = server.get(Actor::Admin, path).await;
            assert_eq!(answer.status, StatusCode::METHOD_NOT_ALLOWED, "{path}");
            assert_eq!(stored(&server).await, before, "{path}");

            for difference in [TimeDelta::seconds(-290), TimeDelta::seconds(290)] {
                let answer = server.post(path, sent(difference), body.clone()).await;
                assert_eq!(answer.status, StatusCode::OK, "{path}: {difference}");
            }
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_everything_without_a_secret() {
        let server = TestServer::start_with("ingest_unconfigured", None).await;
        let before = stored(&server).await;
        let body = json!({ "providerId": "sample-news", "items": [] }).to_string().into_bytes();
        for path in [INGEST, CHECK] {
            for headers in [HeaderMap::new(), signed(&body), signed_at(Timestamp::now(), "", &body)] {
                let answer = server.post(path, headers, body.clone()).await;
                assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
                assert_eq!(answer.body["error"]["code"], "SERVICE_NOT_CONFIGURED", "{path}");
            }
        }
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }

    /// The server asks for the body with `100 Continue` when it starts to read it.
    #[tokio::test]
    async fn asks_for_the_body_only_after_checking_the_signature() {
        let server = TestServer::start("ingest_order").await;
        let body = b"{}";
        for (headers, expected) in [
            (HeaderMap::new(), "HTTP/1.1 401 Unauthorized"),
            (signed_at(Timestamp::now(), "another-secret", body), "HTTP/1.1 401 Unauthorized"),
            (signed(body), "HTTP/1.1 100 Continue"),
        ] {
            for path in [INGEST, CHECK] {
                let mut lines = vec![
                    format!("POST {path} HTTP/1.1"),
                    "Host: localhost".to_owned(),
                    "Content-Length: 5000000".to_owned(),
                    "Expect: 100-continue".to_owned(),
                ];
                lines.extend(headers.iter().map(|(name, value)| format!("{name}: {}", value.to_str().unwrap())));
                let head = lines.join("\r\n") + "\r\n\r\n";
                let mut connection = TcpStream::connect(server.address).await.unwrap();
                connection.write_all(head.as_bytes()).await.unwrap();
                let answer = BufReader::new(connection).lines().next_line().await.unwrap().unwrap();
                assert_eq!(answer, expected, "{path}");
            }
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_new_articles_once() {
        let server = TestServer::start("ingest_articles").await;
        let count = article_count(&server).await;
        let started_at = Timestamp::now();
        let batch = json!([
            {
                "url": "https://new.example.test/b",
                "titleOriginal": " A &amp; B ",
                "lang": "en",
                "publishedAt": "2026-12-01T09:00:00.5+09:00",
                "contentOriginal": "<p>본문 𠮷</p><script>alert(1)</script>",
                "author": "ignored",
            },
            { "url": " https://new.example.test/a\n", "titleOriginal": "가".repeat(513), "lang": "ko", "publishedAt": null },
        ]);
        let answer = ingest(&server, "sample-openai", &batch).await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[CACHE_CONTROL], "public, max-age=0, must-revalidate");
        assert_eq!(
            answer.body,
            json!({ "success": true, "data": { "inserted": 2, "skipped": 0, "rejected": [] } })
        );

        let articles = sqlx::query!(
            r#"SELECT source_id, url, lang, title_original, title_translated_ko, content_original,
                      published_at AS "published_at: Timestamp", fetched_at AS "fetched_at: Timestamp", sort_at AS "sort_at: Timestamp"
               FROM trender_articles WHERE url LIKE 'https://new.example.test/%' ORDER BY url"#
        );
        let [first, second] = articles.fetch_all(&server.database).await.unwrap().try_into().unwrap();
        assert_eq!(
            (first.source_id, first.lang.as_str(), first.title_original),
            (6, "ko", "가".repeat(512))
        );
        assert_eq!(
            (first.title_translated_ko, first.content_original, first.published_at),
            (None, None, None)
        );
        assert_eq!(first.sort_at, first.fetched_at);
        assert_eq!((second.lang.as_str(), second.title_original.as_str()), ("en", "A &amp; B"));
        assert_eq!(second.content_original.unwrap(), "<p>본문 𠮷</p><script>alert(1)</script>");
        assert_eq!(second.published_at.unwrap().to_string(), "2026-12-01T00:00:00.500Z");
        assert_eq!(second.sort_at, second.published_at.unwrap());
        assert_eq!(second.fetched_at, first.fetched_at);
        assert!((started_at..=Timestamp::now()).contains(&first.fetched_at));
        assert_eq!(last_received_at(&server, "sample-openai").await, Some(first.fetched_at));
        let untouched = "2026-11-20T03:00:00Z".parse().unwrap();
        assert_eq!(last_received_at(&server, "sample-news").await, Some(untouched));

        // Readers see them right away.
        let list = server.get(Actor::Nobody, "/api/trender/articles?vendor=openai&limit=1").await;
        assert_eq!(list.body["data"]["articles"][0]["title"], "가".repeat(512));
        let summary = server.get(Actor::Nobody, "/api/trender/summary").await;
        assert_eq!(summary.body["data"]["lastFetchedAt"], first.fetched_at.to_string());

        // Delivering an address again changes nothing about its article, even when another source does so.
        let (before, _) = stored(&server).await;
        let mut changed = batch.clone();
        changed[0]["titleOriginal"] = "다른 제목".into();
        for (provider_id, items) in [("sample-openai", &batch), ("sample-openai", &changed), ("sample-news", &batch)] {
            let answer = ingest(&server, provider_id, items).await;
            assert_eq!(answer.status, StatusCode::OK);
            assert_eq!(answer.body["data"], json!({ "inserted": 0, "skipped": 2, "rejected": [] }));
        }
        assert_eq!(stored(&server).await.0, before);
        assert_eq!(article_count(&server).await, count + 2);
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_repeated_addresses_once() {
        let server = TestServer::start("ingest_repeats").await;
        let mut repeated = item("https://same.example.test/a");
        repeated["titleOriginal"] = "두 번째".into();
        let batch = [
            item("https://same.example.test/a"),
            repeated,
            item(" https://same.example.test/a "),
            item("https://same.example.test/A"),
        ];
        let answer = ingest(&server, "sample-news", batch).await;
        assert_eq!(answer.body["data"], json!({ "inserted": 2, "skipped": 2, "rejected": [] }));
        let articles = sqlx::query!("SELECT url, title_original FROM trender_articles WHERE url LIKE 'https://same.%' ORDER BY url");
        let articles = articles.fetch_all(&server.database).await.unwrap();
        let articles: Vec<_> = articles.iter().map(|article| (&*article.url, &*article.title_original)).collect();
        assert_eq!(
            articles,
            [("https://same.example.test/A", "제목"), ("https://same.example.test/a", "제목")]
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_the_rest_when_items_are_rejected() {
        let server = TestServer::start("ingest_rejections").await;
        let count = article_count(&server).await;
        let with = |path: &str, field: &str, value: Value| {
            let mut item = item(&format!("https://mixed.example.test/{path}"));
            item[field] = value;
            item
        };
        let tomorrow = Timestamp::now() + TimeDelta::hours(9);
        let batch = [
            item("https://mixed.example.test/first"),
            with("zone", "publishedAt", "2026-12-01T00:00:00".into()),
            with("lead", "publishedAt", tomorrow.to_string().into()),
            item("javascript:alert('secret')"),
            json!("text"),
            with("lang", "lang", "fr".into()),
            with("title", "titleOriginal", "".into()),
            with("large", "contentOriginal", "a".repeat(1024 * 1024 + 1).into()),
            item("https://news.example.test/1"),
            item("https://mixed.example.test/last"),
        ];
        let answer = ingest(&server, "sample-silent", batch).await;
        assert_eq!(answer.status, StatusCode::OK);
        let rejected = json!([
            { "index": 1, "field": "publishedAt" },
            { "index": 2, "field": "publishedAt" },
            { "index": 3, "field": "url" },
            { "index": 4, "field": "item" },
            { "index": 5, "field": "lang" },
            { "index": 6, "field": "titleOriginal" },
            { "index": 7, "field": "contentOriginal" },
        ]);
        assert_eq!(answer.body["data"], json!({ "inserted": 2, "skipped": 1, "rejected": rejected }));
        assert_eq!(article_count(&server).await, count + 2);
        assert!(last_received_at(&server, "sample-silent").await.is_some());

        server.settle().await;
        let events = sqlx::query!(
            r#"SELECT service, severity, error_description, details AS "details!: Value"
               FROM log_events WHERE error_code = 'TRENDER_ITEMS_REJECTED'"#
        );
        let [event] = events.fetch_all(&server.database).await.unwrap().try_into().unwrap();
        assert_eq!((event.service.as_str(), event.severity), ("b-hub-trender", Severity::Warn as i16));
        assert_eq!(event.error_description.unwrap(), "수집한 항목 10개 중 7개를 거절했습니다");
        let fields = json!({ "contentOriginal": 1, "item": 1, "lang": 1, "publishedAt": 2, "titleOriginal": 1, "url": 1 });
        assert_eq!(event.details, json!({ "providerId": "sample-silent", "fields": fields }));
        server.stop().await;
    }

    #[tokio::test]
    async fn notices_when_nothing_of_a_source_can_be_stored() {
        let server = TestServer::start("ingest_silence").await;
        let (articles, _) = stored(&server).await;
        assert_eq!(last_received_at(&server, "sample-silent").await, None);

        let answer = ingest(&server, "sample-silent", [json!(1), item("ftp://example.test")]).await;
        assert_eq!(answer.status, StatusCode::OK);
        let rejected = json!([{ "index": 0, "field": "item" }, { "index": 1, "field": "url" }]);
        assert_eq!(answer.body["data"], json!({ "inserted": 0, "skipped": 0, "rejected": rejected }));
        assert_eq!(last_received_at(&server, "sample-silent").await, None);

        // Known articles and no articles at all are both signs that the source is still read.
        for batch in [vec![], vec![item("https://news.example.test/1")]] {
            let before = last_received_at(&server, "sample-silent").await;
            let answer = ingest(&server, "sample-silent", &batch).await;
            assert_eq!(answer.status, StatusCode::OK);
            assert_eq!(
                answer.body["data"],
                json!({ "inserted": 0, "skipped": batch.len(), "rejected": [] })
            );
            assert!(last_received_at(&server, "sample-silent").await > before);
        }
        assert_eq!(stored(&server).await.0, articles);

        let status = server.get(Actor::Operator, "/api/trender/sources/status").await;
        assert_eq!(status.body["data"][5]["providerId"], "sample-silent");
        server.settle().await;
        let warnings = sqlx::query_scalar!("SELECT COUNT(*) FROM log_events WHERE error_code = 'TRENDER_ITEMS_REJECTED'");
        assert_eq!(warnings.fetch_one(&server.database).await.unwrap(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_nothing_of_a_refused_request() {
        let server = TestServer::start("ingest_refusals").await;
        let before = stored(&server).await;
        let batch = |provider_id: Value, items: Value| json!({ "providerId": provider_id, "items": items }).to_string();
        let one = json!(items("refused", 0..1));
        let addresses = |count| json!({ "urls": vec!["https://refused.example.test/0"; count] }).to_string();
        let malformed = (StatusCode::BAD_REQUEST, "VALIDATION_ERROR");
        let unknown = (StatusCode::NOT_FOUND, "TRENDER_PROVIDER_NOT_FOUND");
        let too_many = (StatusCode::PAYLOAD_TOO_LARGE, "TRENDER_BATCH_TOO_LARGE");
        let too_large = (StatusCode::PAYLOAD_TOO_LARGE, "PAYLOAD_TOO_LARGE");
        for (path, body, (status, code)) in [
            (INGEST, String::new(), malformed),
            (INGEST, "{".to_owned(), malformed),
            // Half of a character, which is what JavaScript leaves behind when it cuts a text there.
            (
                INGEST,
                batch(json!("sample-news"), json!(["half"])).replace("half", "\\ud83d"),
                malformed,
            ),
            (INGEST, "[]".to_owned(), malformed),
            (INGEST, json!(["sample-news", one]).to_string(), malformed),
            (INGEST, json!({ "items": one }).to_string(), malformed),
            (INGEST, json!({ "providerId": "sample-news" }).to_string(), malformed),
            (INGEST, batch(json!(null), one.clone()), malformed),
            (INGEST, batch(json!(1), one.clone()), malformed),
            (INGEST, batch(json!(""), one.clone()), malformed),
            (INGEST, batch(json!("a".repeat(65)), one.clone()), malformed),
            (INGEST, batch(json!("sample-news"), json!(null)), malformed),
            (INGEST, batch(json!("sample-news"), one[0].clone()), malformed),
            (INGEST, batch(json!("a".repeat(64)), one.clone()), unknown),
            (INGEST, batch(json!("unknown"), json!([])), unknown),
            (INGEST, batch(json!("sample-news "), one.clone()), unknown),
            (INGEST, batch(json!("https://archive.example.test/feed"), one), unknown),
            (INGEST, batch(json!("sample-news"), json!(items("refused", 0..51))), too_many),
            (INGEST, batch(json!("sample-news"), json!(vec![1; 51])), too_many),
            (INGEST, " ".repeat(5 * 1024 * 1024 + 1), too_large),
            (CHECK, String::new(), malformed),
            (CHECK, "[]".to_owned(), malformed),
            (CHECK, "{}".to_owned(), malformed),
            (CHECK, json!({ "urls": "https://refused.example.test/0" }).to_string(), malformed),
            (CHECK, json!({ "urls": [1] }).to_string(), malformed),
            (CHECK, addresses(0), malformed),
            (CHECK, addresses(201), too_many),
            (CHECK, " ".repeat(5 * 1024 * 1024 + 1), too_large),
        ] {
            let answer = deliver(&server, path, body.clone()).await;
            assert_eq!(answer.status, status, "{path} {body:.80}");
            assert_eq!(answer.body["success"], false, "{path} {body:.80}");
            assert_eq!(answer.body["error"]["code"], code, "{path} {body:.80}");
            assert!(answer.body.get("data").is_none(), "{path} {body:.80}");
        }
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }

    #[tokio::test]
    async fn accepts_the_largest_requests() {
        let server = TestServer::start("ingest_limits").await;
        let answer = ingest(&server, "sample-news", items("many", 0..50)).await;
        assert_eq!(answer.body["data"], json!({ "inserted": 50, "skipped": 0, "rejected": [] }));
        // Readers who do not say how many articles they want get a part of them.
        let list = server.get(Actor::Nobody, "/api/trender/articles?lang=ko").await;
        assert_eq!(list.body["data"]["articles"].as_array().unwrap().len(), 20);

        let mut large = items("large", 0..4);
        for item in &mut large {
            item["contentOriginal"] = "a".repeat(1024 * 1024).into();
        }
        let mut body = json!({ "providerId": "sample-news", "items": large }).to_string();
        body += &" ".repeat(5 * 1024 * 1024 - body.len());
        let answer = deliver(&server, INGEST, body).await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.body["data"], json!({ "inserted": 4, "skipped": 0, "rejected": [] }));
        let sizes = sqlx::query_scalar!("SELECT LENGTH(content_original) FROM trender_articles WHERE url LIKE 'https://large.%'");
        assert_eq!(sizes.fetch_all(&server.database).await.unwrap(), [Some(1024 * 1024); 4]);
        server.stop().await;
    }

    #[tokio::test]
    async fn receives_many_requests_at_once() {
        let server = TestServer::start("ingest_races").await;
        for round in 0..20 {
            let count = article_count(&server).await;
            let site = format!("round-{round}");
            // Two requests of one source without a common article, and others that share many and disagree on the order.
            let mut requests = vec![
                ("sample-news", items(&site, 0..50)),
                ("sample-news", items(&site, 50..100)),
                ("sample-topic", items(&site, 25..75)),
                ("sample-openai", items(&site, 60..110)),
                ("sample-silent", items(&site, 25..75)),
            ];
            for (_, items) in &mut requests[2..4] {
                items.reverse();
            }
            let answers = join_all(
                requests
                    .into_iter()
                    .map(async |(provider_id, items)| ingest(&server, provider_id, items).await),
            )
            .await;
            let mut inserted = 0;
            for answer in answers {
                assert_eq!(answer.status, StatusCode::OK, "{round}");
                let data = &answer.body["data"];
                assert_eq!(
                    data["inserted"].as_i64().unwrap() + data["skipped"].as_i64().unwrap(),
                    50,
                    "{round}"
                );
                inserted += data["inserted"].as_i64().unwrap();
            }
            assert_eq!(inserted, 110, "{round}");
            assert_eq!(article_count(&server).await, count + 110, "{round}");
        }
        server.stop().await;
    }

    /// Returns as soon as a statement of the server waits for another transaction.
    async fn waits_for_a_lock(server: &TestServer) {
        loop {
            let waiting = sqlx::query_scalar!(
                "SELECT COUNT(*) FROM performance_schema.data_locks WHERE OBJECT_SCHEMA = DATABASE() AND LOCK_STATUS = 'WAITING'"
            );
            if waiting.fetch_one(&server.database).await.unwrap() > 0 {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn finishes_what_it_stores_when_the_collector_hangs_up() {
        let server = TestServer::start("ingest_hangup").await;
        let count = article_count(&server).await;
        let received_at = last_received_at(&server, "sample-news").await;
        let batch = items("shared", 0..50);
        let mut blocker = server.database.begin().await.unwrap();
        sqlx::query!("SELECT id FROM trender_sources WHERE provider_key = 'sample-news' FOR UPDATE")
            .fetch_one(&mut *blocker)
            .await
            .unwrap();
        tokio::select! {
            answer = ingest(&server, "sample-news", &batch) => panic!("answered with {}", answer.status),
            () = waits_for_a_lock(&server) => {}
        }

        // The same articles from another source have to wait until the first request is done.
        let answer = {
            let mut next = pin!(ingest(&server, "sample-topic", &batch));
            assert!(timeout(Duration::from_millis(500), &mut next).await.is_err());
            blocker.rollback().await.unwrap();
            next.await
        };
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.body["data"], json!({ "inserted": 0, "skipped": 50, "rejected": [] }));
        assert_eq!(article_count(&server).await, count + 50);
        assert!(last_received_at(&server, "sample-news").await > received_at);
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_nothing_when_the_source_is_deleted_meanwhile() {
        let server = TestServer::start("ingest_deletion").await;
        let count = article_count(&server).await;
        let mut deletion = server.database.begin().await.unwrap();
        sqlx::query!("DELETE FROM trender_sources WHERE provider_key = 'sample-silent'")
            .execute(&mut *deletion)
            .await
            .unwrap();
        let answer = {
            let mut request = pin!(ingest(&server, "sample-silent", items("late", 0..1)));
            tokio::select! {
                answer = &mut request => panic!("answered with {}", answer.status),
                () = waits_for_a_lock(&server) => {}
            }
            deletion.commit().await.unwrap();
            request.await
        };
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.body);
        assert_eq!(answer.body["error"]["code"], "TRENDER_PROVIDER_NOT_FOUND");
        assert_eq!(article_count(&server).await, count);
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_which_articles_are_missing() {
        let server = TestServer::start("ingest_check").await;
        let before = stored(&server).await;
        let urls = json!([
            "https://news.example.test/z",
            "https://news.example.test/1",
            " https://news.example.test/a\n",
            "https://news.example.test/z",
            "https://NEWS.example.test/1",
            " https://news.example.test/2 ",
            "https://news.example.test/a",
            "x' OR '1' = '1",
        ]);
        let answer = deliver(&server, CHECK, json!({ "urls": urls }).to_string()).await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[CACHE_CONTROL], "public, max-age=0, must-revalidate");
        let missing = json!([
            "https://news.example.test/z",
            "https://news.example.test/a",
            "https://NEWS.example.test/1",
            "x' OR '1' = '1",
        ]);
        assert_eq!(answer.body, json!({ "success": true, "data": { "missing": missing } }));

        let urls: Vec<_> = (0..200).map(|number| format!("https://news.example.test/{number}")).collect();
        let answer = deliver(&server, CHECK, json!({ "urls": urls }).to_string()).await;
        assert_eq!(answer.status, StatusCode::OK);
        let missing: Vec<_> = urls
            .iter()
            .filter(|url| ![1, 2, 3, 5, 6, 16].iter().any(|id| url.ends_with(&format!("/{id}"))))
            .collect();
        assert_eq!(answer.body["data"]["missing"], json!(missing));
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }
}
