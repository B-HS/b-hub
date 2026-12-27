use axum::extract::State;
use serde::Serialize;

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidQuery},
    response::Success,
    trender::{ArticlePage, MarkFilter, Marks, Paging, Trender},
};

#[derive(Serialize)]
pub struct Bookmarked {
    bookmarked: bool,
}

#[derive(Serialize)]
pub struct Viewed {
    viewed: bool,
}

pub async fn show(
    CurrentUser(user): CurrentUser,
    State(trender): State<Trender>,
    ValidQuery(filter): ValidQuery<MarkFilter>,
) -> Result<Success<Marks>> {
    Ok(Success(trender.marks(&user.id, &filter).await?))
}

pub async fn bookmarks(
    CurrentUser(user): CurrentUser,
    State(trender): State<Trender>,
    ValidQuery(paging): ValidQuery<Paging>,
) -> Result<Success<ArticlePage>> {
    Ok(Success(trender.bookmarks(&user.id, &paging).await?))
}

pub async fn bookmark_article(
    CurrentUser(user): CurrentUser,
    State(trender): State<Trender>,
    Id(id): Id<i64>,
) -> Result<Success<Bookmarked>> {
    trender.bookmark_article(&user.id, id).await?;
    Ok(Success(Bookmarked { bookmarked: true }))
}

pub async fn remove_article_bookmark(
    CurrentUser(user): CurrentUser,
    State(trender): State<Trender>,
    Id(id): Id<i64>,
) -> Result<Success<Bookmarked>> {
    trender.remove_article_bookmark(&user.id, id).await?;
    Ok(Success(Bookmarked { bookmarked: false }))
}

pub async fn bookmark_report(
    CurrentUser(user): CurrentUser,
    State(trender): State<Trender>,
    Id(id): Id<i64>,
) -> Result<Success<Bookmarked>> {
    trender.bookmark_report(&user.id, id).await?;
    Ok(Success(Bookmarked { bookmarked: true }))
}

pub async fn remove_report_bookmark(
    CurrentUser(user): CurrentUser,
    State(trender): State<Trender>,
    Id(id): Id<i64>,
) -> Result<Success<Bookmarked>> {
    trender.remove_report_bookmark(&user.id, id).await?;
    Ok(Success(Bookmarked { bookmarked: false }))
}

pub async fn view_article(CurrentUser(user): CurrentUser, State(trender): State<Trender>, Id(id): Id<i64>) -> Result<Success<Viewed>> {
    trender.view_article(&user.id, id).await?;
    Ok(Success(Viewed { viewed: true }))
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode, header::CACHE_CONTROL};
    use futures_util::future::join_all;
    use serde_json::{Value, json};

    use crate::testing::{Actor, TestServer};

    /// Everything on the seed that can be marked.
    const ALL_MARKS: &str = "/api/trender/marks?articleIds=1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16&reportIds=1,2,3,4,5";
    const USERS: [Actor; 4] = [Actor::User, Actor::Editor, Actor::Operator, Actor::Admin];

    async fn marks(server: &TestServer, actor: Actor, query: &str) -> Value {
        let answer = server.get(actor, &format!("/api/trender/marks?{query}")).await;
        assert_eq!(answer.status, StatusCode::OK, "{query}");
        answer.body["data"].clone()
    }

    fn marked(viewed_articles: &[i64], bookmarked_articles: &[i64], bookmarked_reports: &[i64]) -> Value {
        json!({
            "viewedArticleIds": viewed_articles,
            "bookmarkedArticleIds": bookmarked_articles,
            "bookmarkedReportIds": bookmarked_reports,
        })
    }

    fn ids(body: &Value) -> Vec<i64> {
        let articles = body["data"]["articles"].as_array().unwrap();
        articles.iter().map(|article| article["id"].as_i64().unwrap()).collect()
    }

    #[tokio::test]
    async fn turns_visitors_away_before_reading_their_input() {
        let server = TestServer::start("mark_visitors").await;
        let before = server.stored_marks().await;
        for (method, path) in [
            (Method::GET, "/marks?articleIds=1"),
            (Method::GET, "/marks?articleIds=a"),
            (Method::GET, "/bookmarks"),
            (Method::GET, "/bookmarks?limit=0"),
            (Method::PUT, "/articles/2/bookmark"),
            (Method::PUT, "/articles/a/bookmark"),
            (Method::PUT, "/articles/99/bookmark"),
            (Method::DELETE, "/articles/1/bookmark"),
            (Method::DELETE, "/articles/a/bookmark"),
            (Method::PUT, "/reports/2/bookmark"),
            (Method::PUT, "/reports/99/bookmark"),
            (Method::DELETE, "/reports/1/bookmark"),
            (Method::DELETE, "/reports/a/bookmark"),
            (Method::PUT, "/articles/3/view"),
            (Method::PUT, "/articles/a/view"),
        ] {
            let answer = server.request(method.clone(), Actor::Nobody, &format!("/api/trender{path}")).await;
            assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{method} {path}");
            assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store", "{method} {path}");
            assert_eq!(answer.body["error"]["code"], "UNAUTHORIZED", "{method} {path}");
            assert!(answer.body.get("data").is_none(), "{method} {path}");
        }
        assert_eq!(server.stored_marks().await, before);
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_only_the_marks_of_whoever_asks() {
        let server = TestServer::start("mark_owners").await;
        for (actor, expected) in [
            (Actor::User, marked(&[1, 2], &[1, 5, 11], &[1])),
            (Actor::Editor, marked(&[], &[], &[])),
            (Actor::Operator, marked(&[], &[], &[])),
            (Actor::Admin, marked(&[2], &[1, 13], &[1, 3])),
        ] {
            let answer = server.get(actor, ALL_MARKS).await;
            assert_eq!(answer.status, StatusCode::OK, "{actor:?}");
            assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store", "{actor:?}");
            assert_eq!(answer.body, json!({ "success": true, "data": expected }), "{actor:?}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn looks_up_only_the_requested_marks() {
        let server = TestServer::start("mark_requests").await;
        let hundred = vec!["1"; 100].join(",");
        for (query, expected) in [
            ("", marked(&[], &[], &[])),
            ("articleIds=&reportIds=", marked(&[], &[], &[])),
            ("articleIds=1", marked(&[1], &[1], &[])),
            ("articleIds=5,2,%201,1", marked(&[1, 2], &[1, 5], &[])),
            ("articleIds=99,-1,9223372036854775807", marked(&[], &[], &[])),
            ("reportIds=1,3", marked(&[], &[], &[1])),
            ("articleIds=3&reportIds=1", marked(&[], &[], &[1])),
            (&format!("articleIds={hundred}&reportIds={hundred}"), marked(&[1], &[1], &[1])),
            ("articleIds=13&userId=compare-user-admin", marked(&[], &[], &[])),
        ] {
            assert_eq!(marks(&server, Actor::User, query).await, expected, "{query}");
        }

        for query in [
            "articleIds=a",
            "articleIds=1,b",
            "articleIds=1.5",
            "articleIds=9223372036854775808",
            "reportIds=a",
            "articleIds=1&articleIds=2",
            &format!("articleIds={hundred},1"),
            &format!("reportIds={hundred},1"),
        ] {
            let answer = server.get(Actor::User, &format!("/api/trender/marks?{query}")).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{query}");
            assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store", "{query}");
            assert_eq!(answer.body["error"]["code"], "VALIDATION_ERROR", "{query}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn adds_and_removes_marks_any_number_of_times() {
        let server = TestServer::start("mark_changes").await;
        let before = server.stored_marks().await;
        for (path, response, kind, target_id) in [
            ("/api/trender/articles/3/bookmark", "bookmarked", "article", 3),
            ("/api/trender/reports/2/bookmark", "bookmarked", "report", 2),
            ("/api/trender/articles/3/view", "viewed", "view", 3),
        ] {
            for actor in USERS {
                for _ in 0..2 {
                    let answer = server.put(actor, path).await;
                    assert_eq!(answer.status, StatusCode::OK, "{actor:?} {path}");
                    assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store", "{actor:?} {path}");
                    assert_eq!(
                        answer.body,
                        json!({ "success": true, "data": { response: true } }),
                        "{actor:?} {path}"
                    );
                }
            }
            let marks = server.stored_marks().await;
            let owners: Vec<_> = marks
                .iter()
                .filter(|mark| mark.0 == kind && mark.2 == target_id)
                .map(|mark| mark.1.as_str())
                .collect();
            let expected = [
                "compare-user-admin",
                "compare-user-normal",
                "test-user-editor",
                "test-user-operator",
            ];
            assert_eq!(owners, expected, "{path}");
        }
        assert_eq!(
            marks(&server, Actor::User, "articleIds=3&reportIds=2").await,
            marked(&[3], &[3], &[2])
        );

        for path in ["/api/trender/articles/3/bookmark", "/api/trender/reports/2/bookmark"] {
            for actor in USERS {
                for _ in 0..2 {
                    let answer = server.delete(actor, path).await;
                    assert_eq!(answer.status, StatusCode::OK, "{actor:?} {path}");
                    assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store", "{actor:?} {path}");
                    assert_eq!(
                        answer.body,
                        json!({ "success": true, "data": { "bookmarked": false } }),
                        "{actor:?} {path}"
                    );
                }
            }
        }
        // Nothing takes back that an article has been opened.
        let answer = server.delete(Actor::User, "/api/trender/articles/3/view").await;
        assert_eq!(answer.status, StatusCode::METHOD_NOT_ALLOWED);
        let mut expected = before;
        for user_id in [
            "compare-user-admin",
            "compare-user-normal",
            "test-user-editor",
            "test-user-operator",
        ] {
            expected.push(("view".to_owned(), user_id.to_owned(), 3));
        }
        expected.sort();
        assert_eq!(server.stored_marks().await, expected);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_the_bookmarks_of_others() {
        let server = TestServer::start("mark_others").await;
        for path in ["/api/trender/articles/1/bookmark", "/api/trender/reports/1/bookmark"] {
            assert_eq!(server.delete(Actor::User, path).await.status, StatusCode::OK, "{path}");
        }
        let left = server.get(Actor::User, ALL_MARKS).await;
        assert_eq!(left.body["data"], marked(&[1, 2], &[5, 11], &[]));
        let others = server.get(Actor::Admin, ALL_MARKS).await;
        assert_eq!(others.body["data"], marked(&[2], &[1, 13], &[1, 3]));
        assert_eq!(ids(&server.get(Actor::Admin, "/api/trender/bookmarks").await.body), [13, 1]);

        // The article is a bookmark of somebody else, so there is nothing to remove.
        let answer = server.delete(Actor::User, "/api/trender/articles/13/bookmark").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(marks(&server, Actor::Admin, "articleIds=13").await, marked(&[], &[13], &[]));
        server.stop().await;
    }

    #[tokio::test]
    async fn marks_only_what_exists() {
        let server = TestServer::start("mark_missing").await;
        let before = server.stored_marks().await;
        for (method, path, status, code) in [
            (
                Method::PUT,
                "/articles/99/bookmark",
                StatusCode::NOT_FOUND,
                "TRENDER_ARTICLE_NOT_FOUND",
            ),
            (
                Method::PUT,
                "/articles/-1/bookmark",
                StatusCode::NOT_FOUND,
                "TRENDER_ARTICLE_NOT_FOUND",
            ),
            (Method::PUT, "/articles/99/view", StatusCode::NOT_FOUND, "TRENDER_ARTICLE_NOT_FOUND"),
            (
                Method::PUT,
                "/reports/99/bookmark",
                StatusCode::NOT_FOUND,
                "TRENDER_REPORT_NOT_FOUND",
            ),
            (Method::PUT, "/articles/a/bookmark", StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
            (Method::PUT, "/articles/1.5/view", StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
            (
                Method::PUT,
                "/reports/9223372036854775808/bookmark",
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
            ),
            (Method::DELETE, "/articles/a/bookmark", StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
            (Method::DELETE, "/reports/a/bookmark", StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
        ] {
            let answer = server.request(method.clone(), Actor::User, &format!("/api/trender{path}")).await;
            assert_eq!(answer.status, status, "{method} {path}");
            assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store", "{method} {path}");
            assert_eq!(answer.body["error"]["code"], code, "{method} {path}");
        }
        for path in ["/api/trender/articles/99/bookmark", "/api/trender/reports/99/bookmark"] {
            assert_eq!(server.delete(Actor::User, path).await.status, StatusCode::OK, "{path}");
        }
        assert_eq!(server.stored_marks().await, before);
        server.stop().await;
    }

    /// A list and the article it leads to report the same article at almost the same time.
    #[tokio::test]
    async fn accepts_the_same_mark_many_times_at_once() {
        let server = TestServer::start("mark_races").await;
        for round in 0..20 {
            let requests = (0..12).map(async |number| {
                let (method, path) = match number % 3 {
                    0 => (Method::DELETE, "/api/trender/articles/3/bookmark"),
                    1 => (Method::PUT, "/api/trender/articles/3/bookmark"),
                    _ => (Method::PUT, "/api/trender/articles/3/view"),
                };
                server.request(method, Actor::User, path).await.status
            });
            assert_eq!(join_all(requests).await, [StatusCode::OK; 12], "{round}");
        }
        assert_eq!(marks(&server, Actor::User, "articleIds=3").await["viewedArticleIds"], json!([3]));
        server.stop().await;
    }

    #[tokio::test]
    async fn lists_bookmarks_like_other_articles() {
        let server = TestServer::start("bookmark_list").await;
        let answer = server.get(Actor::User, "/api/trender/bookmarks").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store");
        let articles = json!([
            { "id": 11, "lang": "en", "title": "A product", "sourceValue": "https://google-blog.example.test/rss.xml", "vendor": "google", "publishedAt": "2026-11-09T00:00:00.000Z" },
            { "id": 5, "lang": "ko", "title": "발행 시각이 없는 기사", "sourceValue": "https://news.example.test/rss.xml", "vendor": null, "publishedAt": null },
            { "id": 1, "lang": "ko", "title": "첫 기사", "sourceValue": "https://news.example.test/rss.xml", "vendor": null, "publishedAt": "2026-11-01T00:00:00.000Z" },
        ]);
        assert_eq!(
            answer.body,
            json!({ "success": true, "data": { "articles": articles, "nextCursor": null } })
        );
        assert_eq!(
            server.get(Actor::User, "/api/trender/bookmarks?limit=&cursor=").await.body,
            answer.body
        );
        assert_eq!(
            server.get(Actor::Editor, "/api/trender/bookmarks").await.body["data"],
            json!({ "articles": [], "nextCursor": null })
        );

        for query in ["limit=0", "limit=51", "limit=a", "cursor=1", "cursor=a_1", "limit=1&limit=2"] {
            let answer = server.get(Actor::User, &format!("/api/trender/bookmarks?{query}")).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{query}");
            assert_eq!(answer.body["error"]["code"], "VALIDATION_ERROR", "{query}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn continues_after_the_last_bookmark_of_a_page() {
        let server = TestServer::start("bookmark_pages").await;
        // Three of the articles have the same time, and pages of 1, 2, 4 and 8 are all full.
        for id in [2, 3, 4, 8, 13] {
            let answer = server.put(Actor::User, &format!("/api/trender/articles/{id}/bookmark")).await;
            assert_eq!(answer.status, StatusCode::OK, "{id}");
        }
        let expected = [13, 11, 8, 5, 4, 3, 2, 1];
        for limit in 1..=9 {
            let mut listed = Vec::new();
            let mut cursor = String::new();
            loop {
                let answer = server
                    .get(Actor::User, &format!("/api/trender/bookmarks?limit={limit}&cursor={cursor}"))
                    .await;
                assert_eq!(answer.status, StatusCode::OK);
                let page = ids(&answer.body);
                assert_eq!(page.len(), limit.min(expected.len() - listed.len()), "{limit}");
                listed.extend(page);
                let next = &answer.body["data"]["nextCursor"];
                assert_eq!(next.is_null(), listed.len() == expected.len(), "{limit}");
                let Some(next) = next.as_str() else { break };
                next.clone_into(&mut cursor);
            }
            assert_eq!(listed, expected, "{limit}");
        }

        // The next page does not depend on the bookmark that the last one ended with.
        let first = server.get(Actor::User, "/api/trender/bookmarks?limit=5").await;
        assert_eq!(ids(&first.body), [13, 11, 8, 5, 4]);
        assert_eq!(
            server.delete(Actor::User, "/api/trender/articles/4/bookmark").await.status,
            StatusCode::OK
        );
        let cursor = first.body["data"]["nextCursor"].as_str().unwrap();
        let second = server
            .get(Actor::User, &format!("/api/trender/bookmarks?limit=5&cursor={cursor}"))
            .await;
        assert_eq!(ids(&second.body), [3, 2, 1]);
        server.stop().await;
    }

    #[tokio::test]
    async fn never_shows_the_marks_of_previous_users() {
        let server = TestServer::start("mark_previous_users").await;
        // Articles 3, 4 and 8 and report 2 are marked by nobody but previous users.
        for actor in USERS {
            assert_eq!(
                marks(&server, actor, "articleIds=3,4,8&reportIds=2,99").await,
                marked(&[], &[], &[]),
                "{actor:?}"
            );
            let bookmarks = server.get(actor, "/api/trender/bookmarks").await;
            assert!(ids(&bookmarks.body).iter().all(|id| ![3, 4, 8].contains(id)), "{actor:?}");
        }

        for path in [
            "/articles?lang=ko",
            "/articles?lang=ja",
            "/articles/3",
            "/articles/8",
            "/sources?lang=ko",
            "/sources/status",
            "/summary",
            "/reports",
            "/reports/2",
            "/marks?articleIds=1,3,4,8&reportIds=2,99",
            "/bookmarks",
        ] {
            let answer = server.get(Actor::Admin, &format!("/api/trender{path}")).await;
            assert_eq!(answer.status, StatusCode::OK, "{path}");
            assert!(!answer.body.to_string().contains("legacy"), "{path}");
        }
        server.stop().await;
    }
}
