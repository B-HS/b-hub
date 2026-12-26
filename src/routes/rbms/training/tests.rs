use std::time::Duration;

use serde_json::{Value, json};
use sqlx::AssertSqlSafe;

use crate::{
    golden,
    rbms::{
        ai::{
            OperatorLimits, Provider,
            testing::{AiServer, Reply},
        },
        testing::{Answer, GameServer, OWNER_TOKEN, PUBLIC_URL, Request},
    },
};

const OWNER: &str = "rbms-user-owner";
const ADMIN: &str = "rbms-user-admin";
const CHARTS: &str = "/fe/me/ai/training-charts";
const PROFILES: &str = include_str!("../../../../tools/compare/golden/rbms/analysis-weakness-profile.json");
const CONTRACT_SPEC: &str = include_str!("../../../rbms/synthesis/contract/basic-160.spec.json");
const CONTRACT_CHART: &[u8] = include_bytes!("../../../rbms/synthesis/contract/basic-160.bms");
const UNKNOWN: &str = "tc_ffffffffffffffffffffffffffffffff";

fn wanted(focus_key: &str) -> Value {
    json!({ "focus_key": focus_key, "intensity": "push" })
}

fn create(focus_key: &str) -> Request {
    Request::post(CHARTS).json(wanted(focus_key))
}

fn at(id: &str, rest: &str) -> String {
    format!("{CHARTS}/{id}{rest}")
}

async fn send(server: &GameServer, request: Request) -> Answer {
    server.send(&request.session("hub-owner").on_page()).await
}

async fn run(server: &GameServer, sql: &str) {
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(server.database()).await.unwrap();
}

async fn count(server: &GameServer, table: &str) -> i64 {
    let query = sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM rbms_{table}")));
    query.fetch_one(server.database()).await.unwrap()
}

fn weakness(key: &str, value: f64, kinds: &[&str]) -> Value {
    json!({
        "key": key, "value": value, "unit": "ex_residual", "evidence": "strong", "sample_level": "medium", "notes": 900, "charts": 12,
        "plays": 30, "severity": 1, "trend_delta": null, "kind": "tag", "label_tags": [], "selectable_for_folder": true,
        "training_kinds": kinds,
    })
}

/// Gives a player a profile with two weaknesses, whatever they have played. It lasts until they get another chart.
async fn give_profile(server: &GameServer, account_id: &str, changes: Value) {
    let (_, mut original) = golden::cases(PROFILES).swap_remove(0);
    let mut profile = original["profile"].take();
    profile["window"]["plays"] = 40.into();
    profile["density"]["limit_nps_ex"] = 12.into();
    profile["weaknesses"] = json!([
        weakness("tag:trill", -0.05, &["trill"]),
        weakness("tag:jack", -0.03, &["jack", "chord_jack"]),
    ]);
    for (name, change) in changes.as_object().unwrap() {
        profile[name] = change.clone();
    }
    // This keeps a profile of what they have played, which has the right fingerprint.
    server.rbms().weakness_profile(account_id).await.unwrap();
    let update = sqlx::query("UPDATE rbms_play_profile SET data = ? WHERE account_id = ?");
    let update = update.bind(profile.to_string()).bind(account_id);
    assert_eq!(update.execute(server.database()).await.unwrap().rows_affected(), 1);
}

fn section(focus_key: &str, kind: &str) -> Value {
    json!({
        "focus_key": focus_key, "kind": kind, "weight": 2, "lane_hint": "all", "chord_size": 2, "scratch_ratio": 0, "ln_ratio": 0,
        "bpm_ratio": 1, "intent": format!("{focus_key} 연습"),
    })
}

fn plan(sections: &[Value]) -> Value {
    let plan = json!({
        "description": "트릴과 잭", "base_bpm": 150, "level": 1.4, "shape": "rising", "sections": sections, "advice": "힘을 빼세요",
    });
    json!({
        "content": [{ "type": "text", "text": plan.to_string() }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 100, "output_tokens": 40 },
    })
}

fn good_plan() -> Value {
    plan(&[
        section("warmup", "stream"),
        section("tag:stair", "stair"),
        section("tag:trill", "jack"),
        section("tag:jack", "jack"),
        section("cooldown", "rest"),
    ])
}

/// A server on which the owner can get charts.
async fn start(name: &str) -> AiServer {
    let server = AiServer::start(name).await;
    server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
    give_profile(&server.game, OWNER, json!({})).await;
    server.stand_in.reply_with(&good_plan());
    server
}

/// Gets a chart, although the one before has made the profile outdated.
async fn get_chart(server: &AiServer) -> Value {
    give_profile(&server.game, OWNER, json!({})).await;
    let answer = send(&server.game, create("auto")).await;
    assert_eq!(answer.status, 201, "{}", answer.body);
    answer.body["data"].clone()
}

fn id_of(chart: &Value) -> &str {
    chart["id"].as_str().unwrap()
}

/// Stores a chart as the original has made it.
async fn insert_chart(server: &GameServer, account_id: &str, number: usize, sha256: &str) -> String {
    let id = format!("tc_{number:032x}");
    let spec = serde_json::from_str::<Value>(CONTRACT_SPEC).unwrap()["spec"].take();
    let target = json!({ "value": -0.05, "unit": "ex_residual", "notes": 9, "charts": 2, "evidence": "strong" });
    let snapshot = json!({ "profile_version": 1, "fingerprint": "f", "computed_at": 1, "targets": { "tag:trill": target } });
    let insert = "INSERT INTO rbms_training_chart
                      (id, account_id, md5, sha256, title, play_level, bpm, note_count, length_ms, generator_version, spec, request,
                       profile_snapshot, bms, provider, model, created_at)
                  VALUES (?, ?, ?, ?, 'R-BMS Training', 12, 160, 300, 58000, 3, ?, ?, ?, ?, 'anthropic', 'claude-test', ?)";
    let insert = sqlx::query(insert)
        .bind(&id)
        .bind(account_id)
        .bind(format!("{number:032x}"))
        .bind(sha256);
    let insert = insert
        .bind(spec.to_string())
        .bind(r#"{"description":"설명","advice":"조언","plan":{}}"#);
    let insert = insert.bind(snapshot.to_string()).bind(CONTRACT_CHART);
    insert.bind(1_700_000_000_000_i64).execute(server.database()).await.unwrap();
    id
}

async fn download(server: &GameServer, id: &str, headers: &[(&'static str, &str)]) -> reqwest::Response {
    let url = format!("http://{}/api/rbms/training/{id}/chart.zip", server.server.address);
    let mut request = reqwest::Client::new().get(url);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.send().await.unwrap()
}

#[tokio::test]
async fn shows_charts_only_to_the_player_they_were_made_for() {
    let server = GameServer::start("rbms_training_guards").await;
    let own = insert_chart(&server, OWNER, 1, &"a".repeat(64)).await;
    let foreign = insert_chart(&server, ADMIN, 2, &"b".repeat(64)).await;
    let session = server.sign_in(OWNER).await;
    let requests = |id: &str| {
        [
            Request::get(CHARTS),
            create("auto"),
            Request::get(&at(id, "")),
            Request::get(&at(id, "/removal")),
            Request::delete(&at(id, "")),
        ]
    };
    for (index, request) in requests(&own).into_iter().enumerate() {
        for refused in [
            request.clone(),
            request.clone().token(OWNER_TOKEN),
            request.clone().session("unknown"),
            request.clone().header("cookie", &format!("__Host-iidx.session={session}")),
        ] {
            let answer = server.send(&refused.on_page()).await;
            assert_eq!((answer.status, answer.code()), (401, "UNAUTHORIZED"), "{index}");
        }
        let answer = server.send(&request.clone().session("hub-other").on_page()).await;
        assert_eq!((answer.status, answer.code()), (409, "GAME_ACCOUNT_REQUIRED"), "{index}");
        if [1, 4].contains(&index) {
            let elsewhere = request.session(&session).header("origin", "https://evil.example.test");
            assert_eq!(server.send(&elsewhere).await.status, 403, "{index}");
        }
    }
    for id in [&foreign, UNKNOWN, "nope", "tc_ABC", &own.to_uppercase(), "%FF"] {
        for request in requests(id).into_iter().skip(2) {
            let answer = send(&server, request).await;
            assert_eq!((answer.status, answer.code()), (404, "TRAINING_CHART_NOT_FOUND"), "{id}");
        }
    }
    assert_eq!(count(&server, "training_chart").await, 2);
    let list = server.send(&Request::get(CHARTS).session(&session)).await;
    assert_eq!(list.headers["cache-control"], "private, no-store");
    let list = &list.body["data"];
    assert_eq!((list["charts"].as_array().unwrap().len(), id_of(&list["charts"][0])), (1, &*own));
    assert_eq!(
        json!([list["used"], list["limit"], list["can_create"], list["needs_key"]]),
        json!([1, 20, true, true])
    );
    server.stop().await;
}

#[tokio::test]
async fn refuses_what_it_does_not_understand() {
    let server = start("rbms_training_refusals").await;
    for body in [
        json!({ "focus_key": format!("tag:{}", "a".repeat(61)), "intensity": "push" }),
        wanted("weird:trill"),
        wanted("tag:nope"),
        json!({ "focus_key": "auto", "intensity": "max" }),
        json!({ "focus_key": "auto", "intensity": "push", "extra": 1 }),
        json!({}),
        json!([]),
    ] {
        let answer = send(&server.game, Request::post(CHARTS).json(body.clone())).await;
        assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"), "{body}");
    }
    let large = json!({ "focus_key": "auto", "intensity": "push", "extra": "a".repeat(1024) });
    let answer = send(&server.game, Request::post(CHARTS).json(large)).await;
    assert_eq!((answer.status, answer.code()), (413, "IR_PAYLOAD_TOO_LARGE"));
    assert!(server.stand_in.take_requests().is_empty());
    server.stop().await;
}

/// Everything that can be refused is, before anybody pays for an answer.
#[tokio::test]
async fn refuses_a_chart_before_asking_the_service() {
    let server = AiServer::start("rbms_training_order").await;
    let game = &server.game;
    let refusal = async |focus_key: &str| {
        let answer = send(game, create(focus_key)).await;
        (answer.status, answer.code().to_owned())
    };
    let expected = |status: u16, code: &str| (status, code.to_owned());

    for number in 0..50 {
        game.rbms().create_folder(OWNER, &format!("f{number}"), "").await.unwrap();
    }
    for number in 0..20 {
        insert_chart(game, OWNER, number, &format!("{number:064x}")).await;
    }
    assert_eq!(refusal("auto").await, expected(409, "TRAINING_CHART_LIMIT"));
    let list = send(game, Request::get(CHARTS)).await.body["data"].take();
    assert_eq!((&list["used"], &list["can_create"]), (&json!(20), &json!(false)));
    run(game, "DELETE FROM rbms_training_chart LIMIT 1").await;
    assert_eq!(refusal("auto").await, expected(404, "AI_CREDENTIAL_NOT_FOUND"));
    server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
    assert_eq!(refusal("auto").await, expected(409, "TRAINING_FOLDER_UNAVAILABLE"));
    run(
        game,
        &format!("INSERT INTO rbms_training_folder SELECT account_id, id, 1 FROM rbms_user_folder WHERE account_id = '{OWNER}' LIMIT 1"),
    )
    .await;
    assert_eq!(refusal("auto").await, expected(422, "AI_NOT_ENOUGH_DATA"));
    give_profile(game, OWNER, json!({})).await;
    assert_eq!(refusal("tag:stair").await, expected(422, "AI_NOT_ENOUGH_DATA"));
    let untrainable = json!({ "weaknesses": [weakness("timing:trill", 3.0, &[])] });
    give_profile(game, OWNER, untrainable).await;
    assert_eq!(refusal("auto").await, expected(422, "AI_NOT_ENOUGH_DATA"));
    assert!(server.stand_in.take_requests().is_empty());

    give_profile(game, OWNER, json!({})).await;
    server.stand_in.reply_with(&plan(&[
        section("tag:stair", "stair"),
        section("tag:trill", "trill"),
        section("warmup", "rest"),
    ]));
    assert_eq!(refusal("auto").await, expected(502, "AI_OUTPUT_INVALID"));
    assert_eq!(
        (server.stand_in.take_requests().len(), count(game, "training_chart").await),
        (1, 19)
    );
    server.stop().await;
}

#[tokio::test]
async fn makes_a_chart_that_the_game_can_get() {
    let server = start("rbms_training_create").await;
    let game = &server.game;
    let answer = send(game, create("auto").header("accept-language", "en")).await;
    assert_eq!(answer.status, 201, "{}", answer.body);
    assert_eq!(answer.headers["cache-control"], "private, no-store");
    let chart = &answer.body["data"];
    let id = id_of(chart);
    assert!(chart["title"].as_str().unwrap().starts_with("R-BMS Training · "));
    assert_eq!(chart["download_url"], format!("{PUBLIC_URL}/api/training/{id}/chart.zip"));
    assert_eq!(chart["focus_keys"], json!(["tag:trill", "tag:jack"]));
    assert_eq!(
        (&chart["description"], &chart["advice"]),
        (&json!("트릴과 잭"), &json!("힘을 빼세요"))
    );
    let corrections = chart["corrections"].as_array().unwrap();
    for correction in [
        json!({ "section": 1, "field": "focus_key", "from": "tag:stair", "to": null }),
        json!({ "section": 2, "field": "kind", "from": "jack", "to": "trill" }),
        json!({ "section": 4, "field": "focus_key", "from": "cooldown", "to": null }),
        json!({ "section": null, "field": "level", "from": 1.4, "to": 1 }),
    ] {
        assert!(corrections.contains(&correction), "{correction}");
    }
    let before = json!({ "value": -0.05, "unit": "ex_residual", "notes": 900, "charts": 12, "evidence": "strong" });
    let progress = json!({ "focus_key": "tag:trill", "unit": "ex_residual", "before": before, "after": null, "delta": null });
    assert_eq!(chart["before_after"][0], progress);
    assert_eq!((&chart["plays"], &chart["play_count"]), (&json!([]), &json!(0)));
    // Reading it again gives the same, except that the database has put the weaknesses into another order.
    let mut read = send(game, Request::get(&at(id, ""))).await;
    read.body["data"]["before_after"].as_array_mut().unwrap().reverse();
    assert_eq!((read.status, read.body), (200, answer.body.clone()));
    let list = send(game, Request::get(CHARTS)).await.body["data"].take();
    assert_eq!((id_of(&list["charts"][0]), &list["needs_key"]), (id, &json!(false)));

    let [request] = &server.stand_in.take_requests()[..] else {
        panic!("one request is enough");
    };
    assert!(request.body.as_ref().unwrap().contains("English"));
    let stored = "SELECT md5, CAST(request AS CHAR) FROM rbms_training_chart WHERE provider = 'anthropic' AND model = 'claude-test'";
    let (md5, stored): (String, String) = sqlx::query_as(stored).fetch_one(game.database()).await.unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!((&stored["focus_key"], &stored["plan"]["level"]), (&json!("auto"), &json!(1.4)));

    // The game reads the folder with its token, and gets the chart without one.
    let folders = game.send(&Request::get("/players/owner/folders").token(OWNER_TOKEN)).await;
    let folder = &folders.body["folders"][0];
    assert_eq!((&folder["name"], &folder["is_public"]), (&json!("Training"), &json!(false)));
    let path = format!("/players/owner/folders/{}", folder["id"].as_str().unwrap());
    let items = game.send(&Request::get(&path).token(OWNER_TOKEN)).await.body["items"].take();
    assert_eq!(
        items,
        json!([{
            "md5": md5, "sha256": chart["sha256"], "title": chart["title"], "artist": "R-BMS",
            "note": "tag:trill, tag:jack · tag:trill 연습", "download_url": chart["download_url"],
        }])
    );
    let response = download(game, id, &[]).await;
    assert_eq!(response.status(), 200);
    let features = "SELECT COUNT(*) FROM rbms_chart_pattern WHERE md5 = ? AND uploaded_by_account_id = ? AND parser_version = 5";
    let features = sqlx::query_scalar::<_, i64>(features).bind(&md5).bind(OWNER);
    assert_eq!(features.fetch_one(game.database()).await.unwrap(), 1);

    game.rbms().create_folder(OWNER, "mine", "").await.unwrap();
    run(
        game,
        &format!(
            "INSERT INTO rbms_user_folder_item (folder_id, md5, title, artist, note, position)
                 SELECT id, '{md5}', '', '', '', 0 FROM rbms_user_folder WHERE name = 'mine'"
        ),
    )
    .await;
    let mut removal = send(game, Request::get(&at(id, "/removal"))).await.body["data"].take();
    let keeps = json!({ "chart_pattern": 1, "scores": 0, "traces": 0, "replays": 0 });
    let expected = json!({ "removes": { "training_chart": 1, "folder_items": 2 }, "keeps": keeps });
    assert_eq!(removal, expected);
    removal["removed"] = true.into();
    let removed = send(game, Request::delete(&at(id, ""))).await;
    assert_eq!((removed.status, &removed.body["data"]), (200, &removal));
    assert_eq!((count(game, "training_chart").await, count(game, "user_folder_item").await), (0, 0));
    assert_eq!(count(game, "chart_pattern").await, 1);
    assert_eq!(download(game, id, &[]).await.status(), 404);
    assert_eq!(send(game, Request::delete(&at(id, ""))).await.status, 404);
    server.stop().await;
}

/// The player has paid for the answer, whatever goes wrong afterwards.
#[tokio::test]
async fn keeps_the_plan_when_the_chart_cannot_be_stored() {
    let server = start("rbms_training_kept").await;
    let game = &server.game;
    run(game, "ALTER TABLE rbms_training_chart MODIFY title varchar(1) NOT NULL").await;
    assert_eq!(send(game, create("auto")).await.status, 500);
    assert_eq!((count(game, "training_chart").await, count(game, "user_folder").await), (0, 0));
    run(game, "ALTER TABLE rbms_training_chart MODIFY title varchar(200) NOT NULL").await;
    let answer = send(game, create("auto")).await;
    assert_eq!((answer.status, server.stand_in.take_requests().len()), (201, 1), "{}", answer.body);

    // The chart is there although the folder and the pattern are not. The next one puts both into the folder.
    give_profile(game, OWNER, json!({})).await;
    run(
        game,
        "DELETE FROM rbms_user_folder; RENAME TABLE rbms_user_folder_item TO hidden, rbms_chart_pattern TO hidden_pattern",
    )
    .await;
    let answer = send(game, create("auto")).await;
    assert_eq!((answer.status, count(game, "training_chart").await), (201, 2), "{}", answer.body);
    run(
        game,
        "RENAME TABLE hidden TO rbms_user_folder_item, hidden_pattern TO rbms_chart_pattern",
    )
    .await;
    get_chart(&server).await;
    assert_eq!(count(game, "user_folder_item").await, 3);
    server.stop().await;
}

#[tokio::test]
async fn finishes_a_chart_that_nobody_waits_for() {
    let server = start("rbms_training_left").await;
    server.stand_in.reply(Reply {
        body: good_plan().to_string(),
        delay: Duration::from_millis(500),
        ..Reply::default()
    });
    let left = tokio::time::timeout(Duration::from_millis(400), send(&server.game, create("auto"))).await;
    assert!(left.is_err());
    server.game.server.settle().await;
    assert_eq!(count(&server.game, "training_chart").await, 1);
    assert_eq!(count(&server.game, "user_folder_item").await, 1);
    server.stop().await;
}

#[tokio::test]
async fn keeps_no_more_charts_than_allowed_when_they_are_made_at_once() {
    let server = start("rbms_training_race").await;
    let game = &server.game;
    for number in 0..19 {
        insert_chart(game, OWNER, number, &format!("{number:064x}")).await;
    }
    give_profile(game, OWNER, json!({})).await;
    let limits = OperatorLimits {
        concurrent_runs: 2,
        ..OperatorLimits::default()
    };
    server.ai().set_operator_limits(limits, None).await.unwrap();
    // Either weakness has enough sections in this plan.
    server.stand_in.reply(Reply {
        body: plan(&["warmup", "tag:trill", "tag:jack", "tag:trill", "tag:jack"].map(|key| section(key, "stream"))).to_string(),
        delay: Duration::from_millis(500),
        ..Reply::default()
    });
    let made = tokio::join!(send(game, create("tag:trill")), send(game, create("tag:jack")));
    let mut outcomes = [&made.0, &made.1].map(|answer| (answer.status, answer.code().to_owned()));
    outcomes.sort();
    assert_eq!(outcomes, [(201, String::new()), (409, "TRAINING_CHART_LIMIT".to_owned())]);
    assert_eq!(count(game, "training_chart").await, 20);
    server.stop().await;
}

#[tokio::test]
async fn puts_every_chart_into_one_folder() {
    let server = start("rbms_training_folders").await;
    let game = &server.game;
    game.rbms().create_folder(OWNER, "훈련곡", "").await.unwrap();
    let first = get_chart(&server).await;
    let second = get_chart(&server).await;
    let folder = async || {
        let folders = game.rbms().folders(OWNER).await.unwrap();
        let folder = folders.into_iter().find(|folder| folder.name.starts_with("훈련곡 20")).unwrap();
        game.rbms().folder(OWNER, &folder.id, Some("")).await.unwrap().unwrap()
    };
    let charts_in = async || {
        let urls = folder().await.items.into_iter().map(|item| item.download_url.unwrap());
        urls.collect::<Vec<_>>()
    };
    let url = |chart: &Value| format!("/api/training/{}/chart.zip", id_of(chart));
    assert_eq!(charts_in().await, [url(&second), url(&first)]);

    assert!(game.rbms().remove_folder(OWNER, &folder().await.summary.id).await.unwrap());
    let third = get_chart(&server).await;
    assert_eq!(charts_in().await, [url(&third), url(&second), url(&first)]);
    server.stop().await;
}

#[tokio::test]
async fn shows_what_became_of_a_chart() {
    let server = GameServer::start("rbms_training_detail").await;
    let read = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    let mut trace = read(include_str!("../../../../contract/rbms/client-requests/trace-normal.json"));
    let mut score = read(include_str!("../../../../contract/rbms/client-requests/score-trace-normal.json"));
    let sha256 = trace["chart"]["sha256"].as_str().unwrap().to_owned();
    let id = insert_chart(&server, OWNER, 7, &sha256).await;
    score["player"]["id"] = "owner".into();
    let first = server.send(&Request::post("/scores").token(OWNER_TOKEN).json(score.clone())).await;
    trace["score_id"] = first.body["score_id"].clone();
    let path = format!("/charts/{sha256}/traces");
    assert_eq!(server.send(&Request::post(&path).token(OWNER_TOKEN).json(trace)).await.status, 201);
    score["played_at"] = (score["played_at"].as_i64().unwrap() + 5000).into();
    let second = server.send(&Request::post("/scores").token(OWNER_TOKEN).json(score.clone())).await;
    // What somebody else did there does not matter.
    run(
        &server,
        &format!("INSERT INTO rbms_score (id, account_id, chart_sha256, ex_score, max_ex_score, played_at) VALUES ('sc_x', '{ADMIN}', '{sha256}', 9, 9, 1)"),
    )
    .await;

    let shown = send(&server, Request::get(&at(&id, ""))).await;
    assert_eq!(shown.status, 200, "{}", shown.body);
    let detail = &shown.body["data"];
    assert_eq!((&detail["play_count"], &detail["last_played_at"]), (&json!(2), &score["played_at"]));
    let plays = detail["plays"].as_array().unwrap();
    assert_eq!(
        (&plays[0]["score_id"], &plays[0]["sections"]),
        (&second.body["score_id"], &Value::Null)
    );
    assert_eq!(plays[1]["score_id"], first.body["score_id"]);
    assert_eq!(detail["best_ex_ratio"], plays[1]["ex_ratio"]);
    let sections = plays[1]["sections"].as_array().unwrap();
    assert_eq!(sections.len(), detail["sections"].as_array().unwrap().len());
    assert!(
        sections[0]["ex_ratio"].is_number() || sections[1]["ex_ratio"].is_number(),
        "{sections:?}"
    );
    assert_eq!(detail["before_after"][0]["after"], Value::Null);
    let removal = send(&server, Request::get(&at(&id, "/removal"))).await;
    let keeps = json!({ "chart_pattern": 0, "scores": 2, "traces": 1, "replays": 0 });
    assert_eq!(removal.body["data"]["keeps"], keeps);
    server.stop().await;
}

#[tokio::test]
async fn downloads_a_chart_like_the_original() {
    let server = GameServer::start("rbms_training_download").await;
    let id = insert_chart(&server, OWNER, 0, &"a".repeat(64)).await;
    let expected = include_bytes!("../../../rbms/synthesis/contract/basic-160.zip");
    // Compressing it once more would take the length away, which the game shows.
    for headers in [&[][..], &[("accept-encoding", "gzip, br")]] {
        let response = download(&server, &id, headers).await;
        let headers = response.headers().clone();
        assert_eq!(response.status(), 200);
        for (name, value) in [
            ("content-type", "application/zip"),
            ("content-disposition", "attachment; filename=\"rbms-training-00000000.zip\""),
            ("cache-control", "private, no-store"),
        ] {
            assert_eq!(headers[name], value);
        }
        assert!(!headers.contains_key("content-encoding"));
        let bytes = response.bytes().await.unwrap();
        assert_eq!(headers["content-length"], bytes.len().to_string());
        assert_eq!((&bytes[..4], &bytes[30..56]), (&expected[..4], &expected[30..56]));
    }
    for id in [UNKNOWN, "tc_ABC", "..%2Fetc", "%FF"] {
        let response = download(&server, id, &[]).await;
        let status = response.status();
        let body: Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
        assert_eq!(
            (status.as_u16(), &body["error"]["code"]),
            (404, &json!("TRAINING_CHART_NOT_FOUND")),
            "{id}"
        );
    }
    server.stop().await;
}

#[tokio::test]
async fn limits_how_often_somebody_asks() {
    let server = GameServer::start("rbms_training_rate").await;
    for number in 0..31 {
        // All addresses share one limit, and wrong requests count too.
        let request = match number % 3 {
            0 => Request::get(CHARTS),
            1 => Request::get(&at("nope", "")),
            _ => Request::post(CHARTS).json(json!({})),
        };
        let status = send(&server, request).await.status;
        assert_eq!(status == 429, number == 30, "{number}");
        let downloaded = download(&server, "nope", &[("x-forwarded-for", "203.0.113.9")]).await;
        assert_eq!(downloaded.status() == 429, number == 30, "{number}");
    }
    let other = download(&server, "nope", &[("x-forwarded-for", "203.0.113.10")]).await;
    assert_eq!(other.status(), 404);
    server.stop().await;
}
