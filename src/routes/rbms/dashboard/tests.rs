use serde_json::json;
use sqlx::raw_sql;

use crate::rbms::testing::{GameServer, OWNER_TOKEN, Request};

const PATHS: [&str; 6] = ["overview", "calendar", "tables/insane1/progress", "courses", "rivals", "replays"];

fn request(path: &str) -> Request {
    Request::get(&format!("/fe/me/dashboard/{path}"))
}

#[tokio::test]
async fn shows_players_only_themselves() {
    let server = GameServer::start("rbms_dashboard_guards").await;
    raw_sql(
        "INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score) VALUES
             (REPEAT('ab', 32), 'rbms-user-owner', 'sc_seed-owner-2', 6, 1800);
         UPDATE rbms_chart SET md5 = '0ff509c4af2533d1e7e458c8d5985c0b'",
    )
    .execute(server.database())
    .await
    .unwrap();
    let owner = server.sign_in("rbms-user-owner").await;
    let free = server.sign_in("rbms-user-free").await;
    for path in PATHS {
        for refused in [
            request(path),
            // The token of the game is for the game only.
            request(path).token(OWNER_TOKEN),
            request(path).session("unknown"),
            request(path).header("cookie", &format!("__Host-iidx.session={owner}")),
        ] {
            let answer = server.send(&refused).await;
            assert_eq!((answer.status, answer.code()), (401, "UNAUTHORIZED"), "{path}");
        }
        let answer = server.send(&request(path).session("hub-other")).await;
        assert_eq!((answer.status, answer.code()), (409, "GAME_ACCOUNT_REQUIRED"), "{path}");
        for session in [&owner, "hub-owner", &free] {
            let answer = server.send(&request(path).session(session)).await;
            assert_eq!((answer.status, &answer.body["success"]), (200, &json!(true)), "{path}");
            assert_eq!(answer.headers["cache-control"], "private, no-store", "{path}");
        }
    }
    let data = async |path, session: &str| server.send(&request(path).session(session)).await.body["data"].clone();
    for session in [&owner, "hub-owner"] {
        let overview = data("overview", session).await;
        assert_eq!(
            (&overview["tiles"]["total_plays"], &overview["rank"]["position"]),
            (&json!(2), &json!(1))
        );
        let progress = data("tables/insane1/progress", session).await;
        assert_eq!(
            (&progress["played"], &progress["total"], &progress["symbol"]),
            (&json!(1), &json!(1033), &json!("★"))
        );
        assert_eq!(progress["lamps"][0], json!({ "clear": "Hard", "assist_grade": 0, "count": 1 }));
    }
    let overview = data("overview", &free).await;
    assert_eq!(
        (&overview["tiles"]["total_plays"], &overview["rank"]["position"]),
        (&json!(0), &json!(null))
    );
    assert_eq!(data("tables/insane1/progress", &free).await["played"], 0);
    server.stop().await;
}

#[tokio::test]
async fn accepts_only_what_the_original_accepts() {
    let server = GameServer::start("rbms_dashboard_queries").await;
    let owner = server.sign_in("rbms-user-owner").await;
    let send = async |path: &str| server.send(&request(path).session(&owner)).await;
    for (query, days) in [("", 182), ("?days=1", 1), ("?days=371", 371), ("?days=7.0", 7)] {
        let answer = send(&format!("calendar{query}")).await;
        assert_eq!(answer.body["data"]["days"].as_array().unwrap().len(), days, "{query}");
    }
    for query in ["days=0", "days=372", "days=-1", "days=abc", "days=1.5", "days="] {
        let answer = send(&format!("calendar?{query}")).await;
        assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"), "{query}");
        assert_eq!(answer.body["error"]["details"]["field"], "days", "{query}");
    }
    for path in ["rivals", "replays"] {
        for (limit, status) in [("1", 200), ("20", 200), ("0", 400), ("21", 400), ("x", 400)] {
            assert_eq!(send(&format!("{path}?limit={limit}")).await.status, status, "{path} {limit}");
        }
    }
    for table in ["UPPER", "unknown", "stella-st", "..%2Fetc", "%FF", &"a".repeat(65)] {
        let answer = send(&format!("tables/{table}/progress")).await;
        let code = if table == "%FF" { "NOT_FOUND" } else { "IR_TABLE_NOT_FOUND" };
        assert_eq!((answer.status, answer.code()), (404, code), "{table}");
    }
    server.stop().await;
}

#[tokio::test]
async fn counts_the_whole_page_together() {
    let server = GameServer::start("rbms_dashboard_limit").await;
    let owner = server.sign_in("rbms-user-owner").await;
    for number in 0..60 {
        let path = if number % 10 == 0 {
            "calendar?days=0"
        } else {
            PATHS[number % PATHS.len()]
        };
        assert_ne!(server.send(&request(path).session(&owner)).await.status, 429, "{number}");
    }
    for path in PATHS.into_iter().chain(["calendar?days=0"]) {
        let answer = server.send(&request(path).session("hub-owner")).await;
        assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"), "{path}");
        assert_eq!(server.send(&request("courses").session("hub-admin")).await.status, 200);
    }
    server.stop().await;
}
