use axum::extract::State;
use garde::Validate;
use serde::Deserialize;

use crate::{
    access::{action, resource},
    error::Result,
    extract::{Permitted, ValidQuery},
    response::Success,
    trender::{Lang, SourceOption, SourceStatus, Trender},
};

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct SourceQuery {
    lang: Lang,
}

pub async fn list(State(trender): State<Trender>, ValidQuery(query): ValidQuery<SourceQuery>) -> Result<Success<Vec<SourceOption>>> {
    Ok(Success(trender.source_options(query.lang).await?))
}

/// Tells whoever looks after the server which sources the collector has stopped delivering.
pub async fn status(_: Permitted<resource::Trender, action::Read>, State(trender): State<Trender>) -> Result<Success<Vec<SourceStatus>>> {
    Ok(Success(trender.source_statuses().await?))
}

#[cfg(test)]
mod tests {
    use axum::http::{StatusCode, header::CACHE_CONTROL};
    use serde_json::json;

    use crate::trender::testing::{Actor, TestServer};

    #[tokio::test]
    async fn lists_the_sources_of_a_language() {
        let server = TestServer::start("source_options").await;
        let news = json!({ "id": 1, "value": "https://news.example.test/rss.xml" });
        let archive = json!({ "id": 2, "value": "https://archive.example.test/feed" });
        let topic = json!({ "id": 3, "value": "zenn:topic:sample" });
        for (lang, expected) in [("ko", json!([archive, news])), ("ja", json!([topic])), ("en", json!([archive]))] {
            let answer = server.get(Actor::Nobody, &format!("/api/trender/sources?lang={lang}")).await;
            assert_eq!(answer.status, StatusCode::OK, "{lang}");
            assert_eq!(answer.headers[CACHE_CONTROL], "public, max-age=0, must-revalidate");
            assert_eq!(answer.body, json!({ "success": true, "data": expected }), "{lang}");
        }

        for query in ["", "?lang", "?lang=", "?lang=fr", "?lang=KO", "?lang=ko,en", "?lang=ko&lang=en"] {
            let answer = server.get(Actor::Nobody, &format!("/api/trender/sources{query}")).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{query}");
            assert_eq!(answer.body["error"]["code"], "VALIDATION_ERROR", "{query}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_the_silent_sources_first_to_those_who_look_after_the_server() {
        let server = TestServer::start("source_status").await;
        for (actor, status, code) in [
            (Actor::Nobody, StatusCode::UNAUTHORIZED, "UNAUTHORIZED"),
            (Actor::User, StatusCode::FORBIDDEN, "FORBIDDEN"),
            (Actor::Editor, StatusCode::FORBIDDEN, "FORBIDDEN"),
        ] {
            let answer = server.get(actor, "/api/trender/sources/status").await;
            assert_eq!(answer.status, status, "{actor:?}");
            assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store", "{actor:?}");
            assert_eq!(answer.body["success"], false, "{actor:?}");
            assert_eq!(answer.body["error"]["code"], code, "{actor:?}");
            assert!(answer.body.get("data").is_none(), "{actor:?}");
        }

        for actor in [Actor::Operator, Actor::Admin] {
            let answer = server.get(actor, "/api/trender/sources/status").await;
            assert_eq!(answer.status, StatusCode::OK, "{actor:?}");
            assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store", "{actor:?}");
            let sources = answer.body["data"].as_array().unwrap();
            assert_eq!(
                sources[..2],
                [
                    json!({
                        "providerId": "sample-silent",
                        "value": "https://silent.example.test/atom.xml",
                        "vendor": null,
                        "lastReceivedAt": null,
                    }),
                    json!({
                        "providerId": "sample-google-research",
                        "value": "https://google-research.example.test/rss.xml",
                        "vendor": "google",
                        "lastReceivedAt": "2026-11-19T02:00:00.000Z",
                    }),
                ]
            );
            let rest: Vec<_> = sources[2..].iter().map(|source| &source["providerId"]).collect();
            assert_eq!(rest, ["sample-topic", "sample-google-blog", "sample-news", "sample-openai"]);
        }
        server.stop().await;
    }
}
