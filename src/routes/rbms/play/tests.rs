use std::time::Duration;

use futures_util::future::join_all;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::rbms::{
    room::Kind,
    testing::{Answer, FREE_TOKEN, GameServer, OWNER_TOKEN, Request},
};

const ADMIN_TOKEN: &str = "rbms_token-of-the-admin";
const PLAYED_AT: i64 = 1_790_000_000_000;

macro_rules! sent_by_game {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../../contract/rbms/client-requests/score-", $name, ".json")),
        )
    };
}

/// What the original answered to the runs in the contract, sent in this order a second apart: the place, the best score before, the
/// sentence, the flags, and whether the run became the best one.
type Expected = (Option<i64>, Option<i64>, &'static str, &'static str, bool);
const SENT_BY_GAME: [((&str, &str), Expected); 17] = [
    (sent_by_game!("14k-2p"), (Some(1), None, "saved", "UNKNOWN_BUILD", true)),
    (sent_by_game!("abandoned"), (Some(1), None, "saved", "UNKNOWN_BUILD", true)),
    (
        sent_by_game!("autoplay"),
        (
            None,
            Some(10),
            "recorded (unranked: autoplay,unknown_build)",
            "AUTOPLAY UNKNOWN_BUILD",
            false,
        ),
    ),
    (sent_by_game!("bad"), (Some(1), Some(10), "saved", "UNKNOWN_BUILD", true)),
    (sent_by_game!("charge-note"), (Some(1), None, "saved", "UNKNOWN_BUILD", true)),
    (
        sent_by_game!("empty-poor-exceeds-poor"),
        (Some(1), Some(29), "saved", "UNKNOWN_BUILD", true),
    ),
    (sent_by_game!("failed"), (Some(2), Some(58), "saved", "UNKNOWN_BUILD", false)),
    (
        sent_by_game!("hell-charge-note"),
        (Some(1), Some(20), "saved", "UNKNOWN_BUILD", false),
    ),
    (sent_by_game!("long-note"), (Some(2), Some(20), "saved", "UNKNOWN_BUILD", false)),
    (
        sent_by_game!("max-with-empty-poor"),
        (Some(1), Some(58), "saved", "UNKNOWN_BUILD", true),
    ),
    (sent_by_game!("normal"), (Some(2), Some(64), "saved", "UNKNOWN_BUILD", false)),
    (sent_by_game!("popn-9k"), (Some(1), None, "saved", "UNKNOWN_BUILD", true)),
    (
        sent_by_game!("scratch-auto"),
        (Some(2), None, "saved (scratch auto)", "SCRATCH_AUTO UNKNOWN_BUILD", true),
    ),
    (
        sent_by_game!("scratch-auto-hard"),
        (Some(2), Some(33), "saved (scratch auto)", "SCRATCH_AUTO UNKNOWN_BUILD", true),
    ),
    (sent_by_game!("sync-resend"), (Some(2), Some(64), "saved", "UNKNOWN_BUILD", false)),
    (sent_by_game!("trace-normal"), (Some(2), Some(64), "saved", "UNKNOWN_BUILD", false)),
    (
        sent_by_game!("widened-judge"),
        (
            None,
            Some(64),
            "recorded (unranked: assist,judge_width,unknown_build)",
            "ASSIST JUDGE_WIDTH UNKNOWN_BUILD",
            false,
        ),
    ),
];

fn hash(digit: &str) -> String {
    digit.repeat(64)
}

/// A run of `owner` on the chart whose hashes repeat a digit.
fn run(digit: &str, clear: &str, pgreat: i64, seconds: i64) -> Value {
    json!({
        "chart": { "md5": digit.repeat(32), "sha256": hash(digit), "title": "제목" },
        "player": { "id": "owner" },
        "mode": "BEAT_7K",
        "clear": clear,
        "ex_score": 0,
        "judge": {
            "pgreat": pgreat, "great": 1000 - pgreat, "good": 0, "bad": 0, "poor": 0, "miss": 0, "fast": 0, "slow": 0, "combobreak": 0
        },
        "total_notes": 1000,
        "options": { "gauge": "Hard", "random": "Off", "scratch_auto": false, "lntype": 0, "input_device": "keyboard", "assist": [] },
        "played_at": PLAYED_AT + seconds * 1000,
    })
}

fn with(mut body: Value, field: &str, value: Value) -> Value {
    body[field] = value;
    body
}

fn submit(body: Value) -> Request {
    Request::post("/scores").token(OWNER_TOKEN).json(body)
}

fn refusal(answer: &Answer) -> (u16, &str, &str) {
    let field = answer.body["error"]["details"]["field"].as_str().unwrap_or_default();
    (answer.status, answer.code(), field)
}

async fn count(server: &GameServer, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(server.database()).await.unwrap()
}

#[tokio::test]
async fn answers_the_game_like_the_original() {
    let server = GameServer::start("rbms_play_contract").await;
    let mut ids = Vec::new();
    for is_repeated in [false, true] {
        for (index, ((name, body), (rank, previous, message, flags, is_new_best))) in SENT_BY_GAME.into_iter().enumerate() {
            let mut body: Value = serde_json::from_str(body).unwrap();
            body["player"]["id"] = "owner".into();
            body["played_at"] = (body["played_at"].as_i64().unwrap() + i64::try_from(index).unwrap() * 1000).into();
            let answer = server.send(&submit(body)).await;
            let flags: Vec<_> = flags.split(' ').collect();
            if is_repeated {
                assert_eq!(answer.status, 200, "{name}");
                assert_eq!(answer.body["message"], "duplicate submission ignored");
                assert_eq!(
                    (&answer.body["score_id"], &answer.body["flags"]),
                    (&ids[index], &json!(flags)),
                    "{name}"
                );
                continue;
            }
            assert_eq!(answer.status, 201, "{name}: {}", answer.body);
            let id = answer.body["score_id"].clone();
            assert!(id.as_str().unwrap().starts_with("sc_"));
            let expected = json!({
                "accepted": true, "rank": rank, "previous_best": previous, "message": message, "ranked": rank.is_some(), "flags": flags,
                "is_new_best": is_new_best, "score_id": id,
            });
            assert_eq!(answer.body.to_string(), expected.to_string(), "{name}");
            ids.push(id);
        }
    }

    let replay: Value = serde_json::from_str(include_str!("../../../../contract/rbms/client-requests/replay-random.json")).unwrap();
    let path = format!("/charts/{}/replays", replay["chart"]["sha256"].as_str().unwrap());
    let answer = server.send(&Request::post(&path).token(OWNER_TOKEN).json(replay.clone())).await;
    assert_eq!((answer.status, &answer.body["event_count"]), (201, &json!(58)));
    let stored = server
        .send(&Request::get(&format!("/replays/{}", answer.body["id"].as_str().unwrap())))
        .await;
    for field in [
        "format",
        "mode",
        "random",
        "random_p2",
        "seed",
        "lntype",
        "offset_ms",
        "judge_rate",
        "gauge",
        "events",
        "duration_us",
    ] {
        assert_eq!(stored.body[field], replay[field], "{field}");
    }

    let setting: Value = serde_json::from_str(include_str!("../../../../contract/rbms/client-requests/settings-blob.json")).unwrap();
    let path = "/players/owner/settings/player";
    let answer = server.send(&Request::put(path).token(OWNER_TOKEN).json(setting.clone())).await;
    assert_eq!(answer.status, 200);
    let stored = server.send(&Request::get(path).token(OWNER_TOKEN)).await;
    assert_eq!(
        (&stored.body["content"], &stored.body["updated_at"]),
        (&setting["content"], &answer.body["updated_at"])
    );
    server.stop().await;
}

/// Every address with whom it lets in, so that none is forgotten.
#[tokio::test]
async fn lets_in_only_those_who_may() {
    let server = GameServer::start("rbms_play_permissions").await;
    let page = server.sign_in("rbms-user-owner").await;
    let score = run("c", "Hard", 900, 0);
    let replays = format!("/charts/{}/replays", "ab".repeat(16));
    let build = json!({ "sha256": hash("d") });
    let blocked = json!({ "source": { "id": "a", "label": "a" }, "charts": [{ "md5": "d".repeat(32), "sha256": hash("d"), "path": "d" }] });
    let foreign_cookie = |request: &Request| {
        request
            .clone()
            .header("cookie", &format!("__Host-iidx.session={page}; hub.session={page}"))
    };

    // Only the token of the game counts.
    let game = [
        submit(score.clone()),
        Request::post(&replays).token(OWNER_TOKEN).json(json!({ "events": [] })),
    ];
    // The game and the page of the player, but nobody else.
    let own = [
        Request::get("/players/owner/rival-overtakes"),
        Request::put("/players/owner/rivals").json(json!({ "rivals": [] })),
        Request::put("/players/owner/settings/player").json(json!({ "content": "()" })),
        Request::get("/players/owner/settings/player"),
    ];
    let pages = [Request::get("/fe/me/settings")];
    let sessions = [Request::get("/admin/builds"), Request::post("/admin/builds").json(build)];
    let scripts = [
        Request::get("/admin/chart-blocklist"),
        Request::put("/admin/chart-blocklist").json(blocked),
    ];

    for request in own.iter().chain(&pages).chain(&sessions).chain(&scripts) {
        for request in [request.clone(), foreign_cookie(request), request.clone().token("rbms_unknown")] {
            assert_eq!(server.send(&request).await.code(), "UNAUTHORIZED");
        }
        assert_eq!(server.send(&request.clone().on_page()).await.status, 401);
    }
    for request in &game {
        assert_eq!(server.send(request).await.status, 201);
        for session in [page.as_str(), "hub-owner", "hub-admin"] {
            let mut request = request.clone().session(session).on_page();
            request = request.header("authorization", "");
            assert_eq!(server.send(&request).await.code(), "UNAUTHORIZED");
        }
        for token in ["hub-owner", "hub-admin", "rbms_revoked-token-of-the-owner"] {
            assert_eq!(server.send(&request.clone().token(token)).await.code(), "UNAUTHORIZED", "{token}");
        }
    }
    for request in &own {
        for token in [FREE_TOKEN, ADMIN_TOKEN] {
            assert_eq!(server.send(&request.clone().token(token)).await.code(), "FORBIDDEN", "{token}");
        }
        assert_eq!(
            server.send(&request.clone().session("hub-admin").on_page()).await.code(),
            "FORBIDDEN"
        );
        assert_eq!(
            server.send(&request.clone().session("hub-other").on_page()).await.code(),
            "GAME_ACCOUNT_REQUIRED"
        );
        assert_eq!(server.send(&request.clone().token(OWNER_TOKEN)).await.status, 200);
        for session in [page.as_str(), "hub-owner"] {
            assert_eq!(server.send(&request.clone().session(session).on_page()).await.status, 200);
        }
    }
    assert_eq!(
        server.send(&pages[0].clone().session(&page)).await.body["data"]["keys"][0]["key"],
        "player"
    );
    assert_eq!(server.send(&pages[0].clone().token(OWNER_TOKEN)).await.status, 401);
    // Passwords and tokens of the game make nobody an administrator.
    let admin_page = server.sign_in("rbms-user-admin").await;
    for request in &sessions {
        for session in [admin_page.as_str(), "hub-owner"] {
            assert_eq!(server.send(&request.clone().session(session).on_page()).await.code(), "FORBIDDEN");
        }
        for token in [ADMIN_TOKEN, "hub-admin"] {
            assert_eq!(server.send(&request.clone().token(token)).await.code(), "UNAUTHORIZED");
        }
        assert!(server.send(&request.clone().session("hub-admin").on_page()).await.status < 300);
    }
    for request in &scripts {
        assert_eq!(
            server.send(&request.clone().session("hub-admin").on_page()).await.code(),
            "UNAUTHORIZED"
        );
        assert_eq!(server.send(&request.clone().token(ADMIN_TOKEN)).await.code(), "UNAUTHORIZED");
        assert_eq!(server.send(&request.clone().token("hub-owner")).await.code(), "FORBIDDEN");
        assert_eq!(server.send(&request.clone().token("hub-admin")).await.status, 200);
    }
    // Other pages change nothing with the cookie of a visitor.
    for request in [&own[1], &own[2], &sessions[1]] {
        let request = request.clone().session("hub-admin").header("origin", "https://evil.example.test");
        assert_eq!(server.send(&request).await.code(), "FORBIDDEN");
    }
    let added_by = "SELECT COUNT(*) FROM rbms_chart_blocklist WHERE added_by_account_id = 'rbms-user-admin'";
    assert_eq!(count(&server, added_by).await, 1);
    server.stop().await;
}

#[tokio::test]
async fn lets_everybody_read_what_is_public() {
    let server = GameServer::start("rbms_play_public").await;
    let chart = "ab".repeat(32);
    let paths = [
        (format!("/charts/{chart}/ranking"), json!([])),
        (format!("/charts/{chart}/best?player=owner"), Value::Null),
        (format!("/charts/{chart}/replays"), json!([])),
        ("/players/owner/rivals".to_owned(), json!([])),
    ];
    for (path, expected) in &paths {
        for request in [
            Request::get(path),
            Request::get(path).token("rbms_unknown"),
            Request::get(path).session("unknown"),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, &answer.body), (200, expected), "{path}");
        }
    }
    assert_eq!(server.send(&Request::get("/players/owner")).await.body["total_plays"], 2);
    let history = server.send(&Request::get("/players/OWNER/scores?limit=1")).await;
    assert_eq!(
        (&history.body[0]["ex_score"], &history.body[0]["rank"]),
        (&json!(1800), &Value::Null)
    );
    for path in ["/players/nobody", "/players/nobody/scores", "/players/nobody/rivals"] {
        assert_eq!(refusal(&server.send(&Request::get(path)).await), (404, "IR_PLAYER_NOT_FOUND", ""));
    }
    assert_eq!(
        refusal(&server.send(&Request::get("/replays/rp_none")).await).1,
        "IR_REPLAY_NOT_FOUND"
    );
    assert_eq!(
        refusal(&server.send(&Request::get("/charts/AB/ranking")).await).1,
        "IR_CHART_NOT_FOUND"
    );
    let gone = [
        Request::get(&format!("/charts/{chart}")),
        Request::get("/scores/sc_seed-owner-1"),
        Request::get("/charts?md5=a"),
    ];
    for request in gone {
        assert_eq!(server.send(&request).await.status, 404);
    }
    server.stop().await;
}

#[tokio::test]
async fn writes_down_what_it_refuses() {
    let server = GameServer::start("rbms_play_refusals").await;
    let block = "INSERT INTO rbms_chart_blocklist (sha256, md5, source_id, source_label, path)
                 VALUES (REPEAT('b', 64), REPEAT('b', 32), 'a', 'a', 'a')";
    sqlx::raw_sql(block).execute(server.database()).await.unwrap();
    let good = || run("c", "Hard", 900, 0);
    let refusals = [
        (json!({}), (400, "VALIDATION_ERROR", "chart")),
        (with(good(), "api_version", json!(2)), (400, "IR_API_VERSION_UNSUPPORTED", "")),
        (with(good(), "player", json!({ "id": "guest" })), (403, "FORBIDDEN", "")),
        (
            with(good(), "played_at", json!(9_000_000_000_000_i64)),
            (400, "VALIDATION_ERROR", "played_at"),
        ),
        (
            with(good(), "chart", json!({ "sha256": "ab" })),
            (400, "VALIDATION_ERROR", "chart.sha256"),
        ),
        (
            with(good(), "chart", json!({ "md5": "b".repeat(32), "sha256": hash("e") })),
            (422, "IR_CHART_BLOCKED", ""),
        ),
        (run("b", "Hard", 900, 0), (422, "IR_CHART_BLOCKED", "")),
        (with(good(), "ex_score", json!(1)), (400, "VALIDATION_ERROR", "ex_score")),
        (with(good(), "clear", json!("Max")), (400, "VALIDATION_ERROR", "clear")),
    ];
    let expected = i64::try_from(refusals.len()).unwrap();
    for (body, refused) in refusals {
        let answer = server.send(&submit(body.clone()).header("user-agent", &"a".repeat(300))).await;
        assert_eq!(refusal(&answer), refused, "{body}");
    }
    let recorded = "SELECT COUNT(*) FROM rbms_submission_audit WHERE account_id = 'rbms-user-owner' AND accepted = FALSE
                    AND score_id IS NULL AND LENGTH(user_agent) = 255";
    assert_eq!(count(&server, recorded).await, expected);
    let too_large = with(good(), "extra", json!({ "text": "a".repeat(256 * 1024) }));
    assert_eq!(refusal(&server.send(&submit(too_large)).await), (413, "IR_PAYLOAD_TOO_LARGE", ""));
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_chart").await, 1);
    server.stop().await;
}

/// The game remembers a refusal and never sends the run again, so a failure of the server must not look like one.
#[tokio::test]
async fn never_blames_the_game_for_a_failure_of_the_server() {
    let server = GameServer::start("rbms_play_failures").await;
    sqlx::raw_sql("RENAME TABLE rbms_score TO rbms_lost_score, rbms_replay TO rbms_lost_replay, rbms_setting_blob TO rbms_lost_blob")
        .execute(server.database())
        .await
        .unwrap();
    let requests = [
        submit(run("c", "Hard", 900, 0)),
        Request::post(&format!("/charts/{}/replays", hash("a")))
            .token(OWNER_TOKEN)
            .json(json!({ "events": [] })),
        Request::put("/players/owner/settings/player")
            .token(OWNER_TOKEN)
            .json(json!({ "content": "" })),
        Request::get("/players/owner/settings/player").token(OWNER_TOKEN),
        Request::get(&format!("/charts/{}/ranking", "ab".repeat(32))),
    ];
    for request in requests {
        assert_eq!(refusal(&server.send(&request).await), (500, "INTERNAL_ERROR", ""));
    }
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_submission_audit").await, 0);
    server.stop().await;
}

#[tokio::test]
async fn keeps_the_better_of_two_runs_that_arrive_together() {
    let server = GameServer::start("rbms_play_race").await;
    let rounds = join_all((0..20).map(async |round: i64| {
        let digit = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "c"][usize::try_from(round % 10).unwrap()];
        let (high, low) = (run(digit, "Hard", 900, round + 100), run(digit, "Hard", 500, round + 200));
        let (first, second) = if round % 2 == 0 { (high, low) } else { (low, high) };
        let (first, second) = (submit(first), submit(second));
        let (first, second) = tokio::join!(server.send(&first), server.send(&second));
        assert_eq!((first.status, second.status), (201, 201), "{} {}", first.body, second.body);
    }));
    rounds.await;
    let best = "SELECT COUNT(*) FROM rbms_chart_best best JOIN rbms_score score ON score.id = best.score_id
                WHERE best.ex_score = 1900 AND score.ex_score = 1900 AND score.pgreat = 900";
    assert_eq!(count(&server, best).await, 10);
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_chart_best").await, 10);
    server.stop().await;
}

/// The original failed here every time, and the game sent the run again and again.
#[tokio::test]
async fn stores_a_run_whose_md5_belongs_to_another_chart() {
    let server = GameServer::start("rbms_play_md5").await;
    let nameless = "INSERT INTO rbms_chart (sha256, md5, title, artist, mode, notes) VALUES
        (REPEAT('1', 64), NULL, '', '', 'BEAT_7K', 1000), (REPEAT('2', 64), '', '', '', 'BEAT_7K', 1000)";
    sqlx::raw_sql(nameless).execute(server.database()).await.unwrap();
    // One that has never been played is not there at all.
    for (digit, seconds) in [("1", 1), ("2", 2), ("3", 3)] {
        let mut body = run(digit, "Hard", 900, seconds);
        body["chart"]["md5"] = "ab".repeat(16).into();
        for status in [201, 200] {
            let answer = server.send(&submit(body.clone())).await;
            assert_eq!(answer.status, status, "{digit}: {}", answer.body);
        }
    }
    let charts = sqlx::query!("SELECT sha256, md5, title FROM rbms_chart ORDER BY sha256");
    let charts = charts.fetch_all(server.database()).await.unwrap().into_iter();
    let charts: Vec<_> = charts.map(|chart| (chart.sha256, chart.md5, chart.title)).collect();
    let expected = [
        ("1".repeat(64), None, "제목"),
        ("2".repeat(64), Some(String::new()), "제목"),
        ("3".repeat(64), None, "제목"),
        ("ab".repeat(32), Some("ab".repeat(16)), "첫 곡"),
    ];
    assert_eq!(charts, expected.map(|(sha256, md5, title)| (sha256, md5, title.to_owned())));

    // A MD5 of its own still fills the gap.
    assert_eq!(server.send(&submit(run("1", "Hard", 900, 9))).await.status, 201);
    let filled = "SELECT COUNT(*) FROM rbms_chart WHERE sha256 = REPEAT('1', 64) AND md5 = REPEAT('1', 32)";
    assert_eq!(count(&server, filled).await, 1);
    server.stop().await;
}

#[tokio::test]
async fn stores_runs_that_arrive_together_on_a_new_chart_whose_md5_is_taken() {
    let server = GameServer::start("rbms_play_md5_race").await;
    for digit in ["1", "2", "3", "4"] {
        let requests: Vec<_> = (0..12)
            .map(|seconds| {
                let mut body = run(digit, "Hard", 900, seconds);
                body["chart"]["md5"] = "ab".repeat(16).into();
                submit(body)
            })
            .collect();
        for answer in join_all(requests.iter().map(|request| server.send(request))).await {
            assert_eq!(answer.status, 201, "{digit}: {}", answer.body);
        }
    }
    let charts = "SELECT COUNT(*) FROM rbms_chart WHERE md5 IS NULL AND title = '제목'";
    assert_eq!(count(&server, charts).await, 4);
    let owner = "SELECT COUNT(*) FROM rbms_chart WHERE sha256 = REPEAT('ab', 32) AND md5 = REPEAT('ab', 16) AND title = '첫 곡'";
    assert_eq!(count(&server, owner).await, 1);
    server.stop().await;
}

/// The original failed here, and the game had to send the run once more.
#[tokio::test]
async fn takes_a_run_that_arrives_twice_at_once_for_the_same() {
    let server = GameServer::start("rbms_play_twice").await;
    let request = submit(run("c", "Hard", 900, 0));
    let answers = join_all((0..8).map(|_| server.send(&request))).await;
    let mut statuses: Vec<_> = answers.iter().map(|answer| answer.status).collect();
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 200, 200, 200, 200, 200, 200, 201]);
    let ids: Vec<_> = answers.iter().map(|answer| &answer.body["score_id"]).collect();
    assert!(ids.iter().all(|id| *id == ids[0] && id.is_string()));
    assert_eq!(
        count(&server, "SELECT COUNT(*) FROM rbms_score WHERE played_at = 1790000000000").await,
        1
    );
    server.stop().await;
}

/// Whoever stored a run may have failed before it became the best one.
#[tokio::test]
async fn makes_up_for_a_best_result_that_was_lost() {
    let server = GameServer::start("rbms_play_repair").await;
    let request = submit(run("c", "Hard", 900, 0));
    let first = server.send(&request).await;
    sqlx::raw_sql("DELETE FROM rbms_chart_best")
        .execute(server.database())
        .await
        .unwrap();
    let again = server.send(&request).await;
    assert_eq!(
        (again.status, &again.body["rank"], &again.body["is_new_best"]),
        (200, &json!(1), &json!(false))
    );
    let best = server
        .send(&Request::get(&format!("/charts/{}/best?player=owner", hash("c"))))
        .await;
    assert_eq!((&best.body["ex_score"], &best.body["rank"]), (&json!(1900), &json!(1)));
    assert_eq!(first.body["score_id"], again.body["score_id"]);
    server.stop().await;
}

#[tokio::test]
async fn lets_only_one_of_two_computers_replace_the_same_settings() {
    let server = GameServer::start("rbms_play_settings").await;
    let store = |name: &str, content: &str, base: Value| {
        let body = json!({ "content": content, "base_updated_at": base });
        Request::put(&format!("/players/owner/settings/{name}"))
            .token(OWNER_TOKEN)
            .json(body)
    };
    let mut base = json!(0);
    for round in 0..2 {
        let requests: Vec<_> = (0..4)
            .map(|number| store("player", &format!("({round}, {number})"), base.clone()))
            .collect();
        let answers = join_all(requests.iter().map(|request| server.send(request))).await;
        let stored: Vec<_> = answers.iter().filter(|answer| answer.status == 200).collect();
        assert_eq!(stored.len(), 1);
        for answer in answers.iter().filter(|answer| answer.status != 200) {
            assert_eq!((answer.status, &answer.body["conflict"]), (409, &json!(true)));
            assert_eq!(answer.body.get("error"), None);
        }
        assert!(stored[0].body["updated_at"].as_i64() > base.as_i64());
        base = stored[0].body["updated_at"].clone();
    }
    let answer = server.send(&store("other", "()", json!(5))).await;
    assert_eq!((answer.status, answer.body), (409, json!({ "conflict": true, "server": null })));
    for number in 0..15 {
        assert_eq!(server.send(&store(&format!("n{number}"), "", Value::Null)).await.status, 200);
    }
    let answer = server.send(&store("one-more", "", Value::Null)).await;
    assert_eq!(refusal(&answer), (413, "IR_PAYLOAD_TOO_LARGE", ""));
    assert_eq!(server.send(&store("player", "()", Value::Null)).await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn stops_storing_replays_when_a_player_has_too_many() {
    let server = GameServer::start("rbms_play_quota").await;
    let path = format!("/charts/{}/replays", "ab".repeat(16));
    let upload = Request::post(&path)
        .token(OWNER_TOKEN)
        .json(json!({ "events": [{ "t_us": 1, "lane": 0, "press": true }] }));
    // Two of these leave room for two bytes, which is less than a single event.
    let fill = "INSERT INTO rbms_replay (id, account_id, chart_sha256, size) VALUES
                ('a', 'rbms-user-owner', '', 2147483647), ('b', 'rbms-user-owner', '', 2147483647)";
    sqlx::raw_sql(fill).execute(server.database()).await.unwrap();
    assert_eq!(refusal(&server.send(&upload).await), (413, "IR_PAYLOAD_TOO_LARGE", ""));
    assert_eq!(server.send(&upload.clone().token(FREE_TOKEN)).await.status, 201);
    sqlx::raw_sql("DELETE FROM rbms_replay WHERE id = 'b'")
        .execute(server.database())
        .await
        .unwrap();
    assert_eq!(server.send(&upload).await.status, 201);
    server.stop().await;
}

#[tokio::test]
async fn counts_what_a_player_sends() {
    let server = GameServer::start("rbms_play_limits").await;
    let empty = |method: fn(&str) -> Request, path: &str| method(path).token(OWNER_TOKEN).json(json!({}));
    for (request, limit) in [
        (empty(Request::post, "/scores"), 60),
        (empty(Request::post, &format!("/charts/{}/replays", hash("a"))), 10),
        (empty(Request::put, "/players/owner/settings/player"), 30),
        (Request::get("/players/owner/rival-overtakes").token(OWNER_TOKEN), 60),
        (Request::put("/admin/chart-blocklist").token("hub-admin").json(json!({})), 120),
    ] {
        for _ in 0..limit {
            assert_ne!(server.send(&request).await.status, 429);
        }
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
        assert!(answer.headers.contains_key("retry-after"));
    }
    assert_eq!(
        server
            .send(&Request::post("/scores").token(FREE_TOKEN).json(json!({})))
            .await
            .status,
        400
    );
    server.stop().await;
}

/// Sends a request, but does not wait for the answer.
async fn give_up(server: &GameServer, request: &Request) {
    assert!(timeout(Duration::from_millis(500), server.send(request)).await.is_err());
}

/// Waits until the work of requests that nobody waits for has ended.
async fn wait_for_work(server: &GameServer) {
    while server
        .server
        .state
        .background
        .running()
        .keys()
        .any(|name| ["score", "replay"].contains(name))
    {
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn finishes_what_the_game_no_longer_waits_for() {
    let server = GameServer::start("rbms_play_impatience").await;
    let first = server.send(&submit(run("c", "Hard", 500, 0))).await;
    let score_id = first.body["score_id"].as_str().unwrap();

    let mut other = server.database().begin().await.unwrap();
    let lock = "SELECT chart_sha256 FROM rbms_chart_best WHERE chart_sha256 = REPEAT('c', 64) FOR UPDATE";
    sqlx::raw_sql(lock).execute(&mut *other).await.unwrap();
    give_up(&server, &submit(run("c", "Hard", 900, 10))).await;
    other.rollback().await.unwrap();
    wait_for_work(&server).await;
    let best = "SELECT CAST(ex_score AS SIGNED) FROM rbms_chart_best WHERE chart_sha256 = REPEAT('c', 64)";
    assert_eq!(count(&server, best).await, 1900);
    assert_eq!(
        count(&server, "SELECT COUNT(*) FROM rbms_submission_audit WHERE accepted = TRUE").await,
        2
    );

    let mut other = server.database().begin().await.unwrap();
    let lock = "SELECT id FROM rbms_score WHERE chart_sha256 = REPEAT('c', 64) FOR UPDATE";
    sqlx::raw_sql(lock).execute(&mut *other).await.unwrap();
    let upload = Request::post(&format!("/charts/{}/replays", hash("c")))
        .token(OWNER_TOKEN)
        .json(json!({ "score_id": score_id, "events": [] }));
    // The game sends the replay again while the first one is still on its way.
    give_up(&server, &upload).await;
    give_up(&server, &upload).await;
    other.rollback().await.unwrap();
    wait_for_work(&server).await;
    let again = server.send(&upload).await;
    assert_eq!(again.status, 200);
    let linked = "SELECT COUNT(*) FROM rbms_replay replay JOIN rbms_score score ON score.replay_id = replay.id";
    assert_eq!(count(&server, linked).await, 1);
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_replay").await, 1);
    server.stop().await;
}

#[tokio::test]
async fn the_points_of_everybody_follow_every_run_that_counts() {
    let server = GameServer::start("rbms_play_points").await;
    let table: Value = serde_json::from_str(include_str!("../../../../assets/rbms/tables/insane1/data.json")).unwrap();
    let md5 = &table[0]["md5"];
    let points = async || {
        let points = server.rbms().rank_points().await.unwrap();
        points.get("rbms-user-owner").map_or(0.0, |points| points.total)
    };
    let on_rated = |body: Value| {
        let chart = json!({ "md5": md5, "sha256": hash("e") });
        submit(with(body, "chart", chart))
    };
    let mut last = points().await;
    // The last one has a worse lamp than the one before, but more points.
    for (clear, pgreat, seconds) in [("Easy", 500, 0), ("Hard", 600, 10), ("Easy", 950, 20)] {
        assert_eq!(server.send(&on_rated(run("e", clear, pgreat, seconds))).await.status, 201);
        let now = points().await;
        assert!(now > last, "{clear} {pgreat}: {now} after {last}");
        last = now;
    }
    server.stop().await;
}

/// The game sends a run again after a 503, so nothing says that it was refused.
#[tokio::test]
async fn asks_the_game_to_come_back_when_there_is_no_room() {
    let server = GameServer::start("rbms_play_room").await;
    let room = &server.rbms().room;
    let upload = Request::post(&format!("/charts/{}/replays", hash("c")))
        .token(OWNER_TOKEN)
        .json(json!({ "events": [{ "t_us": 1, "lane": 0, "press": true }] }));
    let replay = server.send(&upload).await;
    let setting = Request::put("/players/owner/settings/player")
        .token(OWNER_TOKEN)
        .json(json!({ "content": "()" }));
    let requests = [
        submit(run("c", "Hard", 900, 0)),
        upload,
        setting,
        Request::get(&format!("/replays/{}", replay.body["id"].as_str().unwrap())),
        Request::post("/courses").token(OWNER_TOKEN).json(json!({
            "course_hash": "a-course", "player": { "id": "owner" }, "clear": "Failed", "ex_score": 0, "played_at": PLAYED_AT,
            "judge": { "pgreat": 0, "great": 0, "good": 0, "bad": 0, "poor": 0, "miss": 0, "fast": 0, "slow": 0, "combobreak": 0 },
        })),
    ];

    let mut places = Vec::new();
    for (kind, number) in [(Kind::Run, 16), (Kind::Replay, 8), (Kind::Setting, 16)] {
        for _ in 0..number {
            let request = axum::extract::Request::new("{}".into());
            places.push(room.receive(kind, request).await.unwrap().1);
        }
    }
    for _ in 0..4 {
        places.push(room.answer().await.unwrap());
    }
    for answer in join_all(requests.iter().map(|request| server.send(request))).await {
        assert_eq!((answer.status, answer.code()), (503, "SERVICE_UNAVAILABLE"));
        assert!(answer.headers.contains_key("retry-after"));
    }
    assert_eq!(count(&server, "SELECT COUNT(*) FROM rbms_submission_audit").await, 0);

    drop(places);
    for request in &requests {
        assert!(server.send(request).await.status < 300);
    }
    // More replays than there are places, one after another, so every answer gives its place back.
    for _ in 0..10 {
        let answer = server.send(&requests[3]).await;
        assert_eq!(answer.body["events"], json!([{ "t_us": 1, "lane": 0, "press": true }]));
        assert_eq!(answer.headers["content-type"], "application/json");
    }
    server.stop().await;
}
