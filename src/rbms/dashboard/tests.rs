use serde::Serialize;
use serde_json::{Value, json};
use sqlx::raw_sql;

use super::*;
use crate::{
    golden,
    rbms::{
        browse::testing::{DAY, MINUTE, noon, now, seed},
        table::TableRecord,
        testing::GameServer,
    },
};

fn written(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn counts_grades_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/dashboard-grades.json")) {
        let number = |value: &Value| i32::try_from(value.as_i64().unwrap()).unwrap();
        let results = input.as_array().unwrap().iter().map(|same| SameResults {
            ex_score: number(&same["exScore"]),
            notes: number(&same["notes"]),
            results: same["count"].as_i64().unwrap(),
        });
        assert_eq!(written(count_grades(&results.collect::<Vec<_>>())), output, "{input}");
    }
}

#[test]
fn counts_lamps_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/dashboard-table.json")) {
        let levels = input["levels"].as_array().unwrap();
        let entries = levels.iter().flat_map(|level| level["entries"].as_array().unwrap());
        let entries = entries.map(|entry| serde_json::from_value(entry.clone()).unwrap());
        let mut table = Table::for_tests("table", "st", entries.collect());
        "표".clone_into(&mut table.name);
        table.levels = levels.iter().map(|level| level["level"].as_str().unwrap().to_owned()).collect();
        let records = input["records"].as_object().unwrap().iter().map(|(md5, record)| {
            let clear: Lamp = record["clear"].as_str().unwrap().parse().unwrap();
            let record = TableRecord {
                clear: crate::rbms::rating::lamp_name(clear.id()),
                assist_grade: i8::try_from(record["assist_grade"].as_i64().unwrap()).unwrap(),
                ex_score: 0,
                minbp: 0,
                max_combo: 0,
                total_notes: 0,
                played_at: 0,
                scratch_auto: false,
            };
            (md5.clone(), record)
        });
        let records = TableRecords {
            table_id: "table".to_owned(),
            records: records.collect(),
        };
        assert_eq!(written(TableProgress::of(&table, &records)), output);
    }
}

#[tokio::test]
async fn sums_up_what_somebody_has_played() {
    let server = GameServer::start("rbms_dashboard_overview").await;
    let rbms = server.rbms();
    seed(server.database()).await;
    let overview = async |id, now| written(rbms.overview(id, now).await.unwrap());
    // A result on a chart without notes has no grade.
    let grades = [
        ("F", 0),
        ("E", 1),
        ("D", 0),
        ("C", 1),
        ("B", 0),
        ("A", 1),
        ("AA", 0),
        ("AAA", 1),
        ("MAX", 0),
    ];
    let grades = grades.map(|(grade, count)| json!({ "grade": grade, "count": count }));
    let expected = json!({
        "tiles": {
            "total_plays": 7,
            // Only the better one of two results on a chart counts.
            "played_charts": 5,
            "cleared_charts": 4,
            "hard_or_better": 2,
            "full_combo_or_better": 1,
            "play_ms_30d": (2 + 4 + 2 + 5 + 2 + 3 + 2) * MINUTE,
            "active_days_30d": 4,
            "streak_days": 4,
            "best_streak_days": 4,
            "this_week_plays": 7,
            "last_played_at": noon(0, 0),
        },
        "grades": grades,
        "rank": { "position": 1, "total_players": 4 },
    });
    assert_eq!(overview("me", now()).await, expected);

    let later = overview("me", Timestamp::from_millis(now().millis() + 10 * DAY).unwrap()).await;
    assert_eq!(
        (&later["tiles"]["streak_days"], &later["tiles"]["this_week_plays"]),
        (&json!(0), &json!(0))
    );
    assert_eq!(
        (&later["tiles"]["total_plays"], &later["tiles"]["best_streak_days"]),
        (&json!(7), &json!(4))
    );

    let nothing = overview("none", now()).await;
    assert_eq!(nothing["rank"], json!({ "position": null, "total_players": 4 }));
    assert_eq!(nothing["tiles"]["last_played_at"], Value::Null);
    let tiles = nothing["tiles"].as_object().unwrap().values();
    assert!(tiles.filter(|tile| !tile.is_null()).all(|tile| *tile == 0));
    assert!(nothing["grades"].as_array().unwrap().iter().all(|grade| grade["count"] == 0));

    let calendar = written(rbms.calendar("me", now(), 182).await.unwrap());
    assert_eq!(calendar["days"].as_array().unwrap().len(), 182);
    assert_eq!(
        calendar["days"][181],
        json!({ "date": "2026-11-05", "plays": 1, "play_ms": 2 * MINUTE })
    );
    for (name, count) in [("total_plays", 7), ("active_days", 4), ("streak_days", 4), ("best_streak_days", 4)] {
        assert_eq!(calendar[name], count, "{name}");
    }
    let calendar = written(rbms.calendar("me", now(), 2).await.unwrap());
    assert_eq!((&calendar["total_plays"], &calendar["best_streak_days"]), (&json!(3), &json!(2)));
    server.stop().await;
}

#[tokio::test]
async fn shows_courses_and_replays_of_their_player_only() {
    let server = GameServer::start("rbms_dashboard_courses").await;
    let rbms = server.rbms();
    seed(server.database()).await;
    let courses = written(rbms.course_progress("me").await.unwrap());
    // The second course was cleared with an automatic turntable.
    let group = json!({ "id": "group", "group": "묶음", "total": 2, "played": 2, "cleared": 2 });
    assert_eq!(courses["groups"], json!([group]));
    let recent = |course_hash: &str, name: &str, clear: &str, ex_score: i32, played_at: i64| json!({ "course_hash": course_hash, "name": name, "clear": clear, "ex_score": ex_score, "played_at": played_at });
    let expected = [
        recent("first", "첫 코스", "Normal", 2500, 5),
        recent("second", "둘째 코스", "Failed", 1000, 4),
        recent("first", "첫 코스", "Hard", 3000, 3),
        recent("first", "첫 코스", "NoPlay", 0, 2),
        recent("gone", "", "Easy", 1, 1),
    ];
    assert_eq!(courses["recent"], json!(expected));
    let courses = written(rbms.course_progress("none").await.unwrap());
    let group = json!({ "id": "group", "group": "묶음", "total": 2, "played": 0, "cleared": 0 });
    assert_eq!(courses, json!({ "groups": [group], "recent": [] }));

    let replays = written(rbms.recent_replays("me", 10).await.unwrap());
    let replay = |id: &str, created_at: i64, chart: &str, title: &str, level: Value| {
        let (md5, sha256) = (chart.repeat(32), chart.repeat(64));
        json!({
            "id": id, "created_at": created_at, "chart": { "md5": md5, "sha256": sha256, "title": title, "level": level },
            "clear": null, "ex_score": null,
        })
    };
    let mut scored = replay("rp1", 1_767_225_600_000, "a", "곡 a", json!(12));
    scored["clear"] = "Hard".into();
    scored["ex_score"] = 1800.into();
    let mut unknown = replay("rp4", 1_735_689_600_000, "4", "", Value::Null);
    unknown["chart"]["md5"] = "".into();
    let expected = json!([replay("rp2", 1_767_312_000_000, "b", "곡 b", Value::Null), scored, unknown]);
    assert_eq!(replays["replays"], expected);
    let replays = written(rbms.recent_replays("me", 1).await.unwrap());
    assert_eq!(replays["replays"].as_array().unwrap().len(), 1);
    server.stop().await;
}

#[tokio::test]
async fn compares_somebody_with_their_rivals() {
    let server = GameServer::start("rbms_dashboard_rivals").await;
    let rbms = server.rbms();
    seed(server.database()).await;
    let board = written(rbms.rival_board("me", 3, now()).await.unwrap());
    let name = |id: &str| json!({ "login_id": id, "name": format!("Name {id}") });
    assert_eq!(board["rivals"], json!([name("r1"), name("r2")]));
    let versus = |id: &str, common: i32, wins: i32, losses: i32, draws: i32| json!({ "login_id": id, "common": common, "wins": wins, "losses": losses, "draws": draws });
    // Both sides are compared by the better one of their two results.
    assert_eq!(board["versus"], json!([versus("r1", 3, 2, 0, 1), versus("r2", 1, 1, 0, 0)]));
    let ids = |board: &Value| -> Vec<String> {
        let runs = board["recent"].as_array().unwrap();
        runs.iter().map(|run| run["score_id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(ids(&board), ["r2v", "r2z", "r2y"]);
    let expected = json!({
        "score_id": "r2v", "player": { "id": "r2" }, "player_name": "Name r2", "clear": "Failed", "assist_grade": 0, "ex_score": 100,
        "minbp": 0, "max_combo": 0, "played_at": noon(0, 3), "scratch_auto": false,
        "chart": { "md5": "5".repeat(32), "sha256": "5".repeat(64), "title": "곡 5", "artist": "", "level": null },
    });
    assert_eq!(board["recent"][0], expected);
    // Neither runs that do not count nor those of anybody else are there.
    let all = written(rbms.rival_board("me", 20, now()).await.unwrap());
    assert_eq!(ids(&all), ["r2v", "r2z", "r2y", "r2d", "r1x", "r1c", "r1b", "r1a"]);

    let alone = written(rbms.rival_board("o1", 10, now()).await.unwrap());
    assert_eq!(alone, json!({ "rivals": [], "recent": [], "versus": [], "overtakes": [] }));
    raw_sql("INSERT INTO rbms_rival (account_id, rival_account_id) VALUES ('none', 'o1')")
        .execute(server.database())
        .await
        .unwrap();
    let apart = written(rbms.rival_board("none", 10, now()).await.unwrap());
    assert_eq!(apart["versus"], json!([versus("o1", 0, 0, 0, 0)]));
    server.stop().await;
}
