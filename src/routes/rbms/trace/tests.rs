use std::{io::Read, time::Duration};

use flate2::read::GzDecoder;
use futures_util::future::join_all;
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use tokio::time::{sleep, timeout};

use crate::{
    golden,
    rbms::{
        Account,
        room::Kind,
        testing::{Answer, FREE_TOKEN, GameServer, OWNER_TOKEN, Request},
        trace::RivalSegments,
    },
};

const OWNER: &str = "rbms-user-owner";
const FREE: &str = "rbms-user-free";
const ADMIN_TOKEN: &str = "rbms_token-of-the-admin";
/// The versions of an analysis.
const PLAY_VERSION: i64 = 3;
const PATTERN_VERSION: i64 = 2;

macro_rules! sent_by_game {
    ($($trace:literal of $score:literal),+ $(,)?) => {
        [$((
            $trace,
            include_str!(concat!("../../../../contract/rbms/client-requests/trace-", $trace, ".json")),
            include_str!(concat!("../../../../contract/rbms/client-requests/score-", $score, ".json")),
        )),+]
    };
}

/// The traces of the contract with the runs that they were recorded with.
const SENT_BY_GAME: [(&str, &str, &str); 11] = sent_by_game![
    "abandoned" of "abandoned",
    "bad" of "bad",
    "charge-note" of "charge-note",
    "empty-poor-exceeds-poor" of "empty-poor-exceeds-poor",
    "failed" of "failed",
    "hell-charge-note" of "hell-charge-note",
    "long-note" of "long-note",
    "normal" of "trace-normal",
    "popn-9k" of "popn-9k",
    "random" of "normal",
    "scratch-auto" of "scratch-auto",
];

fn decompress(data: &[u8]) -> Vec<u8> {
    let mut text = Vec::new();
    GzDecoder::new(data).read_to_end(&mut text).unwrap();
    text
}

fn read(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn normal() -> Value {
    read(SENT_BY_GAME[7].1)
}

fn path_of(trace: &Value) -> String {
    format!("/charts/{}/traces", trace["chart"]["md5"].as_str().unwrap())
}

fn upload(trace: Value) -> Request {
    Request::post(&path_of(&trace)).token(OWNER_TOKEN).json(trace)
}

fn refusal(answer: &Answer) -> (u16, &str, &str) {
    let field = answer.body["error"]["details"]["field"].as_str().unwrap_or_default();
    (answer.status, answer.code(), field)
}

async fn run(server: &GameServer, sql: &str) {
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(server.database()).await.unwrap();
}

async fn count(server: &GameServer, sql: &str) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(sql)).fetch_one(server.database()).await.unwrap()
}

/// Sends the run of a trace so many seconds later than it was played, and returns the trace with the id of the run.
async fn submit(server: &GameServer, token: &str, (_, trace, score): (&str, &str, &str), seconds: i64) -> Value {
    let (mut trace, mut score) = (read(trace), read(score));
    score["player"]["id"] = if token == OWNER_TOKEN { "owner" } else { "Kuro_neko" }.into();
    score["played_at"] = (score["played_at"].as_i64().unwrap() + seconds * 1000).into();
    let answer = server.send(&Request::post("/scores").token(token).json(score)).await;
    assert_eq!(answer.status, 201, "{}", answer.body);
    trace["score_id"] = answer.body["score_id"].clone();
    trace
}

/// Stores runs of the same kind with their traces, and returns the ids of the runs.
async fn play(server: &GameServer, token: &str, seconds: std::ops::Range<i64>) -> Vec<String> {
    let mut ids = Vec::new();
    for second in seconds {
        let trace = submit(server, token, SENT_BY_GAME[7], second).await;
        ids.push(trace["score_id"].as_str().unwrap().to_owned());
        let answer = server.send(&upload(trace).token(token)).await;
        assert_eq!(
            (answer.status, &answer.body["analysis"]),
            (201, &json!("stored")),
            "{}",
            answer.body
        );
    }
    ids
}

/// The layout of the chart that a trace is of.
fn pattern_of(trace: &Value) -> Value {
    let notes = &trace["notes"];
    let kinds = notes["kind"]
        .as_array()
        .unwrap()
        .iter()
        .map(|kind| if *kind == 3 { json!(2) } else { kind.clone() });
    json!({
        "format": "rbms-chart-pattern", "version": 1, "parser_version": 5, "md5": trace["chart"]["md5"], "sha256": trace["chart"]["sha256"],
        "mode": "BEAT_7K", "declared_ln": null, "has_undefined_ln": false, "uses_control_flow": false, "init_bpm": 150, "total": 300,
        "rank": 2, "play_level": 12, "playable_notes": notes["lane"].as_array().unwrap().len(),
        "notes": {
            "time_us": notes["time_us"], "lane": notes["lane"], "kind": kinds.collect::<Value>(),
            "section": vec![0.5; notes["lane"].as_array().unwrap().len()],
        },
        "tempo": [{ "t_us": 0, "bpm": 150, "stop_us": 0, "scroll": 1 }],
    })
}

fn put_pattern(pattern: &Value) -> Request {
    let path = format!("/admin/chart-patterns/{}", pattern["md5"].as_str().unwrap());
    Request::put(&path).token("hub-admin").json(pattern.clone())
}

fn with(mut body: Value, place: &str, value: Value) -> Value {
    *body.pointer_mut(place).unwrap() = value;
    body
}

#[tokio::test]
async fn stores_what_the_game_sends_like_the_original() {
    let server = GameServer::start("rbms_trace_contract").await;
    let summaries = golden::cases(include_str!("../../../../tools/compare/golden/rbms/trace-summary.json"));
    let texts = golden::cases(include_str!("../../../../tools/compare/golden/rbms/trace-text.json"));
    let mut size = 0;
    for (index, sent) in SENT_BY_GAME.into_iter().enumerate() {
        let (name, traces) = (sent.0, index + 1);
        let trace = submit(&server, OWNER_TOKEN, sent, i64::try_from(index).unwrap()).await;
        let answer = server.send(&upload(trace.clone())).await;
        assert_eq!(answer.status, 201, "{name}: {}", answer.body);
        let (id, score_id) = (answer.body["id"].as_str().unwrap(), trace["score_id"].as_str().unwrap());
        assert!(id.starts_with("tr_") && id.len() == 33);
        // The id of the run in the contract is shorter.
        size += texts[index].1["size"].as_u64().unwrap() + (score_id.len() - "sc_contract".len()) as u64;
        let storage = json!({ "traces": traces, "bytes": size, "limit_traces": 5000, "limit_bytes": 536_870_912, "level": "ok" });
        assert_eq!(answer.body, json!({ "id": id, "analysis": "stored", "storage": storage }), "{name}");

        let row = sqlx::query!(
            r#"SELECT trace.data, trace.byte_size, trace.stored_size, trace.note_count, trace.chart_md5, trace.played_at,
                      score.played_at AS score_played_at, analysis.analysis_version, CAST(analysis.summary AS CHAR) AS "summary!: String",
                      analysis.pattern_join, analysis.pattern_md5
               FROM rbms_play_trace trace JOIN rbms_play_analysis analysis ON analysis.trace_id = trace.id
               JOIN rbms_score score ON score.id = trace.score_id WHERE trace.id = ?"#,
            id
        );
        let row = row.fetch_one(server.database()).await.unwrap();
        let text = decompress(&row.data);
        assert_eq!(
            serde_json::from_slice::<Value>(&text).unwrap(),
            with_whole_numbers(&trace),
            "{name}"
        );
        assert_eq!(
            (text.len(), row.data.len()),
            (usize::try_from(row.byte_size).unwrap(), usize::try_from(row.stored_size).unwrap())
        );
        assert_eq!(
            row.note_count,
            i32::try_from(trace["notes"]["lane"].as_array().unwrap().len()).unwrap()
        );
        assert_eq!(
            (row.chart_md5.as_deref(), row.played_at),
            (trace["chart"]["md5"].as_str(), row.score_played_at)
        );
        assert_eq!((row.pattern_join.as_str(), row.pattern_md5), ("absent", None));
        assert_eq!(i64::from(row.analysis_version), PLAY_VERSION);
        assert_eq!(read(&row.summary), summaries[index].1, "{name}");

        // Whatever a trace says, a run keeps the first one.
        let again = server.send(&upload(with(trace, "/lntype", json!(2)))).await;
        assert_eq!((again.status, again.body), (200, json!({ "id": id, "storage": storage })));
    }
    server.stop().await;
}

/// The original writes `100.0` as `100`.
fn with_whole_numbers(value: &Value) -> Value {
    read(&crate::javascript::json::to_string(value))
}

#[tokio::test]
async fn lets_in_only_those_who_may() {
    let server = GameServer::start("rbms_trace_permissions").await;
    let page = server.sign_in(OWNER).await;
    let foreign_cookie = |request: &Request| {
        let cookie = format!("__Host-iidx.session={page}; hub.session={page}");
        request.clone().header("cookie", &cookie)
    };
    let trace = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 0).await;
    let game = Request::post(&path_of(&trace)).json(trace.clone());
    let pages = [
        Request::get("/fe/me/traces/sharing"),
        Request::put("/fe/me/traces/sharing").json(json!({ "rival_segments": true })),
    ];
    let pattern = pattern_of(&trace);
    let scripts = [
        Request::put(&format!("/admin/chart-patterns/{}", pattern["md5"].as_str().unwrap())).json(pattern),
        Request::get("/admin/chart-patterns/coverage"),
        Request::post("/admin/chart-patterns/recompute").json(json!({})),
        Request::get("/admin/traces/usage"),
        Request::post("/admin/traces/recompute").json(json!({})),
    ];
    for request in [&game].into_iter().chain(&pages).chain(&scripts) {
        for request in [
            request.clone(),
            foreign_cookie(request).on_page(),
            request.clone().token("rbms_unknown"),
        ] {
            assert_eq!(server.send(&request).await.code(), "UNAUTHORIZED");
        }
    }
    for session in [page.as_str(), "hub-owner", "hub-admin"] {
        assert_eq!(server.send(&game.clone().session(session).on_page()).await.code(), "UNAUTHORIZED");
    }
    for token in ["hub-owner", "hub-admin", "rbms_revoked-token-of-the-owner"] {
        assert_eq!(server.send(&game.clone().token(token)).await.code(), "UNAUTHORIZED");
    }
    // The run of somebody else is as missing as one that never was.
    for token in [FREE_TOKEN, ADMIN_TOKEN] {
        assert_eq!(
            refusal(&server.send(&game.clone().token(token)).await),
            (404, "IR_SCORE_NOT_FOUND", "score_id")
        );
    }
    assert_eq!(server.send(&game.clone().token(OWNER_TOKEN)).await.status, 201);

    for request in &pages {
        assert_eq!(server.send(&request.clone().token(OWNER_TOKEN)).await.code(), "UNAUTHORIZED");
        assert_eq!(
            server.send(&request.clone().session("hub-other").on_page()).await.code(),
            "GAME_ACCOUNT_REQUIRED"
        );
        for session in [page.as_str(), "hub-owner", "hub-admin"] {
            let answer = server.send(&request.clone().session(session).on_page()).await;
            assert_eq!(
                (answer.status, answer.headers["cache-control"].to_str().unwrap()),
                (200, "private, no-store")
            );
        }
    }
    let foreign = pages[1].clone().session(&page).header("origin", "https://evil.example.test");
    assert_eq!(server.send(&foreign).await.code(), "FORBIDDEN");

    for request in &scripts {
        assert_eq!(
            server.send(&request.clone().session("hub-admin").on_page()).await.code(),
            "UNAUTHORIZED"
        );
        assert_eq!(server.send(&request.clone().token(ADMIN_TOKEN)).await.code(), "UNAUTHORIZED");
        assert_eq!(server.send(&request.clone().token("hub-owner")).await.code(), "FORBIDDEN");
        let answer = server.send(&request.clone().token("hub-admin")).await;
        assert!(answer.status < 300, "{}", answer.body);
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        assert!(!answer.body.to_string().contains("time_us"));
    }
    let uploaded_by = "SELECT COUNT(*) FROM rbms_chart_pattern WHERE uploaded_by_account_id = 'rbms-user-admin'";
    assert_eq!(count(&server, uploaded_by).await, 1);
    server.stop().await;
}

#[tokio::test]
async fn refuses_in_the_order_of_the_original() {
    let server = GameServer::start("rbms_trace_refusals").await;
    let trace = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 0).await;
    let blocked = "e".repeat(64);
    run(
        &server,
        "INSERT INTO rbms_chart_blocklist (sha256, md5, source_id, source_label, path) VALUES (REPEAT('e', 64), REPEAT('e', 32), 'a', 'a', 'a')",
    )
    .await;
    let broken = with(trace.clone(), "/notes/lane/3", json!(64));
    let at = |path: &str, body: &Value| Request::post(path).token(OWNER_TOKEN).json(body.clone());
    let path = path_of(&trace);
    let too_large = with(trace.clone(), "/mode", json!("a".repeat(2 * 1024 * 1024)));
    let refusals = [
        (at("/charts/not-a-hash/traces", &broken), (404, "IR_CHART_NOT_FOUND", "")),
        (at(&path, &too_large), (413, "IR_PAYLOAD_TOO_LARGE", "")),
        (at(&path, &broken), (400, "VALIDATION_ERROR", "notes.lane.3")),
        (Request::post(&path).token(OWNER_TOKEN).text("{"), (400, "VALIDATION_ERROR", "body")),
        (
            Request::post(&path)
                .token(OWNER_TOKEN)
                .text(&trace.to_string().replacen('{', "{\"mode\":\"x\",", 1)),
            (400, "VALIDATION_ERROR", "mode"),
        ),
        (
            at(&path, &with(trace.clone(), "/chart/sha256", json!(blocked))),
            (422, "IR_CHART_BLOCKED", ""),
        ),
        (
            at(&path, &with(trace.clone(), "/score_id", json!("sc_none"))),
            (404, "IR_SCORE_NOT_FOUND", "score_id"),
        ),
        (
            at(&path, &with(trace.clone(), "/chart/sha256", json!("d".repeat(64)))),
            (400, "IR_TRACE_MISMATCH", "chart.sha256"),
        ),
        (
            at(&format!("/charts/{}/traces", "d".repeat(32)), &trace),
            (400, "IR_TRACE_MISMATCH", "hash"),
        ),
        (at(&path, &with(trace.clone(), "/failed_at_ms", json!(5))), (201, "", "")),
        (at(&path, &with(trace.clone(), "/notes/state/0", json!(4))), (200, "", "")),
    ];
    // Nothing of this trace was left out, so an empty gauge changes no count, and what comes later is not compared.
    for (request, refused) in refusals {
        assert_eq!(refusal(&server.send(&request).await), refused);
    }
    let other = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 1).await;
    let sha256 = format!("/charts/{}/traces", other["chart"]["sha256"].as_str().unwrap());
    let answer = server.send(&at(&sha256, &with(other.clone(), "/notes/state/0", json!(5)))).await;
    assert_eq!((answer.status, answer.code()), (400, "IR_TRACE_MISMATCH"));
    let details = &answer.body["error"]["details"];
    assert!(details["reason"].as_str().unwrap().starts_with("score "), "{details}");
    assert_eq!(server.send(&at(&sha256, &other)).await.status, 201);
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_play_trace").await, 2);
    server.stop().await;
}

/// The game remembers a refusal and never sends the trace again, so a failure of the server must not look like one.
#[tokio::test]
async fn never_blames_the_game_for_a_failure_of_the_server() {
    let server = GameServer::start("rbms_trace_failures").await;
    let trace = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 0).await;
    run(&server, "RENAME TABLE rbms_play_trace TO rbms_lost_trace").await;
    assert_eq!(refusal(&server.send(&upload(trace.clone())).await), (500, "INTERNAL_ERROR", ""));
    run(&server, "RENAME TABLE rbms_lost_trace TO rbms_play_trace").await;

    // A trace is worth keeping even when it cannot be analyzed yet.
    run(&server, "RENAME TABLE rbms_chart_pattern TO rbms_lost_pattern").await;
    let answer = server.send(&upload(trace.clone())).await;
    assert_eq!(
        (answer.status, &answer.body["analysis"]),
        (201, &json!("pending")),
        "{}",
        answer.body
    );
    assert_eq!(server.send(&upload(trace)).await.status, 200);
    let usage = server.send(&Request::get("/admin/traces/usage").token("hub-admin")).await;
    let analysis = json!({ "analysis_version": PLAY_VERSION, "pattern_analysis_version": PATTERN_VERSION, "missing": 1, "stale": 0 });
    assert_eq!(usage.body["data"]["analysis"], analysis);

    // Neither does the failure of the database mark the trace as broken.
    let account = account(&server, "owner").await;
    let plays = server.rbms().recent_plays(&account.id, 10).await.unwrap();
    assert_eq!((plays.plays.len(), plays.stale, plays.failed), (0, 1, 0));
    drop(plays);
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_play_analysis").await, 0);
    run(&server, "RENAME TABLE rbms_lost_pattern TO rbms_chart_pattern").await;
    assert_eq!(server.rbms().recent_plays(&account.id, 10).await.unwrap().plays.len(), 1);
    server.stop().await;
}

async fn account(server: &GameServer, login_id: &str) -> Account {
    server.rbms().find_player(login_id).await.unwrap().unwrap()
}

#[tokio::test]
async fn stores_one_of_several_traces_that_arrive_together() {
    let server = GameServer::start("rbms_trace_race").await;
    let trace = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 0).await;
    let request = upload(trace);
    let answers = join_all((0..6).map(|_| server.send(&request))).await;
    let mut statuses: Vec<_> = answers.iter().map(|answer| answer.status).collect();
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 200, 200, 200, 200, 201]);
    assert!(
        answers
            .iter()
            .all(|answer| answer.body["id"] == answers[0].body["id"] && answer.body["id"].is_string())
    );
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_play_trace").await, 1);

    let pattern = put_pattern(&pattern_of(&normal()));
    let answers = join_all((0..6).map(|_| server.send(&pattern))).await;
    let mut outcomes: Vec<_> = answers
        .iter()
        .map(|answer| answer.body["data"]["outcome"].as_str().unwrap())
        .collect();
    outcomes.sort_unstable();
    assert_eq!(
        outcomes,
        ["created", "unchanged", "unchanged", "unchanged", "unchanged", "unchanged"]
    );
    server.stop().await;
}

#[tokio::test]
async fn finishes_what_the_game_no_longer_waits_for() {
    let server = GameServer::start("rbms_trace_impatience").await;
    let trace = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 0).await;
    let mut other = server.database().begin().await.unwrap();
    let lock = "SELECT id FROM rbms_account WHERE id = 'rbms-user-owner' FOR UPDATE";
    sqlx::raw_sql(lock).execute(&mut *other).await.unwrap();
    let request = upload(trace);
    assert!(timeout(Duration::from_millis(700), server.send(&request)).await.is_err());
    other.rollback().await.unwrap();
    while server.server.state.background.running().contains_key("trace") {
        sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_play_analysis").await, 1);
    server.stop().await;
}

/// The largest traces that the game sends, ten at a time. Those that find no room come back later.
#[tokio::test]
async fn takes_ten_of_the_largest_traces() {
    const NOTES: usize = 105_000;
    let server = GameServer::start("rbms_trace_large").await;
    let mut trace = normal();
    trace["notes"] = json!({
        "time_us": (0..NOTES).map(|at| at * 1000).collect::<Vec<_>>(),
        "lane": (0..NOTES).map(|at| at % 7).collect::<Vec<_>>(),
        "kind": vec![0; NOTES], "state": vec![1; NOTES], "err_us": vec![0; NOTES],
    });
    trace["play_time_ms"] = json!(NOTES);
    let mut requests = Vec::new();
    for number in 0..10 {
        let id = format!("large-{number}");
        let insert = "INSERT INTO rbms_score (id, account_id, chart_sha256, chart_md5, mode, pgreat, epg, played_at) VALUES (?, ?, ?, ?, 'BEAT_7K', ?, ?, ?)";
        let notes = i32::try_from(NOTES).unwrap();
        let insert = sqlx::query(insert).bind(&id).bind(OWNER);
        let insert = insert.bind(trace["chart"]["sha256"].as_str()).bind(trace["chart"]["md5"].as_str());
        insert
            .bind(notes)
            .bind(notes)
            .bind(number)
            .execute(server.database())
            .await
            .unwrap();
        trace["score_id"] = id.into();
        requests.push(upload(trace.clone()));
    }
    let size = trace.to_string().len();
    assert!((1_700_000..2 * 1024 * 1024).contains(&size), "{size}");
    for _ in 0..3 {
        for answer in join_all(requests.iter().map(|request| server.send(request))).await {
            assert!([200, 201, 503].contains(&answer.status), "{}", answer.body);
        }
    }
    assert_eq!(
        count(&server, "SELECT COUNT(*) FROM rbms_play_trace WHERE note_count = 105000").await,
        10
    );
    let usage = server.send(&Request::get("/admin/traces/usage").token("hub-admin")).await;
    let behind = usage.body["data"]["analysis"]["missing"].as_i64().unwrap();
    let repeated = server
        .send(&Request::post("/admin/traces/recompute").token("hub-admin").json(json!({})))
        .await;
    assert_eq!(
        (&repeated.body["data"]["examined"], &repeated.body["data"]["remaining"]),
        (&json!(behind), &json!(0))
    );
    server.stop().await;
}

#[tokio::test]
async fn asks_to_come_back_when_there_is_no_room() {
    let server = GameServer::start("rbms_trace_room").await;
    let room = &server.rbms().room;
    let mut places = Vec::new();
    for (kind, number) in [(Kind::Trace, 4), (Kind::Pattern, 2)] {
        for _ in 0..number {
            places.push(room.receive(kind, axum::extract::Request::new("{}".into())).await.unwrap().1);
        }
    }
    let trace = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 0).await;
    let requests = [put_pattern(&pattern_of(&trace)), upload(trace)];
    for answer in join_all(requests.iter().map(|request| server.send(request))).await {
        assert_eq!((answer.status, answer.code()), (503, "SERVICE_UNAVAILABLE"));
        assert!(answer.headers.contains_key("retry-after"));
    }
    drop(places);
    for request in &requests {
        assert_eq!(server.send(request).await.status, 201);
    }
    server.stop().await;
}

#[tokio::test]
async fn takes_traces_of_others_while_somebody_is_slow() {
    let server = GameServer::start("rbms_trace_slow").await;
    let trace = submit(&server, FREE_TOKEN, SENT_BY_GAME[7], 0).await;
    let slow = upload(trace.clone());
    let slow = join_all((0..4).map(|_| {
        let never = futures_util::stream::pending::<std::io::Result<Vec<u8>>>();
        server.send_streaming(&slow, reqwest::Body::wrap_stream(never))
    }));
    let other = async {
        sleep(Duration::from_millis(500)).await;
        server.send(&upload(trace).token(FREE_TOKEN)).await
    };
    tokio::select! {
        _ = slow => panic!("a body that never arrives has no answer this soon"),
        answer = other => assert_eq!(answer.status, 201, "{}", answer.body),
    }
    server.stop().await;
}

#[tokio::test]
async fn counts_what_somebody_sends() {
    let server = GameServer::start("rbms_trace_limits").await;
    let page = server.sign_in(OWNER).await;
    let path = path_of(&normal());
    for (request, limit) in [
        (Request::post(&path).token(OWNER_TOKEN).json(json!({})), 30),
        (Request::put("/fe/me/traces/sharing").session(&page).on_page().json(json!({})), 10),
        (Request::post("/admin/traces/recompute").token("hub-admin").json(json!([])), 30),
        (
            Request::post("/admin/chart-patterns/recompute").token("hub-admin").json(json!([])),
            30,
        ),
        (Request::put("/admin/chart-patterns/a").token("hub-admin"), 1200),
    ] {
        for _ in 0..limit {
            assert_eq!(server.send(&request).await.status, 400);
        }
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
    }
    server.stop().await;
}

#[tokio::test]
async fn stores_the_layouts_of_charts() {
    let server = GameServer::start("rbms_trace_patterns").await;
    let pattern = pattern_of(&normal());
    let md5 = pattern["md5"].as_str().unwrap();
    let stored = |outcome: &str, parser_version: i64, features_recomputed: bool| {
        json!({
            "md5": md5, "outcome": outcome, "parser_version": parser_version, "features_version": PATTERN_VERSION,
            "features_recomputed": features_recomputed, "note_count": 32,
        })
    };
    let answer = server.send(&put_pattern(&pattern)).await;
    assert_eq!((answer.status, &answer.body["data"]), (201, &stored("created", 5, true)));
    let reversed: serde_json::Map<_, _> = pattern.as_object().unwrap().clone().into_iter().rev().collect();
    let answer = server.send(&put_pattern(&reversed.into())).await;
    assert_eq!((answer.status, &answer.body["data"]), (200, &stored("unchanged", 5, false)));
    run(&server, "UPDATE rbms_chart_pattern SET features_version = 1, features = '{}'").await;
    let answer = server.send(&put_pattern(&pattern)).await;
    assert_eq!((answer.status, &answer.body["data"]), (200, &stored("unchanged", 5, true)));
    let newer = with(pattern.clone(), "/parser_version", json!(6));
    let answer = server.send(&put_pattern(&newer)).await;
    assert_eq!((answer.status, &answer.body["data"]), (200, &stored("replaced", 6, true)));
    let moved = with(newer.clone(), "/notes/lane/31", json!(7));
    assert_eq!(server.send(&put_pattern(&moved)).await.body["data"], stored("replaced", 6, true));
    let data: Vec<u8> = sqlx::query_scalar("SELECT data FROM rbms_chart_pattern")
        .fetch_one(server.database())
        .await
        .unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&decompress(&data)).unwrap(), moved);

    run(
        &server,
        "INSERT INTO rbms_chart_blocklist (sha256, md5, source_id, source_label, path) VALUES (REPEAT('e', 64), REPEAT('e', 32), 'a', 'a', 'a')",
    )
    .await;
    let path = format!("/admin/chart-patterns/{}", "d".repeat(32));
    let send = |path: &str, body: Value| Request::put(path).token("hub-admin").json(body);
    for (request, refused) in [
        (send("/admin/chart-patterns/NOT-A-MD5", json!({})), (400, "VALIDATION_ERROR", "md5")),
        (send(&path, json!({})), (400, "VALIDATION_ERROR", "format")),
        (send(&path, pattern.clone()), (400, "IR_CHART_PATTERN_INVALID", "md5")),
        (
            put_pattern(&with(pattern.clone(), "/sha256", json!("e".repeat(64)))),
            (422, "IR_CHART_BLOCKED", ""),
        ),
        (
            send(&path, json!({ "format": "a".repeat(4 * 1024 * 1024) })),
            (413, "IR_PAYLOAD_TOO_LARGE", ""),
        ),
    ] {
        assert_eq!(refusal(&server.send(&request).await), refused);
    }

    let first = server.rbms().bundled_table().unwrap().entries[0].md5.clone();
    assert_eq!(server.send(&put_pattern(&with(pattern, "/md5", json!(first)))).await.status, 201);
    let coverage = server
        .send(&Request::get("/admin/chart-patterns/coverage").token("hub-admin"))
        .await
        .body;
    let table = &coverage["data"]["tables"][0];
    let missing = table["missing"].as_array().unwrap();
    assert_eq!((&table["table_id"], &table["covered"]), (&json!("insane1"), &json!(1)));
    assert_eq!(table["table_md5s"], missing.len() + 1);
    assert!(!missing.contains(&json!(first)));
    assert_eq!(
        (&coverage["data"]["patterns_total"], &coverage["data"]["stale_features"]),
        (&json!(2), &json!(0))
    );
    server.stop().await;
}

#[tokio::test]
async fn repeats_the_features_of_older_versions() {
    let server = GameServer::start("rbms_trace_features").await;
    let pattern = pattern_of(&normal());
    let md5s: Vec<_> = (0..12).map(|number| format!("{number:032x}")).collect();
    for md5 in &md5s {
        assert_eq!(
            server.send(&put_pattern(&with(pattern.clone(), "/md5", json!(md5)))).await.status,
            201
        );
    }
    let known: Vec<&str> = md5s.iter().map(String::as_str).chain(["f"]).collect();
    let current = server.rbms().chart_features(&known).await.unwrap();
    assert_eq!(current.len(), 12);
    let shares = current[&md5s[0]].tag_shares();
    assert!(shares.iter().count() > 10 && current.values().all(|features| !features.is_stale));

    let make_old = "UPDATE rbms_chart_pattern SET features_version = 1, features = '{\"analysis_version\":1,\"tags\":{\"trill\":{\"notes\":1,\"ratio\":0.5}}}'";
    run(&server, make_old).await;
    run(
        &server,
        "UPDATE rbms_chart_pattern SET features = '{\"analysis_version\":1}' WHERE md5 = CONCAT(REPEAT('0', 31), 'b')",
    )
    .await;
    let read = server.rbms().chart_features(&known).await.unwrap();
    // The first ten are repeated. Of the others, only one can be used as it is.
    assert_eq!(read.len(), 11);
    assert_eq!(read[&md5s[9]].features["tags"], current[&md5s[9]].features["tags"]);
    assert_eq!(
        (read[&md5s[10]].is_stale, read[&md5s[10]].tag_shares().get("trill")),
        (true, Some(&0.5))
    );

    run(&server, make_old).await;
    run(
        &server,
        "UPDATE rbms_chart_pattern SET data = 'not gzip' WHERE md5 = REPEAT('0', 32)",
    )
    .await;
    let repeat = async |body: Value| {
        let request = Request::post("/admin/chart-patterns/recompute").token("hub-admin").json(body);
        server.send(&request).await.body["data"].clone()
    };
    let expected = |examined: usize, skipped: &[&String], next_after: Option<&String>, remaining: usize| {
        json!({
            "analysis_version": PATTERN_VERSION, "examined": examined, "recomputed": examined - skipped.len(), "skipped": skipped,
            "next_after": next_after, "remaining": remaining,
        })
    };
    assert_eq!(repeat(json!({ "limit": 2 })).await, expected(2, &[&md5s[0]], Some(&md5s[1]), 11));
    assert_eq!(
        repeat(json!({ "limit": 2, "after": md5s[1] })).await,
        expected(2, &[], Some(&md5s[3]), 9)
    );
    assert_eq!(repeat(json!({ "after": md5s[3] })).await, expected(8, &[], None, 1));
    server.stop().await;
}

#[tokio::test]
async fn joins_a_trace_with_its_chart() {
    let server = GameServer::start("rbms_trace_join").await;
    let mut spec = read(include_str!("../../../rbms/synthesis/contract/basic-160.spec.json"))["spec"].take();
    let trace = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 0).await;
    assert_eq!(server.send(&put_pattern(&pattern_of(&trace))).await.status, 201);
    spec["sections"].as_array_mut().unwrap().truncate(1);
    spec["sections"][0]["from_us"] = json!(0);
    spec["sections"][0]["to_us"] = json!(60_000_000);
    let insert = "INSERT INTO rbms_training_chart
                      (id, account_id, md5, sha256, title, play_level, bpm, note_count, length_ms, generator_version, spec, request,
                       profile_snapshot, bms, provider, model, created_at)
                  VALUES ('tc_a', ?, ?, ?, '', 1, 1, 1, 1, 1, ?, '{}', '{}', '', '', '', 1)";
    let insert = sqlx::query(insert).bind(OWNER);
    let insert = insert.bind(trace["chart"]["md5"].as_str()).bind(trace["chart"]["sha256"].as_str());
    insert.bind(spec.to_string()).execute(server.database()).await.unwrap();
    assert_eq!(server.send(&upload(trace.clone())).await.body["analysis"], "stored");

    let score_id = trace["score_id"].as_str().unwrap();
    let found = server.rbms().play_of_score(OWNER, score_id).await.unwrap().unwrap();
    assert!(found.play.is_training);
    let summary = serde_json::to_value(&found.summary).unwrap();
    assert_eq!(summary["pattern"], json!({ "join": "matched", "md5": trace["chart"]["md5"] }));
    let results = &summary["metrics"]["training_sections"];
    assert_eq!(
        (results.as_array().map(Vec::len), &results[0]["kind"]),
        (Some(1), &spec["sections"][0]["kind"]),
        "{summary}"
    );
    let joined = "SELECT COUNT(*) FROM rbms_play_analysis WHERE pattern_join = 'matched' AND pattern_md5 IS NOT NULL";
    assert_eq!(count(&server, joined).await, 1);
    server.stop().await;
}

#[tokio::test]
async fn reads_plays_and_repeats_only_some_of_the_old_ones() {
    let server = GameServer::start("rbms_trace_plays").await;
    let rbms = server.rbms();
    let ids = play(&server, OWNER_TOKEN, 0..12).await;
    let others = play(&server, FREE_TOKEN, 0..1).await;
    let recent = async || {
        let found = rbms.recent_plays(OWNER, 100).await.unwrap();
        (
            found.plays.iter().map(|play| play.play.score_id.clone()).collect::<Vec<_>>(),
            found.stale,
            found.failed,
        )
    };
    let latest_first: Vec<_> = ids.iter().rev().cloned().collect();
    assert_eq!(recent().await, (latest_first.clone(), 0, 0));
    assert_eq!(rbms.recent_plays(OWNER, 2).await.unwrap().plays.len(), 2);

    let first = rbms.play_of_score(OWNER, &ids[0]).await.unwrap().unwrap();
    assert_eq!(
        (first.play.max_ex_score, first.play.ex_score, first.play.is_training),
        (64, 41, false)
    );
    assert!(rbms.play_of_score(OWNER, &others[0]).await.unwrap().is_none());
    let since = first.play.played_at + 5000;
    assert_eq!(rbms.plays_since(OWNER, since, 100).await.unwrap().plays.len(), 7);
    let named = rbms.plays_of_scores(OWNER, &[&ids[3], &others[0], "sc_none"]).await.unwrap();
    assert_eq!(named.plays.len(), 1);
    drop(named);
    assert!(rbms.plays_of_scores(OWNER, &[]).await.unwrap().plays.is_empty());
    let fingerprint = rbms.plays_fingerprint(OWNER, since).await.unwrap();
    assert_eq!((fingerprint.analyses, fingerprint.latest_played_at), (7, Some(since + 6000)));
    let sha256 = &first.play.chart_sha256;
    assert_eq!(rbms.trace_count(OWNER, sha256).await.unwrap(), 12);

    // All runs have the same score, so the latest one is the best.
    let best = async |except: Option<&str>| {
        rbms.best_play(OWNER, sha256, false, except)
            .await
            .unwrap()
            .map(|best| best.play.score_id)
    };
    assert_eq!(best(None).await.as_ref(), Some(&ids[11]));
    assert_eq!(best(Some(&ids[11])).await.as_ref(), Some(&ids[10]));
    run(&server, &format!("UPDATE rbms_score SET ex_score = 60 WHERE id = '{}'", ids[4])).await;
    assert_eq!(best(None).await.as_ref(), Some(&ids[4]));
    assert!(rbms.best_play(OWNER, sha256, true, None).await.unwrap().is_none());

    run(&server, "UPDATE rbms_play_analysis SET analysis_version = 2").await;
    let (plays, stale, failed) = recent().await;
    assert_eq!((plays.as_slice(), stale, failed), (&latest_first[..10], 2, 0));
    assert_eq!(recent().await, (latest_first.clone(), 0, 0));
    for old in [
        "JSON_SET(summary, '$.pattern_analysis_version', 1)",
        "JSON_REMOVE(summary, '$.pattern_analysis_version')",
        "JSON_SET(summary, '$.analysis_version', 2)",
    ] {
        run(&server, &format!("UPDATE rbms_play_analysis SET computed_at = 1, summary = {old}")).await;
        assert_eq!(recent().await.1, 2, "{old}");
        assert_eq!(
            count(&server, "SELECT COUNT(*) FROM rbms_play_analysis WHERE computed_at = 1").await,
            3,
            "{old}"
        );
    }
    run(&server, "UPDATE rbms_score SET autoplay = TRUE").await;
    assert_eq!(recent().await, (Vec::new(), 0, 0));
    server.stop().await;
}

#[tokio::test]
async fn leaves_a_broken_trace_alone_until_a_version_goes_up() {
    let server = GameServer::start("rbms_trace_broken").await;
    let ids = play(&server, OWNER_TOKEN, 0..3).await;
    let break_second = format!("UPDATE rbms_play_trace SET data = 'not gzip' WHERE score_id = '{}'", ids[1]);
    run(&server, &break_second).await;
    run(&server, "DELETE FROM rbms_play_analysis").await;
    let recent = async || {
        let found = server.rbms().recent_plays(OWNER, 100).await.unwrap();
        (found.plays.len(), found.stale, found.failed)
    };
    let marked = "SELECT COUNT(*) FROM rbms_play_analysis
                  WHERE pattern_join = 'failed' AND analysis_version = 3 AND summary = CAST('{\"analysis_version\":3,\"pattern_analysis_version\":2,\"failed\":true}' AS JSON)";
    assert_eq!(recent().await, (2, 0, 1));
    assert_eq!(count(&server, marked).await, 1);
    // A marked trace is not read again, even though it could be by now.
    run(&server, "UPDATE rbms_play_trace broken JOIN rbms_play_trace whole ON whole.id <> broken.id SET broken.data = whole.data WHERE broken.data = 'not gzip'").await;
    assert_eq!(recent().await, (2, 0, 1));
    assert!(server.rbms().play_of_score(OWNER, &ids[1]).await.unwrap().is_none());

    let repeat = async |body: Value| {
        let request = Request::post("/admin/traces/recompute").token("hub-admin").json(body);
        server.send(&request).await.body["data"].clone()
    };
    let nothing = json!({
        "analysis_version": PLAY_VERSION, "pattern_analysis_version": PATTERN_VERSION, "examined": 0, "recomputed": 0, "skipped": [],
        "next_after": null, "remaining": 0,
    });
    assert_eq!(repeat(json!({})).await, nothing);

    let traces: Vec<String> = sqlx::query_scalar("SELECT id FROM rbms_play_trace ORDER BY id")
        .fetch_all(server.database())
        .await
        .unwrap();
    run(
        &server,
        &format!("UPDATE rbms_play_trace SET data = 'not gzip' WHERE id = '{}'", traces[0]),
    )
    .await;
    run(
        &server,
        "UPDATE rbms_play_analysis SET summary = JSON_SET(summary, '$.pattern_analysis_version', 1)",
    )
    .await;
    let usage = server.send(&Request::get("/admin/traces/usage").token("hub-admin")).await;
    assert_eq!(usage.body["data"]["analysis"]["stale"], 3);
    let first = repeat(json!({ "limit": 2 })).await;
    assert_eq!(
        (&first["examined"], &first["recomputed"], &first["remaining"]),
        (&json!(2), &json!(1), &json!(1))
    );
    assert_eq!((&first["skipped"], &first["next_after"]), (&json!([traces[0]]), &json!(traces[1])));
    let second = repeat(json!({ "limit": 2, "after": traces[1] })).await;
    assert_eq!(
        (&second["examined"], &second["next_after"], &second["remaining"]),
        (&json!(1), &json!(traces[2]), &json!(0))
    );
    assert_eq!(repeat(json!({})).await, nothing);
    server.stop().await;
}

#[tokio::test]
async fn shows_segments_only_to_rivals_who_may_see_them() {
    let server = GameServer::start("rbms_trace_sharing").await;
    let page = server.sign_in(OWNER).await;
    let sharing = Request::get("/fe/me/traces/sharing").session(&page);
    assert_eq!(
        server.send(&sharing).await.body["data"],
        json!({ "rival_segments": false, "updated_at": null })
    );
    let share = async |value: Value| {
        let request = Request::put("/fe/me/traces/sharing").session(&page).on_page();
        server.send(&request.json(json!({ "rival_segments": value }))).await
    };
    assert_eq!(refusal(&share(json!("yes")).await), (400, "VALIDATION_ERROR", "rival_segments"));

    play(&server, OWNER_TOKEN, 0..1).await;
    let sha256 = normal()["chart"]["sha256"].as_str().unwrap().to_owned();
    let seen = async |is_scratch_auto| server.rbms().rival_segments(FREE, OWNER, &sha256, is_scratch_auto).await.unwrap();
    assert_eq!(seen(false).await, RivalSegments::Hidden);
    run(
        &server,
        "INSERT INTO rbms_rival (account_id, rival_account_id) VALUES ('rbms-user-free', 'rbms-user-owner')",
    )
    .await;
    let shared = share(json!(true)).await.body["data"].clone();
    assert_eq!((&shared["rival_segments"], shared["updated_at"].is_i64()), (&json!(true), true));
    assert_eq!(server.send(&sharing).await.body["data"], shared);
    // One of them alone cannot decide this.
    assert_eq!(seen(false).await, RivalSegments::Hidden);
    run(
        &server,
        "INSERT INTO rbms_rival (account_id, rival_account_id) VALUES ('rbms-user-owner', 'rbms-user-free')",
    )
    .await;
    let RivalSegments::Shown(play) = seen(false).await else {
        panic!("both have agreed");
    };
    assert_eq!((play.ex_score, play.random.as_str()), (41, "Off"));
    assert_eq!(play.segments.iter().map(|segment| segment.notes).sum::<i64>(), 32);
    assert_eq!(seen(true).await, RivalSegments::Missing);
    assert_eq!(share(json!(false)).await.status, 200);
    assert_eq!(seen(false).await, RivalSegments::Hidden);
    server.stop().await;
}

#[tokio::test]
async fn tells_administrators_who_keeps_the_most() {
    let server = GameServer::start("rbms_trace_usage").await;
    let row = |id: &str, account: &str, size: i64| format!("('{id}', '{id}', '{account}', '', 1, 1, {size}, 10, '', 1)");
    let insert = |rows: &[String]| {
        format!(
            "INSERT INTO rbms_play_trace (id, score_id, account_id, chart_sha256, played_at, format_version, byte_size, stored_size, data, created_at) VALUES {}",
            rows.join(", ")
        )
    };
    let half = 256 * 1024 * 1024;
    run(&server, &insert(&[row("a", OWNER, half), row("b", OWNER, half), row("c", FREE, 7)])).await;
    let usage = async || server.send(&Request::get("/admin/traces/usage").token("hub-admin")).await.body["data"].clone();
    let expected = json!({
        "limits": { "traces": 5000, "bytes": 536_870_912, "near_ratio": 0.9 },
        "totals": { "users": 2, "traces": 3, "bytes": 536_870_919, "stored_bytes": 30 },
        "accounts_near": 1,
        "accounts_over": 0,
        "top": [
            { "login_id": "owner", "traces": 2, "bytes": 536_870_912, "stored_bytes": 20, "level": "near" },
            { "login_id": "Kuro_neko", "traces": 1, "bytes": 7, "stored_bytes": 10, "level": "ok" },
        ],
        "analysis": { "analysis_version": PLAY_VERSION, "pattern_analysis_version": PATTERN_VERSION, "missing": 3, "stale": 0 },
    });
    assert_eq!(usage().await, expected);

    // The answer tells the game about it.
    let trace = submit(&server, OWNER_TOKEN, SENT_BY_GAME[7], 0).await;
    let answer = server.send(&upload(trace)).await;
    assert_eq!((answer.status, &answer.body["storage"]["level"]), (201, &json!("over")));
    let usage = usage().await;
    assert_eq!((&usage["accounts_near"], &usage["accounts_over"]), (&json!(1), &json!(1)));
    run(&server, "DELETE FROM rbms_play_trace").await;
    let empty = json!({ "users": 0, "traces": 0, "bytes": 0, "stored_bytes": 0 });
    let usage = server.send(&Request::get("/admin/traces/usage").token("hub-admin")).await;
    assert_eq!(
        (&usage.body["data"]["totals"], &usage.body["data"]["accounts_near"]),
        (&empty, &json!(0))
    );
    server.stop().await;
}
