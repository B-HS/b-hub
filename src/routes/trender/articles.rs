use std::sync::Arc;

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
};

use crate::{
    error::Result,
    extract::{ForwardedFor, Id, ValidQuery},
    rate_limit::{RateLimits, client_key},
    response::Success,
    time::Timestamp,
    trender::{ArticleDetail, ArticleFilter, ArticlePage, Summary, Trender},
};

const SEARCH_PATH: &str = "trender:search";

/// Searching reads every article of a language, so clients may only do it every now and then.
pub async fn limit_searches(
    State(limits): State<Arc<RateLimits>>,
    ValidQuery(filter): ValidQuery<ArticleFilter>,
    client: ForwardedFor,
    request: Request,
    next: Next,
) -> Response {
    if filter.keyword().is_none() {
        return next.run(request).await;
    }
    let usage = limits
        .trender_search
        .count(&format!("{}:{SEARCH_PATH}", client_key(client.address())));
    usage.enforce(request, next).await
}

pub async fn list(State(trender): State<Trender>, ValidQuery(filter): ValidQuery<ArticleFilter>) -> Result<Success<ArticlePage>> {
    Ok(Success(trender.articles(&filter, Timestamp::now()).await?))
}

pub async fn show(State(trender): State<Trender>, Id(id): Id<i64>) -> Result<Success<ArticleDetail>> {
    trender.article(id).await.map(Success)
}

pub async fn summary(State(trender): State<Trender>) -> Result<Success<Summary>> {
    Ok(Success(trender.summary().await?))
}

#[cfg(test)]
mod tests {
    use axum::http::{StatusCode, header::CACHE_CONTROL};
    use serde_json::{Value, json};

    use crate::testing::{Actor, Answer, TestServer};

    async fn list(server: &TestServer, query: &str) -> Answer {
        server.get(Actor::Nobody, &format!("/api/trender/articles?{query}")).await
    }

    async fn listed_ids(server: &TestServer, query: &str) -> Vec<i64> {
        let answer = list(server, query).await;
        assert_eq!(answer.status, StatusCode::OK, "{query}");
        ids(&answer.body)
    }

    fn ids(body: &Value) -> Vec<i64> {
        let articles = body["data"]["articles"].as_array().unwrap();
        articles.iter().map(|article| article["id"].as_i64().unwrap()).collect()
    }

    #[tokio::test]
    async fn lists_articles_that_meet_all_conditions() {
        let server = TestServer::start("article_list").await;
        let answer = list(&server, "lang=ja").await;
        assert_eq!(answer.headers[CACHE_CONTROL], "public, max-age=0, must-revalidate");
        let article = |id: i64, title: &str, published_at: &str| json!({ "id": id, "lang": "ja", "title": title, "sourceValue": "zenn:topic:sample", "vendor": null, "publishedAt": published_at });
        let articles = [
            article(9, "もう一つの記事", "2026-11-07T00:00:00.000Z"),
            article(8, "サンプル記事", "2026-11-06T00:00:00.000Z"),
        ];
        assert_eq!(
            answer.body,
            json!({ "success": true, "data": { "articles": articles, "nextCursor": null } })
        );
        let answer = list(&server, "lang=ko&limit=4").await;
        assert_eq!(answer.body["data"]["articles"][3]["id"], 5);
        assert_eq!(answer.body["data"]["articles"][3]["publishedAt"], Value::Null);
        let answer = list(&server, "vendor=openai").await;
        assert_eq!(answer.body["data"]["articles"][1]["vendor"], "openai");

        for (query, expected) in [
            ("lang=ko", [16, 7, 6, 5, 4, 3, 2, 1].as_slice()),
            ("lang=ko&vendor=none", &[16, 7, 6, 5, 4, 3, 2, 1]),
            ("lang=en", &[10]),
            ("lang=ko&sourceIds=2", &[7, 4]),
            ("lang=ko&sourceIds=2,%201,99", &[16, 7, 6, 5, 4, 3, 2, 1]),
            ("lang=ko&sourceIds=3", &[]),
            ("lang=ko&sourceIds=6", &[]),
            ("vendor=google", &[15, 12, 11]),
            ("vendor=google&lang=ko", &[]),
            ("vendor=google&sourceIds=4", &[15, 11]),
            ("vendor=google&sourceIds=1", &[]),
            ("vendor=openai", &[14, 13]),
            ("vendor=openai&lang=ko", &[14]),
            ("vendor=naver", &[]),
            ("lang=ko&period=3d", &[16]),
            ("vendor=openai&period=3d", &[]),
            ("vendor=openai&period=7d", &[14]),
        ] {
            assert_eq!(listed_ids(&server, query).await, expected, "{query}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn treats_empty_parameters_as_missing() {
        let server = TestServer::start("article_empty_parameters").await;
        let bare = list(&server, "lang=ko").await;
        let with_empty = list(&server, "lang=ko&vendor=&period=&sourceIds=&q=&limit=&cursor=").await;
        assert_eq!(with_empty.status, StatusCode::OK);
        assert_eq!(with_empty.body, bare.body);
        assert_eq!(listed_ids(&server, "vendor=openai&lang=").await, [14, 13]);
        server.stop().await;
    }

    #[tokio::test]
    async fn rejects_invalid_parameters() {
        let server = TestServer::start("article_invalid_parameters").await;
        let long_text = "가".repeat(100);
        let many_sources = vec!["1"; 200].join(",");
        assert_eq!(listed_ids(&server, &format!("lang=ko&q={long_text}")).await, [] as [i64; 0]);
        assert_eq!(
            listed_ids(&server, &format!("lang=ko&limit=50&sourceIds={many_sources}"))
                .await
                .len(),
            6
        );
        // The latest and the earliest cursors that dates can be compared with.
        assert_eq!(listed_ids(&server, "lang=ko&cursor=253402300799999_1").await.len(), 8);
        assert_eq!(listed_ids(&server, "lang=ko&cursor=-30610224000000_1").await, [] as [i64; 0]);

        for query in [
            "",
            "lang=",
            "vendor=none",
            "vendor=none&lang=",
            "vendor=&lang=",
            "lang=fr",
            "lang=KO",
            "lang=ko&lang=en",
            "lang=ko&vendor=meta",
            "lang=ko&vendor=OpenAI",
            "lang=ko&period=1d",
            "lang=ko&sourceIds=a",
            "lang=ko&sourceIds=1.5",
            &format!("lang=ko&sourceIds={many_sources},1"),
            &format!("lang=ko&q={long_text}가"),
            "lang=ko&limit=0",
            "lang=ko&limit=51",
            "lang=ko&limit=256",
            "lang=ko&limit=-1",
            "lang=ko&cursor=1",
            "lang=ko&cursor=a_1",
            "lang=ko&cursor=253402300800000_1",
            "lang=ko&cursor=-30610224000001_1",
        ] {
            let answer = list(&server, query).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{query}");
            assert_eq!(answer.body["error"]["code"], "VALIDATION_ERROR", "{query}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn continues_after_the_last_article_of_a_page() {
        let server = TestServer::start("article_pages").await;
        // Three of the articles have the same time, and pages of 1, 2, 4 and 8 are all full.
        for (filter, expected) in [("lang=ko", [16, 7, 6, 5, 4, 3, 2, 1].as_slice()), ("vendor=google", &[15, 12, 11])] {
            for limit in 1..=9 {
                let mut listed = Vec::new();
                let mut cursor = String::new();
                loop {
                    let answer = list(&server, &format!("{filter}&limit={limit}&cursor={cursor}")).await;
                    assert_eq!(answer.status, StatusCode::OK);
                    let page = ids(&answer.body);
                    let is_last = listed.len() + page.len() == expected.len();
                    assert_eq!(page.len(), limit.min(expected.len() - listed.len()), "{filter}, {limit}");
                    listed.extend(page);
                    let next = &answer.body["data"]["nextCursor"];
                    assert_eq!(next.is_null(), is_last, "{filter}, {limit}");
                    let Some(next) = next.as_str() else { break };
                    next.clone_into(&mut cursor);
                }
                assert_eq!(listed, expected, "{filter}, {limit}");
            }
        }

        let first = list(&server, "lang=ko&limit=4").await;
        assert_eq!(first.body["data"]["nextCursor"], "1793664000500_5");
        sqlx::query!(
            "INSERT INTO trender_articles (source_id, url, lang, title_original, sort_at) VALUES (1, 'https://news.example.test/new', 'ko', '새 기사', NOW(3))"
        )
        .execute(&server.database)
        .await
        .unwrap();
        assert_eq!(listed_ids(&server, "lang=ko&cursor=1793664000500_5").await, [4, 3, 2, 1]);
        server.stop().await;
    }

    #[tokio::test]
    async fn searches_titles_and_their_translations() {
        let server = TestServer::start("article_search").await;
        for (query, expected) in [
            ("lang=ko&q=100%25", [6].as_slice()),
            ("lang=ko&q=snake_case", &[6]),
            ("lang=ko&q=SNAKE", &[7, 6]),
            ("lang=ko&q=%5C", &[]),
            ("lang=ko&q=%20%EC%8B%9C%EA%B0%81%20", &[5, 4, 3, 2]),
            ("lang=ja&q=번역으로만", &[8]),
            ("lang=ko&q=번역으로만", &[]),
            ("vendor=openai&q=모델", &[14]),
            ("lang=ko&q=본문", &[]),
        ] {
            assert_eq!(listed_ids(&server, query).await, expected, "{query}");
        }
        let first = list(&server, "lang=ko&q=시각&limit=3").await;
        let cursor = first.body["data"]["nextCursor"].as_str().unwrap();
        assert_eq!(listed_ids(&server, &format!("lang=ko&q=시각&limit=3&cursor={cursor}")).await, [2]);
        server.stop().await;
    }

    #[tokio::test]
    async fn limits_how_often_each_client_searches() {
        let server = TestServer::start("article_search_limit").await;
        let search = "/api/trender/articles?lang=ko&q=x";
        for left in (0..30).rev() {
            let answer = server.get_from("192.0.2.1", search).await;
            assert_eq!(answer.status, StatusCode::OK, "{left}");
            assert_eq!(answer.headers["x-ratelimit-remaining"], left.to_string());
        }
        let answer = server.get_from("192.0.2.1", search).await;
        assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(answer.body["error"]["code"], "RATE_LIMIT_EXCEEDED");

        assert_eq!(server.get_from("192.0.2.2", search).await.status, StatusCode::OK);
        for query in ["lang=ko", "lang=ko&q=", "lang=ko&q=%20"] {
            let answer = server.get_from("192.0.2.1", &format!("/api/trender/articles?{query}")).await;
            assert_eq!(answer.status, StatusCode::OK, "{query}");
            assert!(!answer.headers.contains_key("x-ratelimit-limit"), "{query}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_articles_as_they_were_received() {
        let server = TestServer::start("article_detail").await;
        let answer = server.get(Actor::Nobody, "/api/trender/articles/1").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[CACHE_CONTROL], "public, max-age=0, must-revalidate");
        let article = json!({
            "id": 1,
            "lang": "ko",
            "title": "첫 기사",
            "content": "<p>첫 <b>본문</b></p><script>alert(1)</script>",
            "url": "https://news.example.test/1",
            "vendor": null,
            "publishedAt": "2026-11-01T00:00:00.000Z",
            "keywords": ["하드웨어", "AI", "가격"],
        });
        assert_eq!(answer.body, json!({ "success": true, "data": article }));
        for (id, field, expected) in [
            (5, "publishedAt", Value::Null),
            (7, "content", Value::Null),
            (7, "keywords", json!([])),
            (10, "title", json!("Research &amp; <b>development</b>")),
            (13, "vendor", json!("openai")),
        ] {
            let answer = server.get(Actor::Nobody, &format!("/api/trender/articles/{id}")).await;
            assert_eq!(answer.body["data"][field], expected, "{id}");
        }

        for (id, status, code) in [
            ("99", StatusCode::NOT_FOUND, "TRENDER_ARTICLE_NOT_FOUND"),
            ("0", StatusCode::NOT_FOUND, "TRENDER_ARTICLE_NOT_FOUND"),
            ("-1", StatusCode::NOT_FOUND, "TRENDER_ARTICLE_NOT_FOUND"),
            ("abc", StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
            ("1.5", StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
            ("9223372036854775808", StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
        ] {
            let answer = server.get(Actor::Nobody, &format!("/api/trender/articles/{id}")).await;
            assert_eq!(answer.status, status, "{id}");
            assert_eq!(answer.body["error"]["code"], code, "{id}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn summarizes_what_was_received_in_a_week() {
        let server = TestServer::start("article_summary").await;
        // Both were published long ago, but one of them was received within the week.
        sqlx::query!(
            "INSERT INTO trender_articles (id, source_id, url, lang, title_original, published_at, fetched_at, sort_at) VALUES
                 (101, 6, 'https://openai.example.test/101', 'en', 'A', '2026-01-01', NOW(3) - INTERVAL 7 DAY + INTERVAL 1 MINUTE, '2026-01-01'),
                 (102, 6, 'https://openai.example.test/102', 'en', 'B', '2026-01-01', NOW(3) - INTERVAL 7 DAY - INTERVAL 1 MINUTE, '2026-01-01')"
        )
        .execute(&server.database)
        .await
        .unwrap();
        let latest = sqlx::query_scalar!("SELECT fetched_at FROM trender_articles WHERE id = 16")
            .fetch_one(&server.database)
            .await
            .unwrap();
        let answer = server.get(Actor::Nobody, "/api/trender/summary").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[CACHE_CONTROL], "public, max-age=0, must-revalidate");
        let counts = json!([{ "vendor": "google", "count": 1 }, { "vendor": "openai", "count": 2 }]);
        let summary = json!({ "days": 7, "lastFetchedAt": latest, "vendorCounts": counts });
        assert_eq!(answer.body, json!({ "success": true, "data": summary }));

        sqlx::raw_sql("DELETE FROM trender_reports; DELETE FROM trender_articles;")
            .execute(&server.database)
            .await
            .unwrap();
        let answer = server.get(Actor::Nobody, "/api/trender/summary").await;
        assert_eq!(answer.body["data"], json!({ "days": 7, "lastFetchedAt": null, "vendorCounts": [] }));
        assert_eq!(
            list(&server, "lang=ko").await.body["data"],
            json!({ "articles": [], "nextCursor": null })
        );
        server.stop().await;
    }
}
