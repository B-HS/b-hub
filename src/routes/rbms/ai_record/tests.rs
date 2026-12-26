use std::collections::HashSet;

use serde_json::{Value, json};

use crate::rbms::{
    ai::{Provider, testing::AiServer},
    testing::{Answer, OWNER_TOKEN, Request},
};

const OWNER: &str = "rbms-user-owner";
const FREE: &str = "rbms-user-free";
const GOAL_ID: &str = "aig_0123456789abcdef0123456789abcd";
const FOLDER: &str = "/fe/me/ai/practice-folder";
const PREVIEW: &str = "/fe/me/ai/practice-folder/preview";
const GOALS: &str = "/fe/me/ai/goals";
const QUESTION: &str = "/fe/me/ai/record-query";
const RUN: &str = "/fe/me/ai/record-query/run";
const DAY_MS: i64 = 86_400_000;
/// The first half of an emoji without the other one, as JSON writes it.
const HALF: &str = r"\ud83d";

/// A server with a player who has an account with an AI service.
struct Records {
    server: AiServer,
    session: String,
}

impl Records {
    async fn start(name: &str) -> Self {
        let server = AiServer::start(name).await;
        server.register(OWNER, Provider::Anthropic, Some("claude-test")).await;
        let session = server.game.sign_in(OWNER).await;
        Self { server, session }
    }

    async fn send(&self, request: Request) -> Answer {
        self.server.game.send(&request.session(&self.session).on_page()).await
    }

    async fn get(&self, path: &str) -> Value {
        let answer = self.send(Request::get(path)).await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        answer.body["data"].clone()
    }

    async fn post(&self, path: &str, body: Value) -> Answer {
        self.send(Request::post(path).json(body)).await
    }

    async fn run(&self, sql: &str) {
        let sql = sqlx::AssertSqlSafe(sql.to_owned());
        sqlx::raw_sql(sql).execute(self.server.game.database()).await.unwrap();
    }

    async fn count(&self, table: &str) -> i64 {
        let query = sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}"));
        sqlx::query_scalar(query).fetch_one(self.server.game.database()).await.unwrap()
    }

    /// The MD5 of the charts of a level, which is named by its place.
    fn charts(&self, level: usize) -> Vec<String> {
        let table = self.server.game.rbms().bundled_table().unwrap();
        let entries = table.entries.iter().filter(|entry| entry.level == table.levels[level]);
        entries.map(|entry| entry.md5.clone()).collect()
    }

    fn level(&self, level: usize) -> String {
        self.server.game.rbms().bundled_table().unwrap().levels[level].clone()
    }

    /// Stores a result with a thousand notes as the best one of a player.
    async fn play(&self, account_id: &str, md5: &str, lamp: i8, ex_score: i32) {
        self.run(&format!(
            "INSERT IGNORE INTO rbms_chart (sha256, md5, title, notes) VALUES (SHA2('{md5}', 256), '{md5}', 'Title of {md5}', 1000);
             INSERT INTO rbms_score (id, account_id, chart_sha256, chart_md5, clear, ex_score, notes, minbp, played_at)
                 VALUES (LEFT(SHA2('{account_id}{md5}', 256), 36), '{account_id}', SHA2('{md5}', 256), '{md5}', {lamp}, {ex_score}, 1000, 7, 1000);
             INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score, minbp)
                 SELECT chart_sha256, account_id, id, clear, ex_score, minbp FROM rbms_score WHERE id = LEFT(SHA2('{account_id}{md5}', 256), 36)"
        ))
        .await;
    }

    /// Makes the lowest level cleared, and fails a chart of the next one.
    async fn play_some(&self) -> String {
        for md5 in self.charts(0) {
            self.play(OWNER, &md5, 6, 1500).await;
        }
        let failed = self.charts(1).swap_remove(0);
        self.play(OWNER, &failed, 1, 1200).await;
        failed
    }

    /// Lets the service answer with this.
    fn reply(&self, output: &Value) {
        self.server.stand_in.reply_with(&json!({
            "content": [{ "type": "text", "text": output.to_string() }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 100, "output_tokens": 40 },
        }));
    }

    /// What was sent to the service, without the prompt.
    fn sent(&self) -> Vec<Value> {
        let requests = self.server.stand_in.take_requests().into_iter();
        let inputs = requests.map(|request| {
            let body: Value = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
            serde_json::from_str(body["messages"][0]["content"].as_str().unwrap()).unwrap()
        });
        inputs.collect()
    }

    /// The rows that pass some filters, or nothing if one of them cannot be used.
    async fn search(&self, filters: Filters<'_>) -> Option<Vec<Value>> {
        let answer = self.post(RUN, search(filters)).await;
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.body["data"]["result"]["rows"].as_array().cloned()
    }

    fn assert_unasked(&self) {
        assert_eq!(self.server.stand_in.take_requests().len(), 0);
    }

    /// Gives a player weaknesses, which stay until something is played.
    async fn weaken(&self, account_id: &str, keys: &[&str]) {
        self.server.game.rbms().weakness_profile(account_id).await.unwrap();
        let weaknesses = keys.iter().map(|key| {
            let kind = key.split(':').next();
            json!({
                "key": key, "value": -0.05, "unit": "ex_residual", "evidence": "strong", "sample_level": "low", "notes": 400, "charts": 6,
                "plays": 8, "severity": 0.1, "trend_delta": null, "kind": kind, "label_tags": [],
                "selectable_for_folder": kind != Some("lane"), "training_kinds": [],
            })
        });
        let weaknesses = weaknesses.collect::<Value>().to_string();
        let update = "UPDATE rbms_play_profile SET data = JSON_SET(data, '$.weaknesses', CAST(? AS JSON), '$.density.limit_nps_ex', 10)
                      WHERE account_id = ?";
        let update = sqlx::query(update).bind(weaknesses).bind(account_id);
        update.execute(self.server.game.database()).await.unwrap();
    }

    /// Stores what a chart is made of.
    async fn describe(&self, md5: &str, ratio: f64, nps: f64) {
        let features = json!({
            "analysis_version": 2, "length_ms": 100_000, "tags": { "trill": { "notes": 1, "ratio": ratio } },
            "soflan": { "tempo_jumps": 0, "long_stops": 0 }, "combos": {}, "bpm_main_band": "150-179",
            "nps": { "p50_2s": 5, "p90_2s": nps, "max_2s": 20, "max_8s": 18, "sustained_s": 0 },
        });
        let insert = "INSERT INTO rbms_chart_pattern (md5, sha256, mode, format_version, parser_version, content_hash, data, features, features_version)
                      VALUES (?, SHA2(?, 256), 'BEAT_7K', 1, 1, '', '', ?, 2)";
        let insert = sqlx::query(insert).bind(md5).bind(md5).bind(features.to_string());
        insert.execute(self.server.game.database()).await.unwrap();
    }

    async fn stop(self) {
        self.server.stop().await;
    }
}

type Filters<'a> = &'a [(&'a str, &'a str, &'a str)];

/// Searches for everything that passes some filters, the best lamps first.
fn search(filters: Filters<'_>) -> Value {
    let filters = filters
        .iter()
        .map(|(field, op, value)| json!({ "field": field, "op": op, "value": value }));
    json!({ "filters": filters.collect::<Value>(), "sort_field": "lamp", "sort_dir": "desc", "limit": 100 })
}

fn details(answer: &Answer) -> (u16, &str, Option<&str>, Option<&str>) {
    let details = &answer.body["error"]["details"];
    (answer.status, answer.code(), details["field"].as_str(), details["reason"].as_str())
}

/// Every address of this file, with input that is accepted.
fn requests() -> [Request; 14] {
    let goal = format!("{GOALS}/{GOAL_ID}");
    let folder = json!({ "source": "recommend", "name_suffix": "a", "description": "", "items": [{ "md5": "a".repeat(32), "memo": "" }] });
    let search = json!({ "filters": [], "sort_field": "bp", "sort_dir": "asc", "limit": 5 });
    [
        Request::get("/fe/me/ai/recommend"),
        Request::get(&format!("{FOLDER}?source=recommend")),
        Request::get(GOALS),
        Request::get(&format!("{goal}/plan")),
        Request::get("/fe/me/ai/weekly"),
        Request::post("/fe/me/ai/recommend").json(json!({})),
        Request::post(FOLDER).json(folder),
        Request::post(PREVIEW).json(json!({ "source": "recommend" })),
        Request::post(GOALS).json(json!({ "kind": "clear_all_level", "table": "insane1", "level": "1" })),
        Request::delete(&goal),
        Request::post(&format!("{goal}/plan")),
        Request::post("/fe/me/ai/weekly").json(json!({})),
        Request::post("/fe/me/ai/record-query").json(json!({ "question": "a" })),
        Request::post("/fe/me/ai/record-query/run").json(search),
    ]
}

#[tokio::test]
async fn only_lets_those_in_who_are_signed_in_to_the_pages() {
    let records = Records::start("rbms_ai_record_guards").await;
    let game = &records.server.game;
    for (index, request) in requests().into_iter().enumerate() {
        for refused in [
            request.clone(),
            request.clone().token(OWNER_TOKEN),
            request.clone().session("unknown"),
            request
                .clone()
                .header("cookie", &format!("__Host-iidx.session={}", records.session)),
        ] {
            let answer = game.send(&refused.on_page()).await;
            assert_eq!((answer.status, answer.code()), (401, "UNAUTHORIZED"), "{index}");
        }
        let answer = game.send(&request.clone().session("hub-other").on_page()).await;
        assert_eq!((answer.status, answer.code()), (409, "GAME_ACCOUNT_REQUIRED"), "{index}");
        if index >= 5 {
            let elsewhere = request.session(&records.session).header("origin", "https://evil.example.test");
            let answer = game.send(&elsewhere).await;
            assert_eq!((answer.status, answer.code()), (403, "FORBIDDEN"), "{index}");
        }
    }
    assert!(records.server.stand_in.take_requests().is_empty());
    records.stop().await;
}

#[tokio::test]
async fn refuses_too_many_requests_and_too_large_bodies() {
    let records = Records::start("rbms_ai_record_limits").await;
    let large = json!({ "more": "x".repeat(40_000) });
    for path in [
        "/fe/me/ai/recommend",
        FOLDER,
        PREVIEW,
        GOALS,
        "/fe/me/ai/weekly",
        "/fe/me/ai/record-query",
        "/fe/me/ai/record-query/run",
    ] {
        let answer = records.post(path, large.clone()).await;
        assert_eq!((answer.status, answer.code()), (413, "IR_PAYLOAD_TOO_LARGE"), "{path}");
    }
    // What is wrong counts too. Goals and plans share a limit.
    for path in ["/fe/me/ai/weekly?week=x", "/fe/me/ai/goals/x/plan"] {
        for _ in 0..30 {
            assert_eq!(records.send(Request::get(path)).await.status, 400, "{path}");
        }
        assert_eq!(records.send(Request::get(path)).await.status, 429, "{path}");
    }
    assert_eq!(records.send(Request::get(GOALS)).await.status, 429);
    // The large one before was the first.
    for _ in 1..30 {
        assert_eq!(records.post("/fe/me/ai/weekly", json!({ "week": "x" })).await.status, 400);
    }
    assert_eq!(records.post("/fe/me/ai/weekly", json!({})).await.status, 429);
    assert_eq!(records.send(Request::get("/fe/me/ai/recommend")).await.status, 200);
    records.stop().await;
}

#[tokio::test]
async fn refuses_text_that_is_no_character_and_fields_that_come_twice() {
    let records = Records::start("rbms_ai_record_bodies").await;
    let folder = |text: &str| format!(r#"{{ "source": "recommend", "name_suffix": "{text}", "description": "", "items": [] }}"#);
    for (path, body) in [
        ("/fe/me/ai/recommend", r#"{ "table": "insane1", "table": "x" }"#.to_owned()),
        ("/fe/me/ai/weekly", r#"{ "week": "2026-12-14", "week": "2026-12-07" }"#.to_owned()),
        (FOLDER, folder(HALF)),
        (QUESTION, format!(r#"{{ "question": "{HALF}" }}"#)),
        (RUN, search(&[("title", "contains", "half")]).to_string().replace("half", HALF)),
    ] {
        let request = Request::post(path).json(Value::Null).text(&body);
        let answer = records.send(request).await;
        assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"), "{path}: {}", answer.body);
    }
    records.assert_unasked();
    records.stop().await;
}

#[tokio::test]
async fn recommends_charts_and_keeps_the_answer() {
    let records = Records::start("rbms_ai_recommend").await;
    let path = "/fe/me/ai/recommend";
    let empty = records.get(path).await;
    assert_eq!((&empty["notice"]["need"], &empty["ai"]), (&json!("table_records"), &Value::Null));
    let refused = records.post(path, json!({})).await;
    assert_eq!(details(&refused), (422, "AI_NOT_ENOUGH_DATA", None, Some("not_enough_data")));
    let answer = records.send(Request::get(&format!("{path}?table=satellite"))).await;
    assert_eq!(details(&answer), (404, "IR_TABLE_NOT_FOUND", None, None));
    let answer = records.post(path, json!({ "table": "satellite" })).await;
    assert_eq!(details(&answer), (404, "IR_TABLE_NOT_FOUND", None, None));
    records.assert_unasked();

    let failed = records.play_some().await;
    records.weaken(OWNER, &["tag:trill"]).await;
    records.describe(&failed, 0.3, 13.0).await;
    let view = records.get(&format!("{path}?table=insane1")).await;
    let first = &view["candidates"][0];
    // Three for a chart that was failed, its points, a third for the only weakness, and less for a chart that is too dense.
    assert_eq!((&first["md5"], &first["score"]), (&json!(failed), &json!(2.933)));
    assert_eq!(first["focus_keys"], json!(["tag:trill"]));
    assert_eq!((view["candidates"].as_array().unwrap().len(), &view["notice"]), (40, &Value::Null));
    assert_eq!(view["frontier"]["level"], records.level(1));

    records.reply(&json!({ "summary": " 요약 ", "picks": [
        { "md5": failed, "reason": " 이유 ", "focus_key": "tag:trill" },
        { "md5": "elsewhere", "reason": "이유", "focus_key": "frontier" },
    ] }));
    let answer = records.post(path, json!({})).await;
    let interpreted = &answer.body["data"];
    let expected = json!({ "summary": "요약", "picks": [{ "md5": failed, "reason": "이유", "focus_key": "tag:trill" }] });
    assert_eq!((answer.status, &interpreted["output"]), (200, &expected), "{}", answer.body);
    let [sent] = &records.sent()[..] else {
        panic!("one request is enough")
    };
    assert_eq!(sent["candidates"], view["candidates"]);
    let kept = records.get(path).await["ai"].clone();
    assert_eq!(
        (&kept["output"], &kept["cached"], &kept["is_current"]),
        (&expected, &json!(true), &json!(true))
    );
    assert_eq!(records.post(path, json!({ "table": "insane1" })).await.body["data"], kept);
    records.assert_unasked();

    // Another language asks something else, and so does another result.
    let japanese = records.send(Request::get(path).header("accept-language", "ja")).await;
    assert_eq!(japanese.body["data"]["ai"]["is_current"], false);
    records.play(OWNER, &records.charts(1)[1], 4, 1800).await;
    assert_eq!(records.get(path).await["ai"]["is_current"], false);
    records.reply(&json!({ "summary": "", "picks": [] }));
    let refused = records.post(path, json!({})).await;
    assert_eq!((refused.status, refused.code()), (502, "AI_OUTPUT_INVALID"));

    // Nobody else sees any of this.
    let session = records.server.game.sign_in(FREE).await;
    let other = records.server.game.send(&Request::get(path).session(&session)).await;
    assert_eq!(
        (&other.body["data"]["ai"], &other.body["data"]["frontier"]["played"]),
        (&Value::Null, &json!(0))
    );
    records.stop().await;
}

fn new_folder(name: &str, md5s: &[&str]) -> Value {
    let items: Vec<_> = md5s.iter().map(|md5| json!({ "md5": md5, "memo": " 후반 " })).collect();
    json!({ "source": "recommend", "name_suffix": name, "description": "설명", "items": items })
}

#[tokio::test]
async fn stores_a_practice_folder_only_once() {
    let records = Records::start("rbms_ai_practice").await;
    let failed = records.play_some().await;
    let other = records.charts(1).swap_remove(1);
    let elsewhere = "f".repeat(32);

    records.reply(&json!({ "name_suffix": "실패곡", "description": "", "items": [
        { "md5": failed, "memo": "후반" }, { "md5": elsewhere, "memo": "" },
    ] }));
    let preview = records.post(PREVIEW, json!({ "source": "recommend" })).await;
    let expected = json!({ "name_suffix": "실패곡", "description": "", "items": [{ "md5": failed, "memo": "후반" }] });
    assert_eq!((preview.status, &preview.body["data"]["output"]), (200, &expected));
    assert_eq!(records.count("rbms_user_folder").await, 0);

    let folder = new_folder("★1 실패곡", &[&failed, &elsewhere, &other, &failed]);
    let (first, second) = tokio::join!(records.post(FOLDER, folder.clone()), records.post(FOLDER, folder.clone()));
    let statuses: HashSet<_> = [&first, &second]
        .map(|answer| (answer.status, answer.body["data"]["outcome"].to_string()))
        .into();
    assert_eq!(
        statuses,
        HashSet::from([(201, "\"created\"".to_owned()), (200, "\"updated\"".to_owned())])
    );
    assert_eq!(first.body["data"]["folder_id"], second.body["data"]["folder_id"]);
    let again = records.post(FOLDER, folder.clone()).await;
    let id = again.body["data"]["folder_id"].as_str().unwrap().to_owned();
    assert_eq!(
        (again.status, &again.body["data"]),
        (
            200,
            &json!({ "outcome": "updated", "folder_id": id, "name": "AI 연습 · ★1 실패곡", "item_count": 2 })
        )
    );
    assert_eq!(records.count("rbms_user_folder").await, 1);
    let stored = records.get(&format!("/fe/me/folders/{id}")).await;
    let items = stored["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (item["md5"].as_str().unwrap(), item["note"].as_str().unwrap()));
    assert_eq!(items.collect::<Vec<_>>(), [(failed.as_str(), "후반"), (other.as_str(), "후반")]);
    assert_eq!(stored["description"], "설명");

    // The same name with other charts is another folder.
    let dated = records.post(FOLDER, new_folder("★1 실패곡", &[&other])).await;
    let today = chrono::Utc::now().date_naive();
    assert_eq!(
        (dated.status, &dated.body["data"]["name"]),
        (201, &json!(format!("AI 연습 · ★1 실패곡 {today}")))
    );
    let taken = records.post(FOLDER, new_folder("★1 실패곡", &[&records.charts(1)[2]])).await;
    assert_eq!((taken.status, taken.code()), (409, "IR_FOLDER_NAME_TAKEN"));
    let none = records.post(FOLDER, new_folder("이름", &[&elsewhere])).await;
    assert_eq!(details(&none), (400, "VALIDATION_ERROR", Some("items"), Some("no_candidate_items")));

    // A folder that was deleted is made again.
    assert_eq!(records.send(Request::delete(&format!("/fe/me/folders/{id}"))).await.status, 204);
    let made = records.post(FOLDER, folder).await;
    assert_eq!(made.status, 201);
    assert_ne!(made.body["data"]["folder_id"], id);

    for number in records.count("rbms_user_folder").await..50 {
        records
            .run(&format!(
                "INSERT INTO rbms_user_folder (id, account_id, name) VALUES ('{number}', '{OWNER}', '{number}')"
            ))
            .await;
    }
    let view = records.get(&format!("{FOLDER}?source=recommend")).await;
    assert_eq!(view["folders"], json!({ "used": 50, "limit": 50, "can_create": false }));
    records.server.stand_in.take_requests();
    for (path, body) in [
        (PREVIEW, json!({ "source": "recommend" })),
        (FOLDER, new_folder("하나 더", &[&failed])),
    ] {
        let full = records.post(path, body).await;
        assert_eq!((full.status, full.code()), (409, "IR_FOLDER_LIMIT_EXCEEDED"), "{path}");
    }
    records.assert_unasked();
    records.stop().await;
}

#[tokio::test]
async fn keeps_the_suggestion_when_there_is_no_room_to_store_the_folder() {
    let records = Records::start("rbms_ai_practice_busy").await;
    let failed = records.play_some().await;
    records.reply(&json!({ "name_suffix": "이름", "description": "", "items": [{ "md5": failed, "memo": "" }] }));
    let suggested = records.post(PREVIEW, json!({ "source": "recommend" })).await.body["data"]["output"].clone();
    records.server.stand_in.take_requests();

    let room = &records.server.game.rbms().room;
    let places = (room.folder_change().await.unwrap(), room.folder_change().await.unwrap());
    let busy = records.post(FOLDER, new_folder("이름", &[&failed])).await;
    assert_eq!((busy.status, busy.code()), (503, "SERVICE_UNAVAILABLE"));
    drop(places);
    let kept = records.get(&format!("{FOLDER}?source=recommend")).await["ai"].clone();
    assert_eq!((&kept["output"], &kept["is_current"]), (&suggested, &json!(true)));
    assert_eq!(records.count("rbms_user_folder").await, 0);
    assert_eq!(records.post(FOLDER, new_folder("이름", &[&failed])).await.status, 201);

    // An earlier attempt may also have made the folder without filling it.
    records
        .run("DELETE FROM rbms_user_folder_item; UPDATE rbms_user_folder SET item_count = 0")
        .await;
    let filled = records.post(FOLDER, new_folder("이름", &[&failed])).await;
    assert_eq!((filled.status, &filled.body["data"]["item_count"]), (200, &json!(1)));
    assert_eq!(records.count("rbms_user_folder").await, 1);
    records.assert_unasked();
    records.stop().await;
}

#[tokio::test]
async fn picks_charts_for_patterns_weaknesses_and_goals() {
    let records = Records::start("rbms_ai_practice_sources").await;
    let failed = records.play_some().await;
    let source = async |query: &str| records.send(Request::get(&format!("{FOLDER}?source={query}"))).await;
    let missing = source("tag&tag=trill").await;
    assert_eq!(missing.body["data"]["notice"]["need"], "chart_patterns");
    let refused = records.post(PREVIEW, json!({ "source": "tag", "tag": "trill" })).await;
    assert_eq!((refused.status, refused.code()), (422, "AI_NOT_ENOUGH_DATA"));
    records.describe(&failed, 0.3, 10.0).await;
    records.describe(&records.charts(1)[1], 0.05, 20.0).await;
    let tagged = source("tag&tag=trill&table=insane1").await;
    assert_eq!(tagged.body["data"]["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(tagged.body["data"]["candidates"][0]["md5"], failed);

    for (query, field) in [
        ("tag", "tag"),
        ("tag&tag=nope", "tag"),
        ("goal", "goal_id"),
        ("weakness", "focus_key"),
    ] {
        assert_eq!(
            details(&source(query).await),
            (400, "VALIDATION_ERROR", Some(field), Some("invalid_source")),
            "{query}"
        );
    }
    assert_eq!(source("other").await.body["error"]["details"]["field"], "source");
    assert_eq!(source("tag&tag=trill&table=satellite").await.code(), "IR_TABLE_NOT_FOUND");
    for key in ["tag:trill", "lane:3"] {
        assert_eq!(
            source(&format!("weakness&focus_key={key}")).await.code(),
            "AI_NOT_ENOUGH_DATA",
            "{key}"
        );
    }
    records.weaken(OWNER, &["tag:trill", "lane:3", "density:limit"]).await;
    for key in ["tag:trill", "density:limit"] {
        let weakness = source(&format!("weakness&focus_key={key}")).await;
        assert_eq!(weakness.body["data"]["focus_key"], key);
        assert_eq!(weakness.body["data"]["candidates"][0]["md5"], failed, "{key}");
    }
    assert_eq!(source("weakness&focus_key=lane:3").await.code(), "AI_NOT_ENOUGH_DATA");

    let missing = source(&format!("goal&goal_id={GOAL_ID}")).await;
    assert_eq!(details(&missing), (404, "NOT_FOUND", None, Some("goal_not_found")));
    let goal = json!({ "kind": "clear_all_level", "table": "insane1", "level": records.level(1) });
    let goal = records.post(GOALS, goal).await.body["data"].clone();
    let query = format!("goal&goal_id={}", goal["id"].as_str().unwrap());
    let view = source(&query).await.body["data"].clone();
    assert_eq!((&view["goal_id"], &view["candidates"][0]["md5"]), (&goal["id"], &json!(failed)));
    records.reply(&json!({ "name_suffix": "x".repeat(41), "description": "", "items": [{ "md5": failed, "memo": "" }] }));
    let preview = records.post(PREVIEW, json!({ "source": "goal", "goal_id": goal["id"] })).await;
    assert_eq!(preview.body["data"]["output"]["name_suffix"], "목표");
    assert_eq!(records.sent()[0]["source"]["goal"], goal["progress"]["label"]);

    // Somebody else cannot look at the goal in any way.
    let session = records.server.game.sign_in(FREE).await;
    let id = goal["id"].as_str().unwrap();
    for request in [
        Request::get(&format!("{FOLDER}?source={query}")),
        Request::get(&format!("{GOALS}/{id}/plan")),
        Request::post(&format!("{GOALS}/{id}/plan")),
        Request::delete(&format!("{GOALS}/{id}")),
    ] {
        let answer = records.server.game.send(&request.session(&session).on_page()).await;
        assert_eq!(details(&answer), (404, "NOT_FOUND", None, Some("goal_not_found")));
    }
    assert_eq!(records.get(GOALS).await.as_array().unwrap().len(), 1);
    records.stop().await;
}

#[tokio::test]
async fn refuses_goals_that_nobody_can_reach() {
    let records = Records::start("rbms_ai_goal_refusals").await;
    let level = records.level(1);
    for (goal, field) in [
        (
            json!({ "kind": "clear_all_level", "table": "insane1", "level": "nowhere" }),
            "level",
        ),
        (
            json!({ "kind": "lamp_count_at_level", "table": "insane1", "level": level, "lamp": "Failed", "count": 1 }),
            "lamp",
        ),
        (
            json!({ "kind": "lamp_count_at_level", "table": "insane1", "level": level, "lamp": "Hard", "count": 2000 }),
            "count",
        ),
        (
            json!({ "kind": "ex_rate_on_chart", "table": "insane1", "md5": "f".repeat(32), "ex_rate": 90 }),
            "md5",
        ),
    ] {
        let answer = records.post(GOALS, goal).await;
        assert_eq!(details(&answer), (400, "VALIDATION_ERROR", Some(field), Some("invalid_goal")));
    }
    let elsewhere = json!({ "kind": "clear_all_level", "table": "satellite", "level": level });
    assert_eq!(records.post(GOALS, elsewhere).await.code(), "IR_TABLE_NOT_FOUND");
    let residual = json!({ "kind": "weakness_residual", "table": "insane1", "key": "tag:trill", "target_residual": -0.02 });
    assert_eq!(records.post(GOALS, residual.clone()).await.code(), "AI_NOT_ENOUGH_DATA");
    assert_eq!(records.count("rbms_ai_goal").await, 0);

    records.stop().await;
}

#[tokio::test]
async fn follows_goals_until_they_are_put_away() {
    let records = Records::start("rbms_ai_goals").await;
    let failed = records.play_some().await;
    records.describe(&failed, 0.3, 10.0).await;
    let level = records.level(1);
    let residual = json!({ "kind": "weakness_residual", "table": "insane1", "key": "tag:trill", "target_residual": -0.02 });
    records.weaken(OWNER, &["tag:trill"]).await;
    let made = records.post(GOALS, residual).await;
    assert_eq!(made.status, 201, "{}", made.body);
    let weakness = made.body["data"].clone();
    let params = json!({ "kind": "weakness_residual", "table": "insane1", "key": "tag:trill", "target_residual": -0.02, "baseline": null });
    assert_eq!(weakness["params"], params);
    assert_eq!(weakness["progress"]["current"], Value::Null);
    let rate = json!({ "kind": "ex_rate_on_chart", "table": "insane1", "md5": failed.to_uppercase(), "ex_rate": 60 });
    let rate = records.post(GOALS, rate).await.body["data"].clone();
    assert_eq!(
        (&rate["progress"]["done"], &rate["progress"]["achieved"]),
        (&json!(true), &json!(60))
    );
    let clear = json!({ "kind": "clear_all_level", "table": "insane1", "level": level });
    let clear = records.post(GOALS, clear).await.body["data"].clone();
    assert_eq!(records.get(GOALS).await, json!([weakness, rate, clear]));
    let stored: Vec<(String, String)> = sqlx::query_as("SELECT kind, CAST(params AS CHAR) FROM rbms_ai_goal ORDER BY created_at, id")
        .fetch_all(records.server.game.database())
        .await
        .unwrap();
    assert_eq!(stored[1].0, "ex_rate_on_chart");
    assert_eq!(
        serde_json::from_str::<Value>(&stored[1].1).unwrap(),
        json!({ "table": "insane1", "md5": failed, "ex_rate": 60 })
    );

    let plan = |goal: &Value| format!("{GOALS}/{}/plan", goal["id"].as_str().unwrap());
    let reached = records.get(&plan(&rate)).await;
    assert_eq!(
        (&reached["notice"]["need"], &reached["remaining"]),
        (&json!("goal_reached"), &json!([]))
    );
    assert_eq!(records.post(&plan(&rate), Value::Null).await.code(), "AI_NOT_ENOUGH_DATA");
    let trill = records.get(&plan(&weakness)).await;
    assert_eq!(trill["remaining"][0]["md5"], failed);
    assert_eq!(trill["remaining"][0]["tags"], json!([{ "tag": "trill", "ratio": 0.3 }]));
    let view = records.get(&plan(&clear)).await;
    assert_eq!(
        (view["remaining"].as_array().unwrap().len(), &view["remaining"][0]),
        (20, &trill["remaining"][0])
    );
    records.reply(&json!({ "summary": "요약", "steps": [
        { "week_index": 2, "focus": "둘", "chart_md5s": [failed, "elsewhere"], "check_key": "goal" },
        { "week_index": 1, "focus": "하나", "chart_md5s": [], "check_key": format!("chart.{failed}") },
        { "week_index": 9, "focus": "아홉", "chart_md5s": [], "check_key": "goal" },
    ] }));
    let planned = records.send(Request::post(&plan(&clear))).await.body["data"].clone();
    let weeks: Vec<_> = planned["output"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["week_index"].clone())
        .collect();
    assert_eq!(
        (weeks, &planned["output"]["steps"][1]["chart_md5s"]),
        (vec![json!(1), json!(2)], &json!([failed]))
    );
    assert_eq!(records.sent()[0]["remaining"], view["remaining"]);
    assert_eq!(records.get(&plan(&clear)).await["ai"]["output"], planned["output"]);

    let archive = || records.send(Request::delete(&format!("{GOALS}/{}", clear["id"].as_str().unwrap())));
    assert_eq!(archive().await.status, 204);
    assert_eq!(archive().await.status, 404);
    assert_eq!(records.send(Request::get(&plan(&clear))).await.status, 404);
    assert_eq!(
        details(&records.send(Request::delete(&format!("{GOALS}/x"))).await),
        (400, "VALIDATION_ERROR", Some("goalId"), None)
    );
    // One that cannot be read is as good as none.
    records
        .run("UPDATE rbms_ai_goal SET params = '{}' WHERE kind = 'ex_rate_on_chart'")
        .await;
    assert_eq!(records.get(GOALS).await.as_array().unwrap().len(), 1);
    records.stop().await;
}

#[tokio::test]
async fn has_no_more_than_ten_goals_at_once() {
    let records = Records::start("rbms_ai_goal_limit").await;
    let level = records.level(1);
    // Goals that arrive together do not get past the limit.
    let more = (0..15).map(|_| records.post(GOALS, json!({ "kind": "clear_all_level", "table": "insane1", "level": level })));
    let more = futures_util::future::join_all(more).await;
    assert_eq!(more.iter().filter(|answer| answer.status == 201).count(), 10);
    let refused = more.iter().find(|answer| answer.status != 201).unwrap();
    assert_eq!(details(refused), (400, "VALIDATION_ERROR", Some("goal"), Some("active_goal_limit")));
    assert_eq!(records.get(GOALS).await.as_array().unwrap().len(), 10);
    records.stop().await;
}

/// Stores plays on a chart in the week of October 19, 2026, and around it. Returns the MD5 of the chart.
async fn seed_week(records: &Records) -> String {
    // A Monday.
    let monday = 1_792_368_000_000_i64;
    let md5 = records.charts(0).swap_remove(0);
    records
        .run(&format!(
            "INSERT INTO rbms_chart (sha256, md5, title) VALUES (SHA2('a', 256), '{md5}', 'Alpha')"
        ))
        .await;
    let score = |id: &str, time: i64, values: &str, extra: &str| {
        let played_at = monday + time;
        format!(
            "INSERT INTO rbms_score (id, account_id, chart_sha256, played_at, clear, gauge, ex_score, notes, pgreat, fast, slow, scratch_auto,
                 auto_offset, autoplay, extra) VALUES ('{id}', '{OWNER}', SHA2('a', 256), {played_at}, {values}, {extra})"
        )
    };
    for (id, time, values, extra) in [
        ("before", -8 * DAY_MS, "4, 2, 1000, 1000, 10, 0, 0, 0, 0, 0", "NULL"),
        (
            "last",
            -1,
            "4, 2, 1100, 1000, 10, 1, 3, 0, 0, 0",
            r#"'{"mean_offset_us":-1500,"rule_version":4}'"#,
        ),
        (
            "one",
            0,
            "6, 3, 1200, 1000, 10, 3, 1, 0, 0, 0",
            r#"'{"mean_offset_us":1500.5,"rule_version":5}'"#,
        ),
        (
            "two",
            DAY_MS,
            "1, 3, 1300, 1000, 30, 0, 0, 0, 0, 0",
            r#"'{"mean_offset_us":2500,"rule_version":4.0}'"#,
        ),
        (
            "old",
            2 * DAY_MS,
            "1, 3, 1, 1000, 1000, 0, 0, 0, 0, 0",
            r#"'{"mean_offset_us":99000,"rule_version":3}'"#,
        ),
        (
            "text",
            3 * DAY_MS,
            "1, 3, 1, 1000, 1000, 0, 0, 0, 0, 0",
            r#"'{"mean_offset_us":99000,"rule_version":"4"}'"#,
        ),
        (
            "null",
            4 * DAY_MS,
            "1, 3, 1, 1000, 1000, 0, 0, 0, 0, 0",
            r#"'{"mean_offset_us":99000,"rule_version":null}'"#,
        ),
        ("list", 5 * DAY_MS, "1, 3, 1, 1000, 1000, 0, 0, 0, 0, 0", "'[1]'"),
        (
            "auto",
            7 * DAY_MS - 1,
            "1, 3, 1, 1000, 1000, 0, 0, 0, 1, 0",
            r#"'{"mean_offset_us":99000,"rule_version":4}'"#,
        ),
        ("demo", 6 * DAY_MS, "10, 3, 2000, 1000, 1000, 9, 0, 0, 0, 1", "NULL"),
        ("next", 7 * DAY_MS, "10, 3, 2000, 1000, 1000, 9, 0, 0, 0, 0", "NULL"),
    ] {
        records.run(&score(id, time, values, extra)).await;
    }
    md5
}

#[tokio::test]
async fn sums_up_a_week() {
    let records = Records::start("rbms_ai_week").await;
    let path = "/fe/me/ai/weekly";
    let md5 = &seed_week(&records).await;
    let week = records.get(&format!("{path}?week=2026-10-19")).await;
    assert_eq!(
        week["week"],
        json!({ "start": "2026-10-19", "end": "2026-10-25", "in_progress": false })
    );
    let totals = json!({
        "plays": 7, "charts": 1, "active_days": 7, "first_plays": 0, "lamp_ups": 1, "new_clears": 0, "ex_ups": 1, "fast": 3, "slow": 1,
        "fast_share": 0.75, "mean_offset_ms": 2.3,
    });
    assert_eq!(week["totals"], totals);
    assert_eq!(
        (&week["previous"]["plays"], &week["previous"]["mean_offset_ms"]),
        (&json!(1), &json!(-1.5))
    );
    let change = &week["lamp_changes"][0];
    assert_eq!(
        (&change["title"], &change["key"]),
        (&json!("Alpha"), &json!(format!("chart.{md5}")))
    );
    assert_eq!((&change["from_lamp"], &change["to_lamp"]), (&json!("Easy"), &json!("Hard")));
    assert_eq!((&change["from_ex_rate"], &change["to_ex_rate"]), (&json!(55), &json!(65)));
    let label = records.server.game.rbms().level_label(md5).unwrap();
    assert_eq!(
        week["levels"],
        json!([{ "key": format!("level.{}", label.as_ref().unwrap()), "level": label, "plays": 7, "lamp_ups": 1 }])
    );
    assert_eq!(
        (&week["focus"], &week["notice"], &week["ai"]),
        (&json!([]), &Value::Null, &Value::Null)
    );

    for refused in ["2026-10-20", "2026-02-30", "2999-12-30"] {
        let answer = records.send(Request::get(&format!("{path}?week={refused}"))).await;
        assert_eq!(
            details(&answer),
            (400, "VALIDATION_ERROR", Some("week"), Some("not_a_past_monday")),
            "{refused}"
        );
    }
    records.stop().await;
}

#[tokio::test]
async fn reviews_a_week() {
    let records = Records::start("rbms_ai_week_review").await;
    let path = "/fe/me/ai/weekly";
    seed_week(&records).await;
    records.weaken(OWNER, &["tag:trill", "tag:jack", "fatigue", "lane:3"]).await;
    let focus = records.get(&format!("{path}?week=2026-10-19")).await["focus"].clone();
    let nothing = json!({ "key": "fatigue", "kind": "fatigue", "unit": "ex_residual", "profile_value": -0.05, "value": null, "previous": null, "plays": 0, "previous_plays": 0 });
    assert_eq!((focus.as_array().unwrap().len(), &focus[2]), (3, &nothing));

    assert_eq!(records.post(path, json!({})).await.code(), "AI_NOT_ENOUGH_DATA");
    records.assert_unasked();
    records.reply(&json!({ "headline": "한 주", "next_week": "다음", "highlights": [
        { "key": "week.plays", "title": "판", "body": "일곱 판", "tone": "neutral" }, { "key": "week.sleep", "title": "잠", "body": "", "tone": "neutral" },
    ] }));
    let review = records.post(path, json!({ "week": "2026-10-19" })).await;
    assert_eq!(
        (review.status, review.body["data"]["output"]["highlights"].as_array().unwrap().len()),
        (200, 1)
    );
    assert_eq!(records.sent()[0]["metrics"][0], json!({ "key": "week.plays", "value": 7 }));
    assert_eq!(records.get(&format!("{path}?week=2026-10-19")).await["ai"]["is_current"], true);
    assert_eq!(records.get(&format!("{path}?week=2026-10-12")).await["ai"], Value::Null);
    records.stop().await;
}

#[tokio::test]
async fn searches_the_records_of_a_player() {
    let records = Records::start("rbms_ai_question").await;
    let failed = records.play_some().await;
    records.describe(&failed, 0.05, 10.0).await;
    records.play(FREE, &failed, 10, 2000).await;
    let cleared = records.charts(0).len();
    // The seed has two plays of its own.
    let all = records.search(&[]).await.unwrap();
    assert_eq!(all.len(), cleared + 3);
    assert!(all.iter().all(|row| row["lamp"] != "Max"));
    let sha256 = "ab".repeat(32);
    records
        .run(&format!(
            "UPDATE rbms_chart SET title = '100%_\\\\ Ｆull' WHERE sha256 = '{sha256}';
             UPDATE rbms_score SET random = 'Mirror', gauge = 3, played_at = 86400000 WHERE id = 'sc_seed-owner-1';
             INSERT INTO rbms_training_chart (id, account_id, md5, sha256, title, play_level, bpm, note_count, length_ms, generator_version, spec,
                 request, profile_snapshot, bms, provider, model, created_at)
             VALUES ('own', '{OWNER}', 'own', '{sha256}', '', 1, 1, 1, 1, 1, '{{}}', '{{}}', '{{}}', '', '', '', 0),
                    ('other', '{FREE}', 'other', (SELECT sha256 FROM rbms_chart WHERE md5 = '{failed}'), '', 1, 1, 1, 1, 1, '{{}}', '{{}}', '{{}}', '', '', '', 0)"
        ))
        .await;
    for (filters, count) in [
        (&[("lamp", "eq", "failed")][..], 1),
        (&[("lamp", "ne", "Failed")], cleared + 2),
        (&[("lamp", "in", "Failed,Normal")], 2),
        (&[("gauge", "eq", "Hard")], 1),
        (&[("random", "ne", "Off")], 1),
        (&[("random", "in", "Mirror,Spiral")], 1),
        (&[("ex_rate", "gte", "90")], 1),
        (&[("ex_rate", "gte", "90.01")], 0),
        (&[("ex_rate", "lte", "60")], 1),
        (&[("bp", "eq", "7")], cleared + 1),
        (&[("played_at", "gte", "1970-01-02"), ("played_at", "lte", "1970-01-02")], 1),
        (&[("scratch_auto", "eq", "true")], 0),
        (&[("title", "contains", "%_\\")], 2),
        (&[("title", "contains", "%%")], 0),
        (&[("tag", "eq", "trill")], 1),
        (&[("tag", "in", "jack,dense")], 0),
        (&[("training", "eq", "true")], 2),
        (&[("training", "eq", "false")], cleared + 1),
    ] {
        assert_eq!(records.search(filters).await.unwrap().len(), count, "{filters:?}");
    }
    let level = records.level(1);
    let size = records.charts(1).len().min(100);
    let rows = records.search(&[("level", "eq", &level)]).await.unwrap();
    assert_eq!(
        (rows.len(), &rows[0]["chart_md5"], &rows[1]["lamp"]),
        (size, &json!(failed), &json!("NoPlay"))
    );
    assert_eq!(
        (&rows[0]["bp"], &rows[0]["ex_rate"], &rows[1]["score_id"]),
        (&json!(7), &json!(60), &Value::Null)
    );
    assert_eq!(
        records
            .search(&[("level", "eq", &level), ("lamp", "gte", "Failed")])
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        records
            .search(&[("table", "eq", "insane1"), ("tag", "eq", "trill")])
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(records.search(&[("bp", "in", "1")]).await, None);
    records.stop().await;
}

#[tokio::test]
async fn searches_the_better_result_on_a_chart() {
    let records = Records::start("rbms_ai_question_best").await;
    let failed = records.play_some().await;
    let level = records.level(1);
    // The better of the two results on a chart counts, unless somebody asks for one of them.
    records
        .run(&format!(
            "INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score, minbp, scratch_auto)
             SELECT chart_sha256, account_id, score_id, 3, 1900, 1, TRUE FROM rbms_chart_best best
             WHERE account_id = '{OWNER}' AND chart_sha256 = SHA2('{failed}', 256)"
        ))
        .await;
    for (scratch_auto, lamp) in [
        (None, "LightAssistEasy"),
        (Some("false"), "Failed"),
        (Some("true"), "LightAssistEasy"),
    ] {
        let mut filters = vec![("level", "eq", level.as_str()), ("lamp", "gte", "Failed")];
        filters.extend(scratch_auto.map(|value| ("scratch_auto", "eq", value)));
        let rows = records.search(&filters).await.unwrap();
        assert_eq!((rows.len(), &rows[0]["lamp"]), (1, &json!(lamp)), "{scratch_auto:?}");
    }
    records.stop().await;
}

#[tokio::test]
async fn turns_a_question_into_filters_only_once() {
    let records = Records::start("rbms_ai_question_asked").await;
    records.play_some().await;
    let level = records.level(1);
    let mut translation = search(&[("lamp", "eq", "Failed")]);
    translation["limit"] = 500.into();
    translation["explanation"] = "가".repeat(301).into();
    records.reply(&translation);
    let asked = records.post(QUESTION, json!({ "question": "  실패한　판 " })).await.body["data"].clone();
    assert_eq!((&asked["plan"]["limit"], &asked["ai"]["cached"]), (&json!(100), &json!(false)));
    assert_eq!(asked["plan"]["explanation"], "가".repeat(300));
    assert_eq!(asked["result"]["rows"].as_array().unwrap().len(), 1);
    assert_eq!(records.sent()[0]["question"], "실패한 판");
    let again = records.post(QUESTION, json!({ "question": "실패한 판" })).await.body["data"].clone();
    assert_eq!((&again["ai"]["cached"], &again["result"]), (&json!(true), &asked["result"]));
    records.assert_unasked();

    // The filters are not lost when the search fails after the service has answered.
    records.run("RENAME TABLE rbms_chart_best TO hidden").await;
    records.reply(&json!({ "filters": [{ "field": "level", "op": "eq", "value": level }], "sort_field": "bp", "sort_dir": "asc", "limit": 5, "explanation": "" }));
    assert_eq!(records.post(QUESTION, json!({ "question": "레벨" })).await.status, 500);
    records.run("RENAME TABLE hidden TO rbms_chart_best").await;
    records.sent();
    let answer = records.post(QUESTION, json!({ "question": "레벨" })).await.body["data"].clone();
    assert_eq!(
        (&answer["ai"]["cached"], answer["result"]["rows"].as_array().unwrap().len()),
        (&json!(true), 5)
    );
    records.assert_unasked();

    records.reply(&json!({ "filters": [{ "field": "user_id", "op": "eq", "value": "1" }], "sort_field": "bp", "sort_dir": "asc", "limit": 5, "explanation": "" }));
    assert_eq!(
        records.post(QUESTION, json!({ "question": "남의 기록" })).await.code(),
        "AI_OUTPUT_INVALID"
    );
    records.stop().await;
}
