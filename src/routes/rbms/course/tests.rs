use std::{collections::BTreeMap, time::Duration};

use axum::http::HeaderMap;
use futures_util::future::join_all;
use serde_json::{Value, json};
use sqlx::{MySqlPool, query, query_as, query_scalar, raw_sql};
use tokio::time::{sleep, timeout};

use crate::{
    rbms::{
        award_dans_again,
        course::{
            catalog::{self, GroupPlan},
            definition::{CourseDefinition, bundled},
            table::{TableSource, read_table},
        },
        dan::{all_dan_courses, award::AwardTotals, award_for_courses},
        store_bundled_courses,
        testing::{Answer, FREE_TOKEN, GameServer, OWNER_TOKEN, Request},
    },
    site::Site,
    testing::{TestServer, local_database_url},
};

const PLAYED_AT: i64 = 1_760_000_000_000;
const ADMIN_TOKEN: &str = "rbms_token-of-the-admin";
const SP_NAME: &str = "GENOSIDE 2018 SP";

fn judge() -> Value {
    json!({ "pgreat": 0, "great": 0, "good": 0, "bad": 0, "poor": 0, "miss": 0, "fast": 0, "slow": 0, "combobreak": 0 })
}

fn play(player: &str, course_hash: &str, offset: i64) -> Value {
    json!({
        "course_hash": course_hash, "player": { "id": player }, "clear": "Hard", "ex_score": 0, "judge": judge(), "minbp": 5,
        "played_at": PLAYED_AT + offset,
    })
}

fn with(mut body: Value, changes: Value) -> Value {
    let Value::Object(changes) = changes else {
        panic!("only objects have fields");
    };
    body.as_object_mut().unwrap().extend(changes);
    body
}

/// A run that earns the dan of a course.
fn dan_play(player: &str, course: &crate::rbms::course::definition::Course, offset: i64) -> Value {
    let charts: Vec<_> = course
        .charts
        .iter()
        .map(|chart| json!({ "md5": chart.md5, "sha256": chart.sha256 }))
        .collect();
    let stages = vec![json!({ "gauge": "Class", "random": "Off", "lntype": 0 }); charts.len()];
    let changes = json!({
        "clear": "Normal", "gauge_value": 12.5, "gauge": "Class", "course_gauge": "LR2", "charts": charts, "stages": stages,
    });
    with(play(player, &course.course_hash, offset), changes)
}

async fn submit(server: &GameServer, token: &str, body: Value) -> Answer {
    server.send(&Request::post("/courses").token(token).json(body)).await
}

async fn count(database: &MySqlPool, sql: &'static str) -> i64 {
    query_scalar(sql).fetch_one(database).await.unwrap()
}

/// The courses of a table that lists these levels.
fn stella(levels: &[u32]) -> CourseDefinition {
    let source = TableSource {
        id: "stella-st",
        name: "Stella",
        source_name: "Stella",
        maker: "maker",
        page_url: "https://example.test/st",
        header_url: "https://example.test/st/header.json",
        data_url: "https://example.test/st/score.json",
        header_sha256: "",
        data_sha256: "",
        fetched_at: PLAYED_AT,
        keys: 7,
        position: 2,
    };
    let md5 = |number: u32| format!("{number:032x}");
    let courses = levels
        .iter()
        .map(|level| json!({ "name": format!("Stella Skill Simulator 4th st{level}"), "md5": [md5(level * 2 + 1), md5(level * 2 + 2)] }));
    let first = md5(1);
    read_table(&source, Some(&courses.collect()), [(first.as_str(), "First stage")])
}

fn counts(plan: &GroupPlan) -> [usize; 6] {
    [
        plan.inserted,
        plan.changed,
        plan.unchanged,
        plan.deactivated,
        plan.dan_courses,
        plan.new_dan_hashes.len(),
    ]
}

#[tokio::test]
async fn stores_courses_once_however_often_it_is_asked_to() {
    let server = GameServer::start("rbms_course_catalog").await;
    let (database, courses) = (server.database(), bundled().unwrap());
    let planned = catalog::plan(database, &courses).await.unwrap();
    assert_eq!(planned.iter().map(counts).collect::<Vec<_>>(), [[22, 0, 0, 0, 22, 22]; 2]);
    assert_eq!(count(database, "SELECT COUNT(*) FROM rbms_course").await, 0);
    assert_eq!(catalog::store(database, &courses).await.unwrap(), planned);
    for _ in 0..2 {
        let again = catalog::store(database, &courses).await.unwrap();
        assert_eq!(again.iter().map(counts).collect::<Vec<_>>(), [[0, 0, 22, 0, 22, 0]; 2]);
    }
    assert_eq!(count(database, "SELECT COUNT(*) FROM rbms_course_chart").await, 176);

    let mut changed = bundled().unwrap();
    changed.groups.truncate(1);
    changed.groups[0].courses[1].trophy.clear();
    changed.groups[0].courses[2].charts[0].title = "Another title".to_owned();
    changed.groups[0].courses.swap(3, 4);
    let plan = catalog::store(database, &changed).await.unwrap();
    assert_eq!(counts(&plan[0]), [0, 4, 18, 0, 22, 0]);
    assert_eq!(counts(&catalog::plan(database, &changed).await.unwrap()[0]), [0, 0, 22, 0, 22, 0]);
    server.stop().await;
}

#[tokio::test]
async fn courses_that_a_table_dropped_stay_with_their_dan() {
    let server = GameServer::start("rbms_course_dropped").await;
    let database = server.database();
    for (levels, expected) in [
        (&[0, 1, 2][..], [3, 0, 0, 0, 3, 3]),
        (&[0, 1], [0, 0, 2, 1, 2, 0]),
        (&[0, 1], [0, 0, 2, 0, 2, 0]),
        (&[0, 1, 2, 3], [1, 1, 2, 0, 4, 1]),
        (&[], [0, 0, 0, 4, 0, 0]),
        (&[0], [0, 1, 0, 0, 1, 0]),
    ] {
        let plan = catalog::store(database, &stella(levels)).await.unwrap();
        assert_eq!(counts(&plan[0]), expected, "{levels:?}");
    }
    let dropped = &stella(&[2]).groups[0].courses[0].course_hash;
    let answer = server.send(&Request::get(&format!("/fe/courses/{dropped}/catalog"))).await;
    assert_eq!(answer.status, 200);
    let entry = &answer.body["data"];
    assert_eq!((&entry["active"], &entry["dan"]["label"]), (&json!(false), &json!("st2")));
    let first = &stella(&[0]).groups[0].courses[0].course_hash;
    let entry = server.send(&Request::get(&format!("/fe/courses/{first}/catalog"))).await.body;
    assert_eq!(entry["data"]["charts"][0]["title"], "First stage");
    assert_eq!(entry["data"]["charts"][1]["title"], "");
    server.stop().await;
}

#[tokio::test]
async fn shows_the_courses_to_everybody() {
    let server = GameServer::start("rbms_course_pages").await;
    catalog::store(server.database(), &stella(&[0, 1])).await.unwrap();
    catalog::store(server.database(), &bundled().unwrap()).await.unwrap();
    let answer = server.send(&Request::get("/fe/courses")).await;
    assert_eq!(
        (answer.status, &answer.headers["cache-control"]),
        (200, &"private, no-store".parse().unwrap())
    );
    let groups = answer.body["data"]["groups"].as_array().unwrap();
    let sizes: Vec<_> = groups
        .iter()
        .map(|group| (group["id"].as_str().unwrap(), group["courses"].as_array().unwrap().len()))
        .collect();
    assert_eq!(sizes, [("genoside-2018-sp", 22), ("genoside-2018-dp", 22), ("stella-st", 2)]);
    let first = &bundled().unwrap().groups[0].courses[0];
    assert_eq!(
        groups[0]["courses"][0],
        json!({
            "course_hash": first.course_hash, "name": first.name, "stage_count": 4, "active": true,
            "dan": { "system": "genoside2018_sp", "system_name": SP_NAME, "label": "初段", "rank": 1 },
        })
    );
    let course = server.send(&Request::get(&format!("/courses/{}", first.course_hash))).await.body;
    assert_eq!(course["constraint"], json!(["grade_mirror", "gauge_lr2", "ln"]));
    assert_eq!(course["charts"][0], json!({ "md5": first.charts[0].md5, "sha256": "" }));
    for path in ["/courses/nothing", "/courses/meta", "/fe/courses/nothing/catalog"] {
        let answer = server.send(&Request::get(path)).await;
        assert_eq!((answer.status, answer.code()), (404, "IR_COURSE_NOT_FOUND"), "{path}");
    }

    // Everything that anybody may read shares a limit.
    let visitor = |path: &str| Request::get(path).of_client("203.0.113.9");
    for number in 0..120 {
        let path = if number % 2 == 0 {
            "/fe/courses"
        } else {
            "/fe/courses/nothing/catalog"
        };
        assert_ne!(server.send(&visitor(path)).await.status, 429, "{number}");
    }
    for path in ["/fe/courses", "/fe/courses/nothing/catalog"] {
        assert_eq!(server.send(&visitor(path)).await.code(), "RATE_LIMITED");
    }
    assert_eq!(server.send(&visitor("/courses/nothing/ranking")).await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn only_the_game_of_a_player_sends_their_runs() {
    let server = GameServer::start("rbms_course_guard").await;
    let request = || Request::post("/courses").json(play("owner", "a-course", 0));
    let page = server.sign_in("rbms-user-owner").await;
    for (request, status, code) in [
        (request(), 401, "UNAUTHORIZED"),
        (request().token("rbms_unknown"), 401, "UNAUTHORIZED"),
        (request().token("rbms_revoked-token-of-the-owner"), 401, "UNAUTHORIZED"),
        (request().token("hub-owner"), 401, "UNAUTHORIZED"),
        (request().session(&page).on_page(), 401, "UNAUTHORIZED"),
        (request().session(&page), 403, "FORBIDDEN"),
        (request().token(FREE_TOKEN), 403, "FORBIDDEN"),
        (Request::put("/courses").token(OWNER_TOKEN), 405, "METHOD_NOT_ALLOWED"),
        (Request::post("/courses/meta").token(ADMIN_TOKEN), 405, "METHOD_NOT_ALLOWED"),
    ] {
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (status, code));
    }
    assert_eq!(count(server.database(), "SELECT COUNT(*) FROM rbms_course_score").await, 0);
    // Somebody known who sends what is refused is written down.
    let refusals: Vec<(String, bool, Option<String>)> = query_as("SELECT account_id, accepted, score_id FROM rbms_submission_audit")
        .fetch_all(server.database())
        .await
        .unwrap();
    assert_eq!(refusals, [("rbms-user-free".to_owned(), false, None)]);
    server.stop().await;
}

#[tokio::test]
async fn refuses_wrong_runs_and_writes_them_down() {
    let server = GameServer::start("rbms_course_refused").await;
    let body = || play("Kuro_neko", "a-course", 0);
    let judge = |change| with(judge(), change);
    let cases = [
        (with(body(), json!({ "api_version": 2 })), 400, "IR_API_VERSION_UNSUPPORTED", None),
        (
            with(body(), json!({ "played_at": 4_102_444_800_000_i64 })),
            400,
            "VALIDATION_ERROR",
            Some("played_at"),
        ),
        (with(body(), json!({ "ex_score": 1 })), 400, "VALIDATION_ERROR", Some("ex_score")),
        (
            with(body(), json!({ "judge": judge(json!({ "pgreat": 1 })) })),
            400,
            "VALIDATION_ERROR",
            Some("judge"),
        ),
        (
            with(body(), json!({ "judge": judge(json!({ "bad": 6 })) })),
            400,
            "VALIDATION_ERROR",
            Some("minbp"),
        ),
        (
            with(body(), json!({ "charts": [{}, { "md5": "X" }] })),
            400,
            "VALIDATION_ERROR",
            Some("charts.1.md5"),
        ),
        (
            with(body(), json!({ "stages": [{ "gauge": "None" }] })),
            400,
            "VALIDATION_ERROR",
            Some("stages.0.gauge"),
        ),
        (
            with(body(), json!({ "text": "x".repeat(256 * 1024) })),
            413,
            "IR_PAYLOAD_TOO_LARGE",
            None,
        ),
    ];
    for (number, (body, status, code, field)) in (1..).zip(cases) {
        let request = Request::post("/courses")
            .token(FREE_TOKEN)
            .json(body)
            .of_client("203.0.113.5, 10.0.0.1");
        let answer = server.send(&request.header("user-agent", &"a".repeat(300))).await;
        assert_eq!((answer.status, answer.code()), (status, code));
        assert_eq!(answer.body["error"]["details"]["field"].as_str(), field, "{code}");
        let refused = "SELECT COUNT(*) FROM rbms_submission_audit
                       WHERE accepted = FALSE AND ip = '203.0.113.5' AND CHAR_LENGTH(user_agent) = 255 AND flags = CAST('[]' AS JSON)";
        assert_eq!(count(server.database(), refused).await, number);
    }
    assert_eq!(count(server.database(), "SELECT COUNT(*) FROM rbms_course_score").await, 0);

    // These few are all that is left of the requests of this minute. Without a turn, nothing is read or written down.
    for _ in 8..60 {
        assert_eq!(submit(&server, FREE_TOKEN, json!({})).await.status, 400);
    }
    let answer = submit(&server, FREE_TOKEN, body()).await;
    assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
    assert_eq!(count(server.database(), "SELECT COUNT(*) FROM rbms_submission_audit").await, 60);
    assert_eq!(submit(&server, OWNER_TOKEN, play("owner", "a-course", 0)).await.status, 201);
    server.stop().await;
}

#[tokio::test]
async fn keeps_what_the_game_sends() {
    let server = GameServer::start("rbms_course_contract").await;
    let mut body: Value = serde_json::from_str(include_str!("../../../../contract/rbms/client-requests/course-normal.json")).unwrap();
    body["player"]["id"] = "owner".into();
    let answer = submit(&server, OWNER_TOKEN, body.clone()).await;
    assert_eq!(answer.status, 201);
    let id = answer.body["score_id"].as_str().unwrap();
    assert!(id.starts_with("cs_") && id.len() == 33);
    let expected = json!({
        "accepted": true, "rank": 1, "previous_best": null, "message": "saved", "ranked": true, "flags": ["UNKNOWN_BUILD"],
        "is_new_best": true, "score_id": id,
    });
    assert_eq!(answer.body.to_string(), expected.to_string());
    let path = format!("/courses/{}/ranking", body["course_hash"].as_str().unwrap());
    let ranking = server.send(&Request::get(&path)).await.body;
    assert_eq!(ranking.as_array().unwrap().len(), 1);
    assert_eq!(ranking[0]["player"], json!({ "id": "owner" }));
    assert_eq!((&ranking[0]["clear"], &ranking[0]["ex_score"]), (&json!("Max"), &json!(112)));
    assert_eq!((&ranking[0]["judge"]["pgreat"], &ranking[0]["extra"]), (&json!(56), &json!({})));

    let mut assisted: Value =
        serde_json::from_str(include_str!("../../../../contract/rbms/client-requests/course-scratch-auto.json")).unwrap();
    assisted["player"]["id"] = "owner".into();
    assisted["played_at"] = (PLAYED_AT + 1).into();
    assert_eq!(submit(&server, OWNER_TOKEN, assisted).await.body["message"], "saved (scratch auto)");
    let grade = "SELECT CAST(assist_grade AS SIGNED) FROM rbms_course_best WHERE scratch_auto = TRUE";
    assert_eq!(count(server.database(), grade).await, 2);
    server.stop().await;
}

/// A run whose points and mistakes the server only checks against each other.
fn scored(player: &str, course: &str, offset: i64, clear: &str, ex_score: i64, minbp: i64) -> Value {
    let judge = with(judge(), json!({ "great": ex_score }));
    let changes = json!({ "clear": clear, "ex_score": ex_score, "max_ex_score": ex_score * 2, "minbp": minbp, "judge": judge });
    with(play(player, course, offset), changes)
}

#[tokio::test]
async fn the_better_run_stays_the_best_in_whatever_order_they_arrive() {
    let server = GameServer::start("rbms_course_race").await;
    for round in 0..10 {
        let course = format!("race-{round}");
        let run = |offset, ex_score| submit(&server, OWNER_TOKEN, scored("owner", &course, offset, "Hard", ex_score, 5));
        let runs = [run(1, 3000), run(2, 4000), run(3, 3500)];
        let [first, second, third] = &join_all(runs).await[..] else {
            panic!("there are three");
        };
        assert_eq!([first.status, second.status, third.status], [201; 3]);
        let best: (i32, String) = query_as("SELECT ex_score, course_score_id FROM rbms_course_best WHERE course_hash = ?")
            .bind(&course)
            .fetch_one(server.database())
            .await
            .unwrap();
        assert_eq!(best, (4000, second.body["score_id"].as_str().unwrap().to_owned()));
    }
    server.stop().await;
}

#[tokio::test]
async fn finishes_a_run_that_was_only_stored_before() {
    let server = GameServer::start("rbms_course_resend").await;
    let body = scored("owner", "a-course", 0, "Hard", 100, 5);
    let first = submit(&server, OWNER_TOKEN, body.clone()).await;
    raw_sql("DELETE FROM rbms_course_best").execute(server.database()).await.unwrap();
    let again = submit(&server, OWNER_TOKEN, body).await;
    assert_eq!(
        (again.status, &again.body["rank"], &again.body["is_new_best"]),
        (200, &json!(1), &json!(false))
    );
    assert_eq!(again.body["message"], "duplicate submission ignored");
    assert_eq!(again.body["score_id"], first.body["score_id"]);
    let best = "SELECT COUNT(*) FROM rbms_course_best JOIN rbms_course_score ON id = course_score_id";
    assert_eq!(count(server.database(), best).await, 1);
    raw_sql("UPDATE rbms_course_best SET updated_at = '2026-01-01'")
        .execute(server.database())
        .await
        .unwrap();
    // The same second is not the same run here.
    assert_eq!(
        submit(&server, OWNER_TOKEN, scored("owner", "a-course", 1, "Hard", 100, 5))
            .await
            .status,
        201
    );
    assert_eq!(
        count(server.database(), "SELECT COUNT(*) FROM rbms_submission_audit WHERE accepted").await,
        2
    );
    // Only a better run changes when the best one was set, which decides about equal results.
    let recent = "SELECT COUNT(*) FROM rbms_course_best WHERE updated_at > '2026-01-02'";
    assert_eq!(count(server.database(), recent).await, 0);
    submit(&server, OWNER_TOKEN, scored("owner", "a-course", 2, "Hard", 100, 4)).await;
    assert_eq!(count(server.database(), recent).await, 1);
    server.stop().await;
}

#[tokio::test]
async fn finishes_a_run_that_the_game_no_longer_waits_for() {
    let server = GameServer::start("rbms_course_impatience").await;
    submit(&server, OWNER_TOKEN, scored("owner", "a-course", 0, "Hard", 100, 5)).await;
    let mut other = server.database().begin().await.unwrap();
    raw_sql("SELECT course_hash FROM rbms_course_best FOR UPDATE")
        .execute(&mut *other)
        .await
        .unwrap();
    let better = submit(&server, OWNER_TOKEN, scored("owner", "a-course", 10, "Hard", 200, 5));
    assert!(timeout(Duration::from_millis(500), better).await.is_err());
    other.rollback().await.unwrap();
    while server.server.state.background.running().contains_key("course") {
        sleep(Duration::from_millis(20)).await;
    }
    let best = "SELECT CAST(ex_score AS SIGNED) FROM rbms_course_best";
    assert_eq!(count(server.database(), best).await, 200);
    let written = "SELECT COUNT(*) FROM rbms_submission_audit WHERE accepted";
    assert_eq!(count(server.database(), written).await, 2);
    server.stop().await;
}

/// The database keeps the last of several fields with the same name, which is that of the server.
#[tokio::test]
async fn what_the_server_finds_out_counts_instead_of_what_the_game_adds() {
    let server = GameServer::start("rbms_course_extra").await;
    let extra = json!({ "flags": "mine", "note": [1.0, { "a": null }], "scratch_auto": 1, "ranked_without_assist": 7 });
    let body = with(play("owner", "a-course", 0), json!({ "extra": extra, "assist": ["BPM_GUIDE"] }));
    assert_eq!(submit(&server, OWNER_TOKEN, body).await.status, 201);
    let stored: Value = query_scalar("SELECT extra FROM rbms_course_score")
        .fetch_one(server.database())
        .await
        .unwrap();
    let expected = json!({
        "note": [1, { "a": null }], "flags": ["ASSIST", "UNKNOWN_BUILD"], "scratch_auto": false, "assist": ["BPM_GUIDE"],
        "ranked_without_assist": true,
    });
    assert_eq!(stored, expected);
    server.stop().await;
}

#[tokio::test]
async fn equal_results_share_a_place_and_stay_in_order() {
    let server = GameServer::start("rbms_course_ranking").await;
    let scratch_auto = json!({ "scratch_auto": true });
    for (token, body) in [
        (OWNER_TOKEN, scored("owner", "c", 1, "Hard", 100, 9)),
        (FREE_TOKEN, scored("Kuro_neko", "c", 2, "Hard", 100, 9)),
        (ADMIN_TOKEN, scored("admin", "c", 3, "Normal", 500, 0)),
        (ADMIN_TOKEN, with(scored("admin", "c", 4, "ExHard", 10, 50), scratch_auto.clone())),
        (OWNER_TOKEN, with(scored("owner", "c", 5, "Hard", 100, 9), scratch_auto)),
    ] {
        assert_eq!(submit(&server, token, body).await.status, 201);
    }
    let places = async |query: &str| {
        let answer = server.send(&Request::get(&format!("/courses/c/ranking{query}"))).await;
        let rows = answer.body.as_array().unwrap().iter();
        let rows = rows.map(|row| {
            let is_scratch_auto = row["extra"]["scratch_auto"].as_bool().unwrap_or_default();
            (
                row["player"]["id"].as_str().unwrap().to_owned(),
                row["rank"].as_i64().unwrap(),
                is_scratch_auto,
            )
        });
        rows.collect::<Vec<_>>()
    };
    // Of equal results, the earlier one comes first. Those of the same second are in the order of their accounts.
    raw_sql("UPDATE rbms_course_best SET updated_at = '2026-01-01' + INTERVAL (account_id <> 'rbms-user-owner') SECOND")
        .execute(server.database())
        .await
        .unwrap();
    let row = |player: &str, rank, is_scratch_auto| (player.to_owned(), rank, is_scratch_auto);
    let all = [row("owner", 1, false), row("Kuro_neko", 1, false), row("admin", 3, false)];
    assert_eq!(places("").await, all);
    assert_eq!(
        [places("?limit=1&page=1").await, places("?limit=1&page=2").await].concat(),
        all[..2]
    );
    // Equal results of the same player count as the one without help.
    let mixed = [row("admin", 1, true), row("owner", 2, false), row("Kuro_neko", 2, false)];
    assert_eq!(places("?include_scratch_auto=true").await, mixed);
    assert_eq!(places("?rival_of=Kuro_neko").await, [row("Kuro_neko", 1, false)]);
    raw_sql("INSERT INTO rbms_rival (account_id, rival_account_id) VALUES ('rbms-user-free', 'rbms-user-admin')")
        .execute(server.database())
        .await
        .unwrap();
    assert_eq!(
        places("?rival_of=Kuro_neko").await,
        [row("Kuro_neko", 1, false), row("admin", 2, false)]
    );
    assert_eq!(places("?rival_of=nobody").await, []);
    server.stop().await;
}

/// The dans that an account shows, with the id of each system.
async fn shown(server: &GameServer, account_id: &str) -> Vec<(&'static str, String)> {
    let mut dans = server.rbms().displayed_dans(&[account_id, "nobody"]).await.unwrap();
    assert!(!dans.contains_key("nobody"));
    let dans = dans.remove(account_id).unwrap_or_default().into_iter();
    dans.map(|dan| (dan.name, dan.label)).collect()
}

#[tokio::test]
async fn a_run_earns_a_dan_that_others_see() {
    let server = GameServer::start("rbms_dan_award").await;
    let courses = bundled().unwrap();
    catalog::store(server.database(), &courses).await.unwrap();
    let [first, second, ..] = &courses.groups[0].courses[..] else {
        panic!("there are 22");
    };
    let failed = json!({ "clear": "Failed", "gauge_value": 0 });
    let assisted = json!({ "clear": "LightAssistEasy", "scratch_auto": true, "assist": ["AUTO_SCRATCH"] });
    assert_eq!(
        submit(&server, OWNER_TOKEN, with(dan_play("owner", first, 0), failed)).await.status,
        201
    );
    assert_eq!(shown(&server, "rbms-user-owner").await, []);
    submit(&server, OWNER_TOKEN, with(dan_play("owner", second, 1), assisted)).await;
    assert_eq!(shown(&server, "rbms-user-owner").await, [(SP_NAME, "A-二段".to_owned())]);
    let score = submit(&server, OWNER_TOKEN, dan_play("owner", first, 2)).await.body["score_id"].clone();
    submit(
        &server,
        OWNER_TOKEN,
        with(dan_play("owner", first, 3), json!({ "course_gauge": "IIDX" })),
    )
    .await;
    let both = [(SP_NAME, "初段".to_owned()), (SP_NAME, "A-二段".to_owned())];
    assert_eq!(shown(&server, "rbms-user-owner").await, both);
    let kept: (String, String, i64, i8) =
        query_as("SELECT course_score_id, course_gauge, acquired_at, gauge FROM rbms_user_dan WHERE assisted = FALSE")
            .fetch_one(server.database())
            .await
            .unwrap();
    assert_eq!(kept, (score.as_str().unwrap().to_owned(), "LR2".to_owned(), PLAYED_AT + 2, 6));

    let profile = server.send(&Request::get("/auth/me").token(OWNER_TOKEN)).await.body;
    assert_eq!(
        profile["extra"]["dans"].to_string(),
        json!([
            { "system": "genoside2018_sp", "name": SP_NAME, "label": "初段", "assisted": false },
            { "system": "genoside2018_sp", "name": SP_NAME, "label": "A-二段", "assisted": true },
        ])
        .to_string()
    );
    submit(&server, OWNER_TOKEN, dan_play("owner", second, 4)).await;
    assert_eq!(shown(&server, "rbms-user-owner").await, [(SP_NAME, "二段".to_owned())]);
    server.stop().await;
}

#[tokio::test]
async fn a_run_counts_even_if_its_dan_cannot_be_judged() {
    let server = GameServer::start("rbms_dan_failure").await;
    raw_sql("DROP TABLE rbms_dan_course").execute(server.database()).await.unwrap();
    let answer = submit(&server, OWNER_TOKEN, play("owner", "a-course", 0)).await;
    assert_eq!((answer.status, &answer.body["accepted"]), (201, &json!(true)));
    raw_sql("DROP TABLE rbms_submission_audit")
        .execute(server.database())
        .await
        .unwrap();
    assert_eq!(submit(&server, OWNER_TOKEN, play("owner", "a-course", 1)).await.status, 201);
    raw_sql("DROP TABLE rbms_course_best").execute(server.database()).await.unwrap();
    let answer = submit(&server, OWNER_TOKEN, play("owner", "a-course", 2)).await;
    assert_eq!((answer.status, answer.code()), (500, "INTERNAL_ERROR"));
    server.stop().await;
}

const HELD: &str = "INSERT INTO rbms_user_dan
        (account_id, `system`, label, `rank`, course_hash, course_score_id, course_gauge, gauge, acquired_at, assisted) VALUES
    ('rbms-user-owner', 'genoside2018_sp', '初段', 1, 'gone', 'cs_1', 'LR2', 6, 1, 0),
    ('rbms-user-owner', 'genoside2018_sp', '二段', 2, 'gone', 'cs_2', 'IIDX', 6, 2, 1),
    ('rbms-user-owner', 'satellite', 'sl3', 3, 'gone', 'cs_3', 'LR2', 6, 3, 0),
    ('rbms-user-free', 'genoside2018_sp', '初段', 1, 'gone', 'cs_4', 'LR2', 6, 4, 0),
    ('rbms-user-free', 'newer_system', 'x', 1, 'gone', 'cs_5', 'LR2', 6, 5, 0)";

fn choose(body: Value) -> Request {
    Request::put("/fe/me/dans/display").on_page().json(body)
}

#[tokio::test]
async fn players_choose_what_others_see() {
    let server = GameServer::start("rbms_dan_choice").await;
    raw_sql(HELD).execute(server.database()).await.unwrap();
    let page = server.sign_in("rbms-user-owner").await;
    let satellite = ("Satellite", "sl3".to_owned());
    for (choice, label) in [
        (json!({ "mode": "label", "label": "二段", "assisted": true }), &["A-二段"][..]),
        (json!({ "mode": "label", "label": "初段" }), &["初段"]),
        (json!({ "mode": "hidden" }), &[]),
        (json!({ "mode": "auto" }), &["初段", "A-二段"]),
    ] {
        let answer = server
            .send(&choose(with(json!({ "system": "genoside2018_sp" }), choice)).session(&page))
            .await;
        assert_eq!(answer.status, 200);
        let systems = &answer.body["data"]["systems"];
        let answered = systems[0]["shown"]
            .as_array()
            .unwrap()
            .iter()
            .map(|dan| dan["label"].as_str().unwrap());
        assert_eq!(answered.collect::<Vec<_>>(), label);
        assert_eq!(systems.as_array().unwrap().len(), 4);
        let expected = label.iter().map(|label| (SP_NAME, (*label).to_owned())).chain([satellite.clone()]);
        assert_eq!(shown(&server, "rbms-user-owner").await, expected.collect::<Vec<_>>());
    }
    assert_eq!(count(server.database(), "SELECT COUNT(*) FROM rbms_user_dan_display").await, 0);

    for (body, field) in [
        (json!({ "system": "genoside2018_sp", "mode": "label", "label": "二段" }), "label"),
        (json!({ "system": "genoside2018_sp", "mode": "label", "label": "皆伝" }), "label"),
        (json!({ "system": "genoside2018_sp", "mode": "label" }), "label"),
        (
            json!({ "system": "genoside2018_sp", "mode": "label", "label": "初段", "assisted": null }),
            "assisted",
        ),
        (json!({ "system": "newer_system", "mode": "auto" }), "system"),
        (json!({ "system": "stella", "mode": "all" }), "mode"),
        (json!({}), "system"),
    ] {
        let answer = server.send(&choose(body).session(&page)).await;
        assert_eq!((answer.status, &answer.body["error"]["details"]["field"]), (400, &json!(field)));
    }
    let large = json!({ "system": "stella", "mode": "auto", "text": "x".repeat(1024) });
    assert_eq!(server.send(&choose(large).session(&page)).await.code(), "IR_PAYLOAD_TOO_LARGE");
    assert_eq!(count(server.database(), "SELECT COUNT(*) FROM rbms_user_dan_display").await, 0);
    // What somebody chose changes nothing for others.
    assert_eq!(shown(&server, "rbms-user-free").await, [(SP_NAME, "初段".to_owned())]);
    let mut all = server
        .rbms()
        .displayed_dans(&["rbms-user-free", "rbms-user-owner", "rbms-user-admin"])
        .await
        .unwrap();
    let sizes: BTreeMap<_, _> = all.drain().map(|(id, dans)| (id, dans.len())).collect();
    assert_eq!(
        sizes,
        BTreeMap::from([("rbms-user-free".to_owned(), 1), ("rbms-user-owner".to_owned(), 3)])
    );
    assert!(server.rbms().displayed_dans(&[]).await.unwrap().is_empty());
    server.stop().await;
}

#[tokio::test]
async fn only_players_who_are_signed_in_have_dans_of_their_own() {
    let server = GameServer::start("rbms_dan_guard").await;
    raw_sql(HELD).execute(server.database()).await.unwrap();
    let page = server.sign_in("rbms-user-owner").await;
    // The site that the session is for decides, whatever cookie it comes in.
    let state = &server.server.state;
    let iidx = state.sites.at(Site::Iidx).unwrap();
    let headers = HeaderMap::new();
    let foreign = state.site_sessions.create_for_account(iidx, "rbms-user-owner", &headers);
    let foreign = foreign.await.ok().unwrap().to_str().unwrap().split(';').next().unwrap().to_owned();
    let (_, foreign_token) = foreign.split_once('=').unwrap();
    for read in [true, false] {
        let request = || {
            if read {
                Request::get("/fe/me/dans")
            } else {
                choose(json!({ "system": "stella", "mode": "auto" }))
            }
        };
        for (request, status, code) in [
            (request(), 401, "UNAUTHORIZED"),
            (request().token(OWNER_TOKEN), 401, "UNAUTHORIZED"),
            (request().session("unknown"), 401, "UNAUTHORIZED"),
            (request().session(foreign_token), 401, "UNAUTHORIZED"),
            (request().header("cookie", &foreign), 401, "UNAUTHORIZED"),
            (request().session("hub-other"), 409, "GAME_ACCOUNT_REQUIRED"),
            (request().session("hub-owner"), 200, ""),
            (request().session(&page), 200, ""),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (status, code), "{read}");
            assert_eq!(answer.headers["cache-control"], "private, no-store");
        }
    }
    let from_elsewhere = choose(json!({ "system": "satellite", "mode": "hidden" })).session(&page);
    for origin in ["https://example.test", "null"] {
        let answer = server.send(&from_elsewhere.clone().header("origin", origin)).await;
        assert_eq!((answer.status, answer.code()), (403, "FORBIDDEN"));
    }
    let own = server.send(&Request::get("/fe/me/dans").session(&page)).await.body;
    let acquired: Vec<_> = own["data"]["systems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|system| system["acquired"].as_array().unwrap().len())
        .collect();
    assert_eq!(acquired, [2, 0, 0, 1]);

    // Two of the requests before were counted already.
    for _ in 2..30 {
        assert_eq!(server.send(&choose(json!({})).session(&page)).await.status, 400);
    }
    assert_eq!(server.send(&choose(json!({})).session("hub-owner")).await.code(), "RATE_LIMITED");
    assert_eq!(server.send(&Request::get("/fe/me/dans").session(&page)).await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn judges_stored_runs_again_the_oldest_first() {
    let server = GameServer::start("rbms_dan_again").await;
    let (database, definition) = (server.database(), stella(&[0]));
    let hash = &definition.groups[0].courses[0].course_hash;
    let stages = json!(
        definition.groups[0].courses[0]
            .charts
            .iter()
            .map(|chart| json!({ "gauge": "Class", "random": "Off", "lntype": 0, "md5": chart.md5, "sha256": "" }))
            .collect::<Vec<_>>()
    );
    raw_sql(
        "INSERT INTO rbms_account (id, login_id, name)
         WITH RECURSIVE number AS (SELECT 1 AS n UNION ALL SELECT n + 1 FROM number WHERE n < 501)
         SELECT CONCAT('bulk-', n), CONCAT('bulk-', n), n FROM number",
    )
    .execute(database)
    .await
    .unwrap();
    // Many of them ended at the same time, and both runs of the owner earn the dan.
    query(
        "INSERT INTO rbms_course_score (id, account_id, course_hash, clear, gauge_value, played_at, gauge, course_gauge, stages)
         SELECT CONCAT('cs_', id), id, ?, 5, 12.5, ? + CHAR_LENGTH(id), 6, 'LR2', ? FROM rbms_account WHERE id LIKE 'bulk-%'
         UNION ALL SELECT 'cs_z', 'rbms-user-owner', ?, 5, 12.5, 1, 6, 'LR2', ?
         UNION ALL SELECT 'cs_a', 'rbms-user-owner', ?, 5, 12.5, 2, 6, 'IIDX', ?
         UNION ALL SELECT 'cs_old', 'rbms-user-free', ?, 5, 12.5, 3, NULL, NULL, NULL
         UNION ALL SELECT 'cs_gone', 'nobody', ?, 5, 12.5, 4, 6, 'LR2', ?",
    )
    .bind(hash)
    .bind(PLAYED_AT)
    .bind(&stages)
    .bind(hash)
    .bind(&stages)
    .bind(hash)
    .bind(&stages)
    .bind(hash)
    .bind(hash)
    .bind(&stages)
    .execute(database)
    .await
    .unwrap();
    for (id, extra) in [
        ("rbms-user-free", json!({ "flags": ["ASSIST", "UNKNOWN_BUILD"] })),
        ("rbms-user-admin", json!({ "flags": ["ASSIST"], "ranked_without_assist": false })),
    ] {
        query("INSERT INTO rbms_course_score (id, account_id, course_hash, clear, ranked, gauge_value, played_at, gauge, course_gauge, stages, extra)
               VALUES (CONCAT('cs_', ?), ?, ?, 2, FALSE, 12.5, 9, 6, 'LR2', ?, ?)")
            .bind(id)
            .bind(id)
            .bind(hash)
            .bind(&stages)
            .bind(extra)
            .execute(database)
            .await
            .unwrap();
    }

    let hashes = [hash.clone(), "nothing".to_owned()];
    assert_eq!(award_for_courses(database, &hashes, false).await.unwrap(), AwardTotals::default());
    assert_eq!(
        catalog::store(database, &definition).await.unwrap()[0].new_dan_hashes,
        [hash.as_str()]
    );
    assert_eq!(all_dan_courses(database).await.unwrap(), [hash.as_str()]);
    let expected = AwardTotals {
        scanned: 505,
        eligible: 503,
        eligible_assisted: 1,
        assisted_legacy: 1,
        ..AwardTotals::default()
    };
    assert_eq!(award_for_courses(database, &hashes, true).await.unwrap(), expected);
    assert_eq!(count(database, "SELECT COUNT(*) FROM rbms_user_dan").await, 0);
    let given = AwardTotals {
        awarded: 502,
        awarded_assisted: 1,
        ..expected
    };
    assert_eq!(award_for_courses(database, &hashes, false).await.unwrap(), given);
    assert_eq!(award_for_courses(database, &hashes, false).await.unwrap(), expected);
    let first = "SELECT COUNT(*) FROM rbms_user_dan WHERE account_id = 'rbms-user-owner' AND course_score_id = 'cs_z' AND acquired_at = 1";
    assert_eq!(count(database, first).await, 1);
    server.stop().await;
}

#[tokio::test]
async fn an_administrator_sees_what_the_commands_would_do() {
    let server = TestServer::start("rbms_course_commands").await;
    let url = server.database_url.as_str();
    let mut texts = Vec::new();
    for is_check in [true, false, false] {
        let mut output = Vec::new();
        store_bundled_courses(url, is_check, &mut output).await.unwrap();
        texts.push(String::from_utf8(output).unwrap());
    }
    let line = "genoside-2018-dp: 추가 22, 변경 0, 그대로 0, 내림 0, 단위 코스 22, 새 단위 코스 22";
    assert!(texts[0].contains(&format!("예정 {line}")) && texts[0].contains("바꾸지 않았습니다"));
    assert!(texts[1].contains(&format!("저장 {line}")));
    assert!(texts[2].contains("추가 0, 변경 0, 그대로 22"));
    for is_check in [true, false] {
        let mut output = Vec::new();
        award_dans_again(url, is_check, &mut output).await.unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.starts_with("단위 코스 44, 읽은 판 0"), "{text}");
        assert_eq!(text.contains("바꾸지 않았습니다"), is_check);
    }
    server.stop().await;
}

/// The log of a deployment can be public, so a failure does not tell which database was asked for or by whom.
#[tokio::test]
async fn the_commands_only_tell_the_number_of_a_failure() {
    let mut absent = local_database_url();
    absent.set_path("cargo_test_rbms_course_absent");
    let mut refused = local_database_url();
    refused.set_username("rbms_course_stranger").unwrap();
    for (url, number, secret) in [(absent, "1049", "rbms_course_absent"), (refused, "1045", "rbms_course_stranger")] {
        let courses = store_bundled_courses(url.as_str(), true, Vec::new()).await;
        let dans = award_dans_again(url.as_str(), true, Vec::new()).await;
        for error in [courses.unwrap_err(), dans.unwrap_err()] {
            let shown = format!("{error:?}");
            assert!(shown.contains(number) && !shown.contains(secret), "{shown}");
        }
    }
}

/// The original reads these. The game does not write them, so the difference stays as long as it is written down.
#[tokio::test]
async fn refuses_what_only_javascript_reads() {
    let server = GameServer::start("rbms_course_spelling").await;
    let body = play("owner", "a-course", 0).to_string();
    for added in [r#""clear":"Hard""#, r#""extra":{"a":1e400}"#, r#""rule":"\ud800""#] {
        let request = Request::post("/courses").token(OWNER_TOKEN);
        let answer = server.send(&request.text(&body.replacen('{', &format!("{{{added},"), 1))).await;
        assert_eq!(answer.status, 400, "{added}");
    }
    for limit in ["0x10", "0b11", "0o7"] {
        let path = format!("/courses/a-course/ranking?limit={limit}");
        assert_eq!(server.send(&Request::get(&path)).await.status, 400, "{limit}");
    }
    assert_eq!(server.send(&Request::get("/courses/%FF")).await.status, 404);
    server.stop().await;
}
