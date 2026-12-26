use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::get,
};
use chrono::TimeDelta;
use futures_util::FutureExt;
use garde::Validate;
use serde::Deserialize;

use crate::{
    AppState,
    domain::Domain,
    error::{AppError, Result},
    extract::{ForwardedFor, Id, Reason, ValidQuery, optional},
    jobs::{Job, to_result},
    luck::{Draws, EPISODES, Episode, Luck, RECENT_DRAWS},
    rate_limit::RateLimits,
    response::Success,
};

/// Whether every address is there. Until then the application cannot be switched on, because clients take a missing one for an answer.
pub const IS_COMPLETE: bool = true;

/// Work that is started at certain times.
pub const JOBS: [Job; 1] = [Job {
    domain: Domain::Luck,
    name: "fill-draws",
    overdue_after: Some(TimeDelta::days(8)),
    run: |state| async move { to_result(state.apps.luck.fill().await?) }.boxed(),
    preview: |state| async move { to_result(state.apps.luck.missing().await?) }.boxed(),
}];

const DEFAULT_LIMIT: u32 = 20;
const MAX_LIMIT: u32 = 100;
const MAX_OFFSET: u32 = 10_000;

pub fn router(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/results/latest", get(show_latest))
        .route("/results/{episode}", get(show))
        .route("/episodes", get(list_episodes))
        .route_layer(from_fn_with_state(state.clone(), limit))
        .fallback(async || AppError::NotFound)
        .method_not_allowed_fallback(async || AppError::MethodNotAllowed)
}

/// Counts what each visitor of the site causes. The proxy of the site refuses visitors before that.
async fn limit(client: ForwardedFor, State(limits): State<Arc<RateLimits>>, request: Request, next: Next) -> Response {
    limits.luck.count(client.address()).enforce(request, next).await
}

#[derive(Deserialize, Validate)]
struct ResultQuery {
    /// How many results up to this one the page shows as well.
    #[garde(range(min = 0, max = RECENT_DRAWS))]
    #[serde(default, deserialize_with = "optional")]
    recent: Option<i32>,
}

/// A draw without a result is no failure, because everybody may ask for the next one.
async fn show(State(luck): State<Luck>, Id(episode): Id, ValidQuery(query): ValidQuery<ResultQuery>) -> Result<Success<Draws>> {
    if !EPISODES.contains(&episode) {
        return Err(AppError::invalid_field("id", Reason::OutOfRange));
    }
    luck.draws(episode, query.recent.unwrap_or_default()).await.map(Success)
}

async fn show_latest(State(luck): State<Luck>, ValidQuery(query): ValidQuery<ResultQuery>) -> Result<Success<Draws>> {
    luck.latest_draws(query.recent.unwrap_or_default()).await.map(Success)
}

#[derive(Deserialize, Validate)]
struct EpisodeQuery {
    #[garde(range(min = 1, max = MAX_LIMIT))]
    #[serde(default, deserialize_with = "optional")]
    limit: Option<u32>,
    #[garde(range(max = MAX_OFFSET))]
    #[serde(default, deserialize_with = "optional")]
    offset: Option<u32>,
}

async fn list_episodes(State(luck): State<Luck>, ValidQuery(query): ValidQuery<EpisodeQuery>) -> Result<Success<Vec<Episode>>> {
    let (limit, offset) = (query.limit.unwrap_or(DEFAULT_LIMIT), query.offset.unwrap_or_default());
    luck.episodes(limit, offset).await.map(Success)
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode, header::CACHE_CONTROL};
    use serde_json::{Value, json};

    use crate::{
        AppState,
        luck::testing::{Lottery, store_results},
        router,
        testing::{Actor, TestServer, config},
    };

    /// The former site answered with these, in this order.
    const NAMES: &str = "id, episodeId, num1, num2, num3, num4, num5, num6, bonusNum, drawDate, rank1Winners, rank1Prize, \
                         rank1TotalPrize, rank2Winners, rank2Prize, rank2TotalPrize, rank3Winners, rank3Prize, \
                         rank3TotalPrize, rank4Winners, rank4Prize, rank4TotalPrize, rank5Winners, rank5Prize, \
                         rank5TotalPrize, totalSales, relatedSales, winType0, winType1, winType2, winType3, totalWinners, \
                         gameSeqNo";

    fn episodes(results: &Value) -> Vec<i64> {
        results
            .as_array()
            .unwrap()
            .iter()
            .map(|result| result["episodeId"].as_i64().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn shows_a_result_with_the_recent_ones() {
        let server = TestServer::start("luck_routes_results").await;
        server.switch("luck", "on").await;
        store_results(&server, [1207, 1208, 1209, 1210, 1211]).await;
        let answer = server.get(Actor::Nobody, "/api/luck/results/1210").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store");
        let data = &answer.body["data"];
        assert_eq!(
            data.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["latestEpisode", "result", "recentResults"]
        );
        let names: Vec<_> = data["result"].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(names.join(", "), NAMES);
        assert_eq!(data["result"]["drawDate"], "20260207");
        assert_eq!(data["result"]["rank1TotalPrize"], json!(26_455_161_768_i64));
        assert_eq!(data["recentResults"], json!([]));

        let answer = server.get(Actor::Nobody, "/api/luck/results/1210?recent=3").await;
        assert_eq!(episodes(&answer.body["data"]["recentResults"]), [1210, 1209, 1208]);
        assert_eq!(answer.body["data"]["recentResults"][0], answer.body["data"]["result"]);

        let answer = server.get(Actor::Nobody, "/api/luck/results/9999?recent=20").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(
            (&answer.body["data"]["result"], &answer.body["data"]["recentResults"]),
            (&Value::Null, &json!([]))
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn fetches_the_latest_result() {
        let server = TestServer::start("luck_routes_latest").await;
        server.switch("luck", "on").await;
        let answer = server.get(Actor::Nobody, "/api/luck/results/latest?recent=20").await;
        assert_eq!(
            (&answer.body["data"]["result"], &answer.body["data"]["recentResults"]),
            (&Value::Null, &json!([]))
        );
        let latest = answer.body["data"]["latestEpisode"].as_i64().unwrap();

        let lottery = Lottery::start().await;
        lottery.publish(latest.try_into().unwrap());
        let mut config = config(server.database_url.to_string());
        config.stand_in = Some(lottery.address());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/api/luck/results/latest", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, router(AppState::new(config).await.unwrap())).into_future());
        let body: Value = reqwest::get(address).await.unwrap().json().await.unwrap();
        assert_eq!(body["data"]["result"]["episodeId"], latest);

        // What one server has stored is there for the others.
        let answer = server.get(Actor::Nobody, "/api/luck/results/latest?recent=1").await;
        assert_eq!(episodes(&answer.body["data"]["recentResults"]), [latest]);
        server.stop().await;
    }

    #[tokio::test]
    async fn lists_episodes() {
        let server = TestServer::start("luck_routes_episodes").await;
        server.switch("luck", "on").await;
        store_results(&server, 1..=25).await;
        sqlx::query("INSERT INTO luck_episodes (id) VALUES (26)")
            .execute(&server.database)
            .await
            .unwrap();
        let answer = server.get(Actor::Nobody, "/api/luck/episodes").await;
        let listed = answer.body["data"].as_array().unwrap();
        assert_eq!(listed.len(), 20);
        assert_eq!(
            listed[..2],
            [
                json!({ "id": 26, "drawDate": null, "isDrawn": false }),
                json!({ "id": 25, "drawDate": "20260207", "isDrawn": true }),
            ]
        );
        let answer = server.get(Actor::Nobody, "/api/luck/episodes?limit=1&offset=25").await;
        assert_eq!(answer.body["data"], json!([{ "id": 1, "drawDate": "20260207", "isDrawn": true }]));
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_what_nobody_should_ask() {
        let server = TestServer::start("luck_routes_refusals").await;
        server.switch("luck", "on").await;
        for path in [
            "results/0",
            "results/10000",
            "results/abc",
            "results/1e3",
            "results/latest?recent=21",
            "results/1?recent=-1",
            "episodes?limit=0",
            "episodes?limit=101",
            "episodes?offset=10001",
            "episodes?offset=-1",
        ] {
            let answer = server.get(Actor::Nobody, &format!("/api/luck/{path}")).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(answer.body["error"]["code"], "VALIDATION_ERROR", "{path}");
        }
        assert_eq!(server.get(Actor::Nobody, "/api/luck/nothing").await.status, StatusCode::NOT_FOUND);
        let answer = server.request(Method::POST, Actor::Nobody, "/api/luck/episodes").await;
        assert_eq!(answer.status, StatusCode::METHOD_NOT_ALLOWED);
        server.stop().await;
    }

    #[tokio::test]
    async fn limits_every_visitor_on_its_own() {
        let server = TestServer::start("luck_routes_limit").await;
        server.switch("luck", "on").await;
        for _ in 0..120 {
            assert_eq!(server.get_from("203.0.113.1", "/api/luck/episodes").await.status, StatusCode::OK);
        }
        let answer = server.get_from("203.0.113.1", "/api/luck/episodes").await;
        assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
        assert!(answer.headers.contains_key("retry-after"));
        assert_eq!(server.get_from("203.0.113.2", "/api/luck/episodes").await.status, StatusCode::OK);
        server.stop().await;
    }
}
