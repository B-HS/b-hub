use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::State,
    http::{HeaderValue, StatusCode, header::CACHE_CONTROL},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use sqlx::MySqlPool;
use tokio::time::timeout;

use crate::{
    AppState,
    access::{Action, Resource},
    domain::Domain,
    error::Result,
    extract::CurrentUser,
    time::Timestamp,
    unapplied_migrations,
};

const OK: &str = "ok";
const UNAVAILABLE: &str = "unavailable";
/// Whoever watches the server wants an answer before they give up themselves.
const DATABASE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Serialize)]
pub struct Health {
    status: &'static str,
    timestamp: Timestamp,
}

pub async fn check() -> Json<Health> {
    Json(Health {
        status: OK,
        timestamp: Timestamp::now(),
    })
}

#[derive(Serialize)]
struct Readiness {
    status: &'static str,
    timestamp: Timestamp,
    /// Only for those who look after the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Details>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    database_ms: u64,
    missing_migrations: Vec<String>,
    connections: BTreeMap<&'static str, Connections>,
    apps: BTreeMap<&'static str, App>,
    /// How often each kind of background work is running.
    background: BTreeMap<&'static str, usize>,
}

#[derive(Serialize)]
struct Connections {
    open: u32,
    idle: usize,
    limit: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct App {
    mode: &'static str,
    is_configured: bool,
}

impl Connections {
    fn of(database: &MySqlPool) -> Self {
        Self {
            open: database.size(),
            idle: database.num_idle(),
            limit: database.options().get_max_connections(),
        }
    }
}

/// Whether the server can do its work, which it cannot without its database.
pub async fn readiness(user: Result<Option<CurrentUser>>, State(state): State<AppState>) -> Response {
    let started_at = Instant::now();
    let missing = match timeout(DATABASE_TIMEOUT, unapplied_migrations(&state.database)).await {
        Ok(Ok(missing)) => Some(missing),
        Ok(Err(error)) => {
            tracing::warn!(%error, "the database does not work");
            None
        }
        Err(_) => {
            tracing::warn!("the database does not answer");
            None
        }
    };
    let database_ms = started_at.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
    let is_ready = missing.as_ref().is_some_and(Vec::is_empty);
    let user = user.ok().flatten().filter(|user| user.can(Resource::Log, Action::Read));
    // Nobody can be recognized without the database, so there is always something to tell here.
    let details = match missing.filter(|_| user.is_some()) {
        Some(missing_migrations) => Some(details(&state, database_ms, missing_migrations).await),
        None => None,
    };
    let readiness = Readiness {
        status: if is_ready { OK } else { UNAVAILABLE },
        timestamp: Timestamp::now(),
        details,
    };
    let status = if is_ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let headers = [(CACHE_CONTROL, HeaderValue::from_static("private, no-store"))];
    (status, headers, Json(readiness)).into_response()
}

async fn details(state: &AppState, database_ms: u64, missing_migrations: Vec<String>) -> Details {
    let databases = &state.app_databases;
    let mut apps = BTreeMap::new();
    for app in Domain::apps() {
        let status = App {
            mode: state.switches.mode(app).await.name(),
            is_configured: !state.switches.is_misconfigured(app),
        };
        apps.insert(app.name(), status);
    }
    Details {
        database_ms,
        missing_migrations,
        connections: BTreeMap::from([
            ("hub", Connections::of(&state.database)),
            ("rbms", Connections::of(&databases.rbms)),
            ("trip", Connections::of(&databases.trip)),
            ("iidx", Connections::of(&databases.iidx)),
            ("small", Connections::of(&databases.small)),
            ("jobs", Connections::of(&databases.jobs)),
        ]),
        apps,
        background: state.background.running(),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::Method;

    use super::*;
    use crate::testing::{Actor, TestServer, config};

    const PATH: &str = "/api/health/ready";

    #[tokio::test]
    async fn tells_details_only_to_those_who_look_after_the_server() {
        let server = TestServer::start("readiness").await;
        for actor in [Actor::Nobody, Actor::User, Actor::Editor] {
            let answer = server.get(actor, PATH).await;
            assert_eq!(answer.status, StatusCode::OK, "{actor:?}");
            assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store");
            let names: Vec<_> = answer.body.as_object().unwrap().keys().collect();
            assert_eq!(names, ["status", "timestamp"], "{actor:?}");
        }
        for actor in [Actor::Operator, Actor::Admin] {
            let details = &server.get(actor, PATH).await.body["details"];
            assert_eq!(details["missingMigrations"], serde_json::json!([]));
            assert_eq!(details["connections"]["hub"]["limit"], 12);
            assert_eq!(details["apps"]["rbms"], serde_json::json!({ "mode": "off", "isConfigured": true }));
        }
        sqlx::raw_sql("DELETE FROM hub_migration ORDER BY version DESC LIMIT 1")
            .execute(&server.database)
            .await
            .unwrap();
        let answer = server.request(Method::GET, Actor::Admin, PATH).await;
        assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(answer.body["status"], UNAVAILABLE);
        assert_eq!(answer.body["details"]["missingMigrations"].as_array().unwrap().len(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn is_not_ready_without_a_database() {
        let state = AppState::new(config("mysql://root@127.0.0.1:1/none".to_owned())).await.unwrap();
        let started_at = Instant::now();
        let response = readiness(Ok(None), State(state)).await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(started_at.elapsed() < DATABASE_TIMEOUT * 2);
    }
}
