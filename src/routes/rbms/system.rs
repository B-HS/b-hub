use axum::{Json, Router, extract::State, routing::get};

use crate::{
    AppState,
    rbms::{Rbms, ServerInfo, VersionInfo},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/health", get(health)).route("/version", get(version))
}

async fn health(State(rbms): State<Rbms>) -> Json<ServerInfo> {
    Json(rbms.info())
}

async fn version(State(rbms): State<Rbms>) -> Json<VersionInfo> {
    Json(rbms.version_info())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::rbms::testing::{GameServer, Request};

    #[tokio::test]
    async fn tells_the_game_what_it_can_do() {
        let server = GameServer::start("rbms_system").await;
        let answer = server.send(&Request::get("/health")).await;
        assert_eq!(answer.status, 200);
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        assert_eq!(
            answer.body,
            json!({
                "name": "rbms-ir", "version": "0.1.0", "ir_compat": "superset-1",
                "capabilities": {
                    "ranking": true, "player_best": true, "rivals": true, "courses": true, "replays": true, "tables": true,
                    "settings_sync": true, "folders": true, "accounts": true, "lr2ir_compat": false, "traces": true, "online_match": true
                }
            })
        );
        let answer = server.send(&Request::get("/version")).await;
        assert_eq!(answer.body, json!({ "api_version": 1, "server": "0.1.0", "commit": "rules-1" }));

        for (request, status, code) in [
            (Request::get("/nothing"), 404, "NOT_FOUND"),
            (Request::post("/health"), 405, "METHOD_NOT_ALLOWED"),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (status, code));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn offers_no_matches_without_a_server_for_them() {
        let server = GameServer::start_unconfigured("rbms_unconfigured").await;
        let answer = server.send(&Request::get("/health")).await;
        assert_eq!(answer.body["capabilities"]["online_match"], false);
        let answer = server.send(&Request::get("/version")).await;
        assert_eq!(answer.body, json!({ "api_version": 1, "server": "0.1.0", "commit": null }));
        server.stop().await;
    }
}
