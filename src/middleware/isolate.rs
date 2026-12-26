use std::panic::AssertUnwindSafe;

use axum::{
    extract::{Request, State},
    http::{HeaderValue, header::CACHE_CONTROL},
    middleware::Next,
    response::{IntoResponse, Response},
};
use futures_util::FutureExt;

use crate::{
    domain::Domain,
    error::{AppError, ErrorReport},
    panic,
    switch::Switches,
};

const PRIVATE: HeaderValue = HeaderValue::from_static("private, no-store");
const PANIC: &str = "PANIC";

/// How an application words a failure that the hub noticed.
type Answer = fn(AppError) -> Response;

/// An application among the others.
#[derive(Clone)]
pub struct App {
    pub domain: Domain,
    pub switches: Switches,
    pub answer: Answer,
}

/// Marks answers of an application that is switched off. Its clients keep asking, which would fill the log with what everybody knows.
#[derive(Clone, Copy)]
pub struct TurnedAway;

/// Keeps the trouble of an application to itself: it can be switched off, and a panic in it is a failure like any other.
/// Its answers stay out of shared caches unless they say otherwise.
pub async fn isolate(State(app): State<App>, request: Request, next: Next) -> Response {
    let mut response = match app.switches.refusal(app.domain, request.method()).await {
        Some(refusal) => {
            let mut response = (app.answer)(refusal);
            response.extensions_mut().insert(TurnedAway);
            response
        }
        None => run(request, next, app.answer).await,
    };
    response.headers_mut().entry(CACHE_CONTROL).or_insert(PRIVATE);
    response
}

/// Answers requests whose handler panicked. Clients would otherwise only see that the connection ends.
pub async fn catch_panics(request: Request, next: Next) -> Response {
    run(request, next, AppError::into_response).await
}

async fn run(request: Request, next: Next, answer: Answer) -> Response {
    match AssertUnwindSafe(next.run(request)).catch_unwind().await {
        Ok(response) => response,
        Err(panic) => {
            let description = format!("panicked: {}", panic::message(&*panic));
            let mut response = answer(AppError::InternalError(description.clone().into()));
            response.extensions_mut().insert(ErrorReport { code: PANIC, description });
            response
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        Router,
        http::{Method, header::RETRY_AFTER},
        middleware::{from_fn, from_fn_with_state},
        routing::get,
    };
    use serde_json::{Value, json};
    use sqlx::MySqlPool;
    use tokio::net::TcpListener;

    use super::*;
    use crate::{
        AppState, ConfigError,
        middleware::{log_capture, request_log},
        testing::{Actor, TestServer, config},
    };

    const ID: &str = "x-correlation-id";

    async fn serve(router: Router) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, router).into_future());
        address
    }

    /// The service, code, number of the request and severity of every failure in the log.
    async fn failures(database: &MySqlPool) -> Vec<(String, String, Option<String>, i16)> {
        let rows = sqlx::query_as(
            "SELECT service, error_code, correlation_id, severity FROM log_events WHERE source = 'server' AND error_code IN ('PANIC', 'SERVICE_UNAVAILABLE') ORDER BY service",
        );
        rows.fetch_all(database).await.unwrap()
    }

    #[allow(clippy::unused_async, reason = "handlers are asynchronous")]
    async fn fail() {
        panic!("on purpose");
    }

    #[tokio::test]
    async fn turns_a_panic_into_a_failure_that_is_recorded_once() {
        let server = TestServer::start("isolate_panic").await;
        server.switch("rbms", "on").await;
        let app = App {
            domain: Domain::Rbms,
            switches: server.state.switches.clone(),
            answer: crate::rbms::answer,
        };
        let waiting = server.state.background.clone();
        let complete = move || async move { waiting.complete("test", async { panic!("on purpose") }).await };
        let state = server.state.clone();
        let recorded = |router: Router<AppState>| router.layer(from_fn_with_state(state.clone(), request_log));
        let apps = Router::new().nest(
            "/rbms",
            Router::new().route("/panic", get(fail)).layer(from_fn_with_state(app, isolate)),
        );
        let hub = Router::new()
            .route("/blog/panic", get(fail))
            .route("/mail/panic", get(complete))
            .layer(from_fn(catch_panics));
        let router = Router::new()
            .nest("/api", recorded(hub).merge(recorded(apps)))
            .layer(from_fn_with_state(state.clone(), log_capture))
            .with_state(state.clone());
        let address = serve(router).await;

        let mut expected = Vec::new();
        for (part, message) in [
            ("blog", "서버 내부 오류가 발생했습니다"),
            ("mail", "서버 내부 오류가 발생했습니다"),
            ("rbms", "서버 내부 오류가 발생했습니다."),
        ] {
            let response = reqwest::get(format!("{address}/api/{part}/panic")).await.unwrap();
            assert_eq!(response.status(), 500);
            let id = response.headers()[ID].to_str().unwrap().to_owned();
            assert_eq!(id.len(), 36);
            let body: Value = response.json().await.unwrap();
            assert_eq!(
                body,
                json!({ "success": false, "error": { "code": "INTERNAL_ERROR", "message": message } })
            );
            expected.push((format!("b-hub-{part}"), "PANIC".to_owned(), Some(id), 40));
        }
        server.settle().await;
        assert_eq!(failures(&server.database).await, expected);
        let requests = sqlx::query_as("SELECT service, status_code, error_code FROM api_request_log ORDER BY service");
        let requests: Vec<(String, i32, String)> = requests.fetch_all(&server.database).await.unwrap();
        let expected = ["blog", "mail", "rbms"].map(|part| (format!("b-hub-{part}"), 500, "PANIC".to_owned()));
        assert_eq!(requests, expected);
        server.stop().await;
    }

    #[tokio::test]
    async fn an_application_that_is_off_says_so_in_its_own_words() {
        let server = TestServer::start("isolate_switch").await;
        for (app, code, message) in [
            ("luck", "NOT_FOUND", "요청한 리소스를 찾을 수 없습니다"),
            ("lazy", "NOT_FOUND", "The requested resource was not found."),
            ("iidx", "NOT_FOUND", "요청한 리소스를 찾을 수 없습니다"),
            ("trip", "NOT_FOUND", "error.notFound"),
            ("rbms", "NOT_FOUND", "요청한 리소스를 찾을 수 없습니다."),
        ] {
            let path = format!("/api/{app}/nothing");
            for method in [Method::GET, Method::POST] {
                let answer = server.request(method, Actor::Nobody, &path).await;
                assert_eq!(answer.status, 503, "{app}");
                assert_eq!(answer.headers[RETRY_AFTER], "60");
                assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store");
                assert_eq!(answer.body["error"]["code"], "SERVICE_UNAVAILABLE");
            }
            server.switch(app, "read_only").await;
            assert_eq!(server.put(Actor::Nobody, &path).await.status, 503, "{app}");
            let answer = server.get(Actor::Nobody, &path).await;
            assert_eq!(answer.status, 404, "{app}");
            assert_eq!(answer.body["error"], json!({ "code": code, "message": message }));
            assert!(!answer.headers.contains_key("access-control-allow-origin"));
        }
        assert_eq!(server.get(Actor::Nobody, "/api/health").await.status, 200);
        server.settle().await;
        // Clients keep asking while an application is off.
        assert_eq!(failures(&server.database).await, []);
        server.stop().await;
    }

    #[tokio::test]
    async fn settings_that_cannot_be_read_only_stop_their_application() {
        let server = TestServer::start("isolate_settings").await;
        server.switch("rbms", "on").await;
        server.switch("trip", "on").await;
        server.switch("iidx", "on").await;
        let mut config = config(server.database_url.to_string());
        config.apps.rbms = Err(ConfigError::Invalid("RBMS_PUBLIC_URL"));
        config.domains_off = vec!["iidx".to_owned(), "nothing".to_owned()];
        let address = serve(crate::router(AppState::new(config).await.unwrap())).await;
        for (path, status, code) in [
            ("/api/rbms/nothing", 503, "SERVICE_NOT_CONFIGURED"),
            ("/api/iidx/nothing", 503, "SERVICE_UNAVAILABLE"),
            ("/api/trip/nothing", 404, "NOT_FOUND"),
            ("/api/nothing", 404, "NOT_FOUND"),
        ] {
            let response = reqwest::get(format!("{address}{path}")).await.unwrap();
            assert_eq!(response.status(), status, "{path}");
            let body: Value = response.json().await.unwrap();
            assert_eq!(body["error"]["code"], code, "{path}");
        }
        server.stop().await;
    }
}
