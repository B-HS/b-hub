use std::time::Duration;

use serde_json::{Value, json};
use sqlx::AssertSqlSafe;

use crate::{
    golden,
    rbms::{
        ai::{
            Provider,
            testing::{AiServer, Reply},
        },
        testing::{Answer, OWNER_TOKEN, Request},
    },
};

const OWNER: &str = "rbms-user-owner";
const FREE: &str = "rbms-user-free";
/// What the original made of runs.
const SUMMARIES: &str = include_str!("../../../../tools/compare/golden/rbms/analysis-trace-summary.json");
const NOW: i64 = 1_793_750_400_000;
const OF_PLAYER: [&str; 3] = ["/report", "/judge-habit", "/gauge-advice"];

fn path(path: &str) -> String {
    format!("/fe/me/ai{path}")
}

fn get(address: &str) -> Request {
    Request::get(&path(address))
}

fn post(address: &str) -> Request {
    Request::post(&path(address)).json(json!({}))
}

/// Every address of this file.
fn requests() -> Vec<Request> {
    let plays = ["/plays/play-0/coach", "/plays/play-0/compare"];
    let both = OF_PLAYER.into_iter().chain(plays).flat_map(|address| [get(address), post(address)]);
    both.chain([get("/profile")]).collect()
}

async fn send(server: &AiServer, session: &str, request: Request) -> Answer {
    server.game.send(&request.session(session).on_page()).await
}

async fn run(server: &AiServer, sql: &str) {
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(server.game.database()).await.unwrap();
}

/// Stores analyzed plays, given by their place among those of the original, with the latest one first. They are named after their place in
/// the list.
async fn store(server: &AiServer, account_id: &str, name: &str, runs: &[usize]) {
    let summaries: Vec<_> = golden::cases(SUMMARIES).into_iter().map(|(_, output)| output).collect();
    for (number, run) in (0..).zip(runs) {
        let (id, played_at) = (format!("{name}-{number}"), NOW - number * 1000);
        let score = "INSERT INTO rbms_score (id, account_id, chart_sha256, chart_md5, mode, played_at, pgreat, great, ex_score, notes, clear, gauge)
                     VALUES (?, ?, REPEAT('ab', 32), REPEAT('ab', 16), 'BEAT_7K', ?, 100, 50, ?, 200, 4, 2)";
        let score = sqlx::query(score).bind(&id).bind(account_id).bind(played_at).bind(250 - number);
        score.execute(server.game.database()).await.unwrap();
        let trace =
            "INSERT INTO rbms_play_trace (id, score_id, account_id, chart_sha256, chart_md5, played_at, format_version, data, created_at)
                     VALUES (?, ?, ?, REPEAT('ab', 32), REPEAT('ab', 16), ?, 1, 'not gzip', 0)";
        let trace = sqlx::query(trace).bind(&id).bind(&id).bind(account_id).bind(played_at);
        trace.execute(server.game.database()).await.unwrap();
        let analysis =
            "INSERT INTO rbms_play_analysis (trace_id, analysis_version, summary, pattern_join, computed_at) VALUES (?, 3, ?, 'absent', 5)";
        let analysis = sqlx::query(analysis).bind(&id).bind(summaries[*run].to_string());
        analysis.execute(server.game.database()).await.unwrap();
    }
}

fn say(server: &AiServer, answer: &Value) {
    server.stand_in.reply_with(&json!({
        "content": [{ "type": "text", "text": answer.to_string() }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 100, "output_tokens": 40 },
    }));
}

/// What the service was told, for a single request.
fn told(server: &AiServer) -> (String, Value) {
    let [request] = &server.stand_in.take_requests()[..] else {
        panic!("one request is enough");
    };
    let body: Value = serde_json::from_str(request.body.as_ref().unwrap()).unwrap();
    let digest = serde_json::from_str(body["messages"][0]["content"].as_str().unwrap()).unwrap();
    (body["system"].to_string(), digest)
}

#[tokio::test]
async fn only_lets_players_in_who_are_signed_in_to_the_pages() {
    let server = AiServer::start("rbms_ai_play_guards").await;
    store(&server, OWNER, "play", &[0]).await;
    let session = server.game.sign_in(OWNER).await;
    for request in requests() {
        for refused in [
            request.clone(),
            request.clone().token(OWNER_TOKEN),
            request.clone().token("hub-owner"),
            request.clone().session("unknown"),
            request
                .clone()
                .header("cookie", &format!("__Host-iidx.session={session}; hub.session={session}")),
        ] {
            let answer = server.game.send(&refused.on_page()).await;
            assert_eq!((answer.status, answer.code()), (401, "UNAUTHORIZED"));
        }
        let answer = send(&server, "hub-other", request).await;
        assert_eq!((answer.status, answer.code()), (409, "GAME_ACCOUNT_REQUIRED"));
    }
    for address in OF_PLAYER.into_iter().chain(["/plays/play-0/coach", "/plays/play-0/compare"]) {
        let foreign = post(address).session(&session).header("origin", "https://evil.example.test");
        let answer = server.game.send(&foreign).await;
        assert_eq!((answer.status, answer.code()), (403, "FORBIDDEN"), "{address}");
    }
    for session in [session.as_str(), "hub-owner"] {
        let answer = send(&server, session, get("/plays/play-0/coach")).await;
        assert_eq!(
            (answer.status, answer.headers["cache-control"].to_str().unwrap()),
            (200, "private, no-store")
        );
    }
    assert!(server.stand_in.take_requests().is_empty());
    server.stop().await;
}

#[tokio::test]
async fn nobody_sees_the_plays_of_somebody_else() {
    let server = AiServer::start("rbms_ai_play_others").await;
    let link = "UPDATE rbms_account SET user_id = 'compare-user-other' WHERE id = 'rbms-user-free'";
    sqlx::raw_sql(link).execute(server.game.database()).await.unwrap();
    server.register(FREE, Provider::Anthropic, Some("claude-test")).await;
    store(&server, OWNER, "play", &[0, 1, 2, 3, 4, 6]).await;
    let (session, other) = (server.game.sign_in(OWNER).await, server.game.sign_in(FREE).await);
    for address in [
        "/plays/play-0/coach",
        "/plays/play-0/compare",
        "/plays/missing/coach",
        "/plays/missing/compare",
    ] {
        for request in [get(address), post(address)] {
            let answer = send(&server, &other, request).await;
            assert_eq!((answer.status, answer.code()), (404, "IR_SCORE_NOT_FOUND"), "{address}");
            assert_eq!(answer.body["error"]["details"], json!({ "field": "score_id" }));
        }
    }
    let plays = async |session: &str| {
        let report = send(&server, session, get("/report")).await.body["data"]["plays"]["analyzed"].clone();
        let gauges = send(&server, session, get("/gauge-advice")).await.body["data"]["plays"]["analyzed"].clone();
        let habit = send(&server, session, get("/judge-habit")).await.body["data"]["trace_timing"]["plays"].clone();
        let profile = send(&server, session, get("/profile")).await.body["data"]["window"]["plays"].clone();
        [report, gauges, habit, profile]
    };
    assert_eq!(plays(&other).await, [0, 0, 0, 0]);
    assert_eq!(plays(&session).await[..3], [6, 6, 6]);
    assert!(server.stand_in.take_requests().is_empty());
    server.stop().await;
}

#[tokio::test]
async fn refuses_what_it_cannot_read() {
    let server = AiServer::start("rbms_ai_play_input").await;
    store(&server, OWNER, "play", &[0]).await;
    let session = server.game.sign_in(OWNER).await;
    for id in ["a%20b", &"x".repeat(37), "%ED%95%9C"] {
        for request in [get(&format!("/plays/{id}/coach")), post(&format!("/plays/{id}/compare"))] {
            let answer = send(&server, &session, request).await;
            assert_eq!(
                (answer.status, &answer.body["error"]["details"]["field"]),
                (400, &json!("scoreId")),
                "{id}"
            );
        }
    }
    for (query, field) in [
        ("against=friend", "against"),
        ("against=rival&rival=a%20b", "rival"),
        ("rival=", "rival"),
    ] {
        let answer = send(&server, &session, get(&format!("/plays/play-0/compare?{query}"))).await;
        assert_eq!(
            (answer.status, &answer.body["error"]["details"]["field"]),
            (400, &json!(field)),
            "{query}"
        );
    }
    let compare = |body: Value| Request::post(&path("/plays/play-0/compare")).json(body);
    for (body, field) in [
        (json!({ "against": null }), "against"),
        (json!({ "rival": null }), "rival"),
        (json!([]), "body"),
    ] {
        let answer = send(&server, &session, compare(body)).await;
        assert_eq!((answer.status, &answer.body["error"]["details"]["field"]), (400, &json!(field)));
    }
    let answer = send(&server, &session, compare(json!({ "more": "x".repeat(5000) }))).await;
    assert_eq!((answer.status, answer.code()), (413, "IR_PAYLOAD_TOO_LARGE"));
    server.stop().await;
}

#[tokio::test]
async fn does_not_ask_about_too_little() {
    let server = AiServer::start("rbms_ai_play_little").await;
    server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
    let session = server.game.sign_in(OWNER).await;
    // One play has other keys, and the score that comes with the server has no trace.
    store(&server, OWNER, "play", &[0, 21, 1, 2]).await;
    for address in OF_PLAYER.into_iter().chain([
        "/plays/play-1/coach",
        "/plays/sc_seed-owner-1/coach",
        "/plays/play-1/compare",
        "/plays/sc_seed-owner-1/compare",
    ]) {
        let answer = send(&server, &session, post(address)).await;
        assert_eq!((answer.status, answer.code()), (422, "AI_NOT_ENOUGH_DATA"), "{address}");
        assert_eq!(answer.body["error"]["details"], json!({ "reason": "not_enough_data" }));
    }
    for (address, need) in [
        ("/report", "traced_plays"),
        ("/judge-habit", "recent_plays"),
        ("/gauge-advice", "traced_plays"),
        ("/plays/play-1/coach", "play_metrics"),
        ("/plays/sc_seed-owner-1/coach", "play_trace"),
        ("/plays/sc_seed-owner-1/compare", "play_trace"),
    ] {
        let answer = send(&server, &session, get(address)).await;
        assert_eq!(
            (answer.status, &answer.body["data"]["notice"]["need"]),
            (200, &json!(need)),
            "{address}"
        );
    }
    assert!(server.stand_in.take_requests().is_empty());
    server.stop().await;
}

#[tokio::test]
async fn shows_what_the_ai_said_until_something_changes() {
    let server = AiServer::start("rbms_ai_play_answers").await;
    server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
    let session = server.game.sign_in(OWNER).await;
    // The first and the last one are of the same chart, so that they can be compared.
    store(&server, OWNER, "play", &[14, 1, 2, 3, 4, 6, 7, 8, 9, 10, 11, 19]).await;
    let insight = |key: &str| json!({ "key": key, "title": " t ", "body": " b ", "tone": "neutral" });
    let answers = [
        (
            "/report",
            json!({
                "headline": " h ", "strengths": [], "weaknesses": [], "habits": [insight("timing.bias"), insight("made.up")],
                "practice_focus": [], "caveats": ["c"],
            }),
            "/habits",
            json!([{ "key": "timing.bias", "title": "t", "body": "b", "tone": "neutral" }]),
        ),
        (
            "/judge-habit",
            json!({
                "summary": "s", "offset_direction": "earlier", "offset_reasoning": "o", "green_direction": "keep", "green_reasoning": "g",
                "notes": [insight("timing.offset")],
            }),
            "/summary",
            json!("s"),
        ),
        (
            "/gauge-advice",
            json!({ "summary": "s", "gauge_advice": [
                { "gauge": "hazard", "reasoning": "r" }, { "gauge": "normal", "reasoning": " r " },
            ], "option_advice": [] }),
            "/gauge_advice",
            json!([{ "gauge": "normal", "reasoning": "r" }]),
        ),
        (
            "/plays/play-6/coach",
            json!({ "summary": "s", "segments": [], "next_try": "n" }),
            "/summary",
            json!("s"),
        ),
        (
            "/plays/play-11/compare",
            json!({ "summary": "s", "gaps": [], "takeaway": "t" }),
            "/summary",
            json!("s"),
        ),
    ];
    for (address, mut answer, place, kept) in answers {
        // These have to be about parts of the play.
        let view = send(&server, &session, get(address)).await.body["data"].clone();
        assert_eq!((&view["ai"], &view["notice"]), (&Value::Null, &Value::Null), "{address}");
        if let Some(id) = view["analysis"]["problem_segments"].get(0) {
            answer["segments"] = json!([{ "segment_id": id, "diagnosis": "d", "advice": "a" }]);
        }
        if let Some(id) = view["gap_segments"].get(0) {
            answer["gaps"] = json!([{ "segment_id": id, "explanation": "e" }]);
        }
        say(&server, &answer);
        let written = send(&server, &session, post(address).header("accept-language", "ja")).await;
        assert_eq!(written.status, 200, "{address}: {}", written.body);
        let mut written = written.body["data"].clone();
        assert_eq!((written["output"].pointer(place), &written["cached"]), (Some(&kept), &json!(false)));
        let (system, digest) = told(&server);
        assert!(system.contains("All text is Japanese"), "{system}");
        assert!(digest.is_object());

        written["cached"] = true.into();
        for (language, is_current) in [("ja", true), ("en", false)] {
            let shown = send(&server, &session, get(address).header("accept-language", language)).await;
            written["is_current"] = is_current.into();
            assert_eq!(shown.body["data"]["ai"], written, "{address} {language}");
        }
        written["is_current"] = true.into();
        let again = send(&server, &session, post(address).header("accept-language", "ja")).await;
        assert_eq!(again.body["data"], written);
        assert!(server.stand_in.take_requests().is_empty());
    }

    // An answer without anything that the digest backs is not kept.
    say(
        &server,
        &json!({ "summary": "s", "gauge_advice": [{ "gauge": "hazard", "reasoning": "r" }], "option_advice": [] }),
    );
    let refused = send(&server, &session, post("/gauge-advice")).await;
    assert_eq!((refused.status, refused.code()), (502, "AI_OUTPUT_INVALID"));
    let stored = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM rbms_ai_result");
    assert_eq!(stored.fetch_one(server.game.database()).await.unwrap(), 5);
    server.stop().await;
}

#[tokio::test]
async fn compares_the_parts_of_rivals_only_with_their_consent() {
    let server = AiServer::start("rbms_ai_play_rivals").await;
    server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
    let session = server.game.sign_in(OWNER).await;
    store(&server, OWNER, "play", &[14]).await;
    store(&server, FREE, "rival", &[19]).await;
    run(
        &server,
        &format!(
            "INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score, minbp)
             VALUES (REPEAT('ab', 32), '{FREE}', 'rival-0', 6, 77, 2)"
        ),
    )
    .await;
    let address = "/plays/play-0/compare?against=rival&rival=Kuro_neko";
    let ask = async || {
        let body = json!({ "against": "rival", "rival": "Kuro_neko" });
        send(&server, &session, Request::post(&path("/plays/play-0/compare")).json(body)).await
    };
    let link = |from: &str, to: &str| format!("INSERT INTO rbms_rival (account_id, rival_account_id) VALUES ('{from}', '{to}')");
    let share = |is_on: bool| {
        format!("REPLACE INTO rbms_play_share_setting (account_id, rival_segments, updated_at) VALUES ('{FREE}', {is_on}, 1)")
    };
    for (change, reason, mode, allows) in [
        (share(true), json!("not_a_rival"), "none", None),
        (link(OWNER, FREE), json!("rival_not_sharing"), "totals", Some(false)),
        (link(FREE, OWNER), Value::Null, "segments", Some(true)),
        (share(false), json!("rival_not_sharing"), "totals", Some(false)),
    ] {
        run(&server, &change).await;
        let view = send(&server, &session, get(address)).await.body["data"].clone();
        assert_eq!((&view["reason"], &view["mode"]), (&reason, &json!(mode)), "{change}");
        assert_eq!(
            view["rivals"].get(0).map(|rival| rival["allows_segments"] == true),
            allows,
            "{change}"
        );
        assert_eq!(view["target"].get("score_id").unwrap_or(&Value::Null), &Value::Null);
        if mode == "segments" {
            let gap = view["gap_segments"][0].clone();
            say(
                &server,
                &json!({ "summary": "s", "gaps": [{ "segment_id": gap, "explanation": "e" }], "takeaway": "t" }),
            );
            assert_eq!(ask().await.status, 200);
            // The service hears nothing of the rival but that there is one.
            let (_, digest) = told(&server);
            assert_eq!(digest["target"], json!({ "key": "target", "who": "rival" }));
        } else {
            assert_eq!(view["segments"], json!([]), "{change}");
            assert_eq!(ask().await.code(), "AI_NOT_ENOUGH_DATA");
            assert!(server.stand_in.take_requests().is_empty());
        }
    }
    server.stop().await;
}

#[tokio::test]
async fn goes_on_without_plays_that_cannot_be_read() {
    let server = AiServer::start("rbms_ai_play_broken").await;
    let session = server.game.sign_in(OWNER).await;
    store(&server, OWNER, "play", &[0, 1, 2]).await;
    run(&server, "DELETE FROM rbms_play_analysis WHERE trace_id = 'play-0'").await;
    for _ in 0..2 {
        let report = send(&server, &session, get("/report")).await.body["data"].clone();
        let plays = &report["plays"];
        assert_eq!(
            (&plays["analyzed"], &plays["stale"], &plays["failed"]),
            (&json!(2), &json!(0), &json!(1))
        );
        let plays = send(&server, &session, get("/gauge-advice")).await.body["data"]["plays"].clone();
        assert_eq!((&plays["analyzed"], &plays["failed"]), (&json!(2), &json!(1)));
        let coach = send(&server, &session, get("/plays/play-0/coach")).await;
        assert_eq!((coach.status, &coach.body["data"]["notice"]["need"]), (200, &json!("play_trace")));
        let compare = send(&server, &session, get("/plays/play-0/compare")).await;
        assert_eq!((compare.status, &compare.body["data"]["mode"]), (200, &json!("totals")));
    }
    server.stop().await;
}

#[tokio::test]
async fn holds_one_list_of_plays_at_a_time() {
    let server = AiServer::start("rbms_ai_play_room").await;
    let session = server.game.sign_in(OWNER).await;
    store(&server, OWNER, "play", &[0, 1, 2, 3, 4, 6]).await;
    let room = &server.game.rbms().room;
    let mut places = Vec::new();
    while let Ok(place) = room.plays(&format!("reader-{}", places.len())).await {
        places.push(place);
    }
    let answer = send(&server, &session, get("/report")).await;
    assert_eq!((answer.status, answer.code()), (503, "SERVICE_UNAVAILABLE"));
    assert!(answer.headers.contains_key("retry-after"));
    // With room for a single list everything works, because the first one is gone before the profile needs another.
    let taken = places.len();
    places.pop();
    for address in OF_PLAYER
        .into_iter()
        .chain(["/plays/play-0/coach", "/plays/play-0/compare", "/profile"])
    {
        run(&server, "DELETE FROM rbms_play_profile").await;
        assert_eq!(send(&server, &session, get(address)).await.status, 200, "{address}");
    }
    drop(places);
    let mut places = Vec::new();
    for number in 0..taken {
        places.push(room.plays(&format!("reader-{number}")).await.unwrap());
    }
    server.stop().await;
}

#[tokio::test]
async fn limits_every_feature_on_its_own() {
    let server = AiServer::start("rbms_ai_play_limits").await;
    let session = server.game.sign_in(OWNER).await;
    // Those that are refused for another reason count too.
    let (read, ask) = (|| get("/plays/a%20b/coach"), || post("/plays/a%20b/coach"));
    for _ in 0..30 {
        assert_eq!(send(&server, &session, read()).await.status, 400);
        assert_eq!(send(&server, &session, ask()).await.status, 400);
    }
    for request in [read(), ask()] {
        let answer = send(&server, &session, request).await;
        assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
    }
    assert_eq!(send(&server, &session, get("/plays/a%20b/compare")).await.status, 400);
    assert_eq!(send(&server, &session, get("/profile")).await.status, 200);
    let other = server.game.sign_in(FREE).await;
    assert_eq!(send(&server, &other, read()).await.status, 400);
    server.stop().await;
}

#[tokio::test]
async fn keeps_an_answer_for_whoever_left() {
    let server = AiServer::start("rbms_ai_play_left").await;
    server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
    let session = server.game.sign_in(OWNER).await;
    store(&server, OWNER, "play", &[0, 1]).await;
    let view = send(&server, &session, get("/plays/play-0/coach")).await.body["data"].clone();
    let id = &view["analysis"]["problem_segments"][0];
    let answer = json!({ "summary": "s", "segments": [{ "segment_id": id, "diagnosis": "d", "advice": "a" }], "next_try": "n" });
    server.stand_in.reply(Reply {
        body: json!({ "content": [{ "type": "text", "text": answer.to_string() }], "stop_reason": "end_turn" }).to_string(),
        delay: Duration::from_millis(1500),
        ..Reply::default()
    });
    let left = tokio::time::timeout(Duration::from_secs(1), send(&server, &session, post("/plays/play-0/coach"))).await;
    assert!(left.is_err());
    server.game.server.settle().await;
    let shown = send(&server, &session, get("/plays/play-0/coach")).await;
    assert_eq!(shown.body["data"]["ai"]["output"]["summary"], "s");
    server.stop().await;
}
