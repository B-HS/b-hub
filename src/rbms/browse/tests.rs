use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::raw_sql;

use super::{
    chart::TableListing,
    leaderboard::LeaderboardQuery,
    play_days::{Runs, Window, best_streak, current_streak, total_millis, total_plays},
    testing::{DAY, MINUTE, noon, now, seed},
};
use crate::{
    golden,
    rbms::{
        Rbms,
        table::{Table, TableEntry},
        testing::{GameServer, read},
    },
    time::Timestamp,
};

fn written(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn counts_days_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/play-days.json")) {
        let runs = input["runs"].as_array().unwrap().iter().map(|run| run.as_i64().unwrap());
        let runs = Runs {
            ends: runs.collect(),
            previous_end: input["previous"].as_i64(),
        };
        let days = usize::try_from(input["days"].as_u64().unwrap()).unwrap();
        let window = Window::until(Timestamp::from_millis(input["now"].as_i64().unwrap()).unwrap(), days);
        let (from, to) = window.range();
        let days = window.summarize(&runs);
        let played: Vec<_> = days.iter().filter(|day| day.plays > 0).collect();
        let week = written(window.this_week(&days));
        let week: Vec<_> = week.as_array().unwrap().iter().map(|day| &day["date"]).collect();
        let result = json!({
            "window": { "from": from, "to": to },
            "length": days.len(),
            "first": days[0],
            "played": played,
            "last": days.last(),
            "total_plays": total_plays(&days),
            "total_ms": total_millis(&days),
            "streak": current_streak(&days),
            "best_streak": best_streak(&days),
            "week": week,
        });
        assert_eq!(result, output, "{input}");
    }
}

#[test]
fn finds_the_levels_of_a_chart() {
    let entry = |md5: &str, level: &str| TableEntry {
        md5: md5.to_owned(),
        level: level.to_owned(),
        ..TableEntry::default()
    };
    let mut table = Table::for_tests("some", "s", vec![entry("a", "2"), entry("b", "1"), entry("a", "★3")]);
    "표".clone_into(&mut table.name);
    // Nothing is listed at the first level, so the page does not show it.
    table.levels = ["0", "1", "2", "★3"].map(str::to_owned).to_vec();
    let listing = |level: &str, level_index| TableListing {
        table_id: "some".to_owned(),
        name: "표".to_owned(),
        symbol: "s".to_owned(),
        level: level.to_owned(),
        level_index,
    };
    assert_eq!(TableListing::find(&table, "a"), [listing("2", 1), listing("★3", 2)]);
    assert_eq!(TableListing::find(&table, "c"), []);
}

/// What the original tests about runs with and without an automatic turntable. Dave has the same result with both.
const SCRATCH_AUTO: &str = "
    INSERT INTO rbms_account (id, login_id, name) VALUES ('alice', 'alice', ''), ('bob', 'bob', ''), ('carol', 'carol', ''), ('dave', 'dave', '');
    INSERT INTO rbms_score (id, account_id, chart_sha256, clear, ex_score, minbp, scratch_auto, played_at) VALUES
        ('1', 'alice', REPEAT('e', 64), 6, 1000, 20, 0, 1), ('2', 'alice', REPEAT('e', 64), 7, 1500, 5, 1, 2),
        ('3', 'bob', REPEAT('e', 64), 6, 1200, 10, 0, 3), ('4', 'carol', REPEAT('e', 64), 5, 900, 30, 1, 4),
        ('5', 'dave', REPEAT('e', 64), 4, 800, 40, 0, 5), ('6', 'dave', REPEAT('e', 64), 4, 800, 40, 1, 6),
        ('7', 'alice', REPEAT('e', 64), 6, 1100, 9, 1, 7);
    INSERT INTO rbms_chart_best (account_id, score_id, chart_sha256, clear, ex_score, minbp, scratch_auto)
        SELECT account_id, id, chart_sha256, clear, ex_score, minbp, scratch_auto FROM rbms_score WHERE id IN ('1', '2', '3', '4', '5', '6');
";

async fn list(rbms: &Rbms, query: &str) -> Vec<Value> {
    let query: LeaderboardQuery = serde_json::from_str(query).unwrap();
    let list = read(rbms.list_players(&query).await.unwrap()).await;
    list.body["data"].as_array().unwrap().clone()
}

#[tokio::test]
async fn counts_the_better_one_of_two_results() {
    let server = GameServer::start("rbms_browse_scratch").await;
    let rbms = server.rbms();
    raw_sql(SCRATCH_AUTO).execute(server.database()).await.unwrap();
    for (query, expected) in [
        (
            "{}",
            [("alice", [1, 1, 1]), ("bob", [1, 1, 1]), ("carol", [0, 0, 0]), ("dave", [1, 1, 1])],
        ),
        (
            r#"{ "include_scratch_auto": "true" }"#,
            [("alice", [1, 1, 3]), ("bob", [1, 1, 1]), ("carol", [1, 1, 1]), ("dave", [1, 1, 2])],
        ),
    ] {
        let players = list(rbms, query).await;
        for (id, counts) in expected {
            let player = players.iter().find(|player| player["id"] == id).unwrap();
            assert_eq!(
                [&player["cleared_charts"], &player["played_charts"], &player["total_plays"]],
                counts.map(Value::from).each_ref(),
                "{id} {query}"
            );
        }
    }
    let stats = async |id| written(rbms.player_stats(id).await.unwrap());
    let expected = json!({ "total_plays": 3, "cleared": 1, "lamps": [{ "clear": "ExHard", "assist_grade": 0, "count": 1 }], "scratch_auto_charts": 1 });
    assert_eq!(stats("alice").await, expected);
    let expected =
        json!({ "total_plays": 2, "cleared": 1, "lamps": [{ "clear": "Easy", "assist_grade": 0, "count": 1 }], "scratch_auto_charts": 0 });
    assert_eq!(stats("dave").await, expected);
    let expected = json!({ "total_plays": 0, "cleared": 0, "lamps": [], "scratch_auto_charts": 0 });
    assert_eq!(stats("nobody").await, expected);
    server.stop().await;
}

#[tokio::test]
async fn adds_up_the_same_lamps() {
    let server = GameServer::start("rbms_browse_lamps").await;
    // Two of the charts have the same lamp, one of them with an automatic turntable.
    raw_sql(
        "INSERT INTO rbms_chart_best (account_id, score_id, chart_sha256, clear, assist_grade, scratch_auto) VALUES
             ('rbms-user-free', '', '1', 3, 3, 1), ('rbms-user-free', '', '2', 3, 3, 0), ('rbms-user-free', '', '3', 3, 0, 1),
             ('rbms-user-free', '', '4', 0, 0, 0), ('rbms-user-free', '', '5', 1, 0, 0), ('rbms-user-free', '', '6', 2, 0, 0)",
    )
    .execute(server.database())
    .await
    .unwrap();
    let stats = written(server.rbms().player_stats("rbms-user-free").await.unwrap());
    assert_eq!((&stats["cleared"], &stats["scratch_auto_charts"]), (&json!(4), &json!(2)));
    let lamps: HashMap<_, _> = stats["lamps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|lamp| {
            (
                (lamp["clear"].as_str().unwrap(), lamp["assist_grade"].as_i64().unwrap()),
                lamp["count"].as_i64().unwrap(),
            )
        })
        .collect();
    let expected = [
        (("LightAssistEasy", 3), 2),
        (("LightAssistEasy", 0), 1),
        (("NoPlay", 0), 1),
        (("Failed", 0), 1),
        (("AssistEasy", 0), 1),
    ];
    assert_eq!(lamps, expected.into());
    server.stop().await;
}

#[tokio::test]
async fn lists_players_in_every_order() {
    let server = GameServer::start("rbms_browse_leaderboard").await;
    let rbms = server.rbms();
    seed(server.database()).await;
    let table = rbms.bundled_table().unwrap();
    let rated = |level: &str| table.entries.iter().find(|entry| entry.level == level).unwrap().md5.clone();
    // Only these two charts are in a table.
    for (chart, md5) in [("7", rated("20")), ("8", rated("3"))] {
        let update = sqlx::query!("UPDATE rbms_chart SET md5 = ? WHERE sha256 = REPEAT(?, 64)", md5, chart);
        update.execute(server.database()).await.unwrap();
    }
    let ids = async |query: &str| -> Vec<String> {
        let players = list(rbms, query).await;
        players.iter().map(|player| player["id"].as_str().unwrap().to_owned()).collect()
    };
    let by_clears = ["me", "r1", "r2", "o1", "admin", "Kuro_neko", "none", "owner"];
    assert_eq!(ids(r#"{ "include_scratch_auto": "true" }"#).await, by_clears);
    assert_eq!(ids(r#"{ "include_scratch_auto": "true", "sort": "rank_points" }"#).await, by_clears);
    assert_eq!(
        ids(r#"{ "include_scratch_auto": "true", "sort": "total_plays" }"#).await,
        ["me", "r1", "r2", "owner", "o1", "admin", "Kuro_neko", "none"]
    );
    assert_eq!(ids(r#"{ "sort": "played" }"#).await, by_clears);
    let by_rating = list(rbms, r#"{ "sort": "rating" }"#).await;
    let order: Vec<_> = by_rating.iter().map(|player| player["id"].as_str().unwrap()).collect();
    assert_eq!(order, ["r2", "r1", "me", "o1", "admin", "Kuro_neko", "none", "owner"]);
    assert!(by_rating[0]["rating"].as_f64().unwrap() > by_rating[1]["rating"].as_f64().unwrap());
    assert_eq!(by_rating[2]["rating"], 0);
    assert_eq!(ids(r#"{ "sort": "rating", "limit": "2", "page": "2" }"#).await, ["me", "o1"]);
    assert_eq!(ids(r#"{ "page": "9007199254740991", "limit": "100" }"#).await, [""; 0]);

    // Everybody stays for a minute, however many scores are stored.
    let place = async |id| written(rbms.place_of(id).await.unwrap());
    let at = |position: Option<i32>, total_players: i32| json!({ "position": position, "total_players": total_players });
    for (id, position) in [("me", Some(1)), ("r1", Some(2)), ("r2", Some(2)), ("o1", Some(4)), ("none", None)] {
        assert_eq!(place(id).await, at(position, 4), "{id}");
    }
    raw_sql("DELETE FROM rbms_chart_best WHERE account_id = 'me'")
        .execute(server.database())
        .await
        .unwrap();
    assert_eq!(ids(r#"{ "sort": "played" }"#).await[0], "me");
    assert_eq!(place("me").await, at(Some(1), 4));
    rbms.forget_rank_points();
    assert_eq!(
        ids(r#"{ "sort": "rating" }"#).await,
        ["r2", "r1", "me", "o1", "admin", "Kuro_neko", "none", "owner"]
    );
    assert_eq!(place("me").await, at(Some(1), 4));
    rbms.leaderboard.expire().await;
    assert_eq!(ids(r#"{ "sort": "played" }"#).await[0], "r1");
    assert_eq!(place("me").await, at(None, 3));
    assert_eq!(place("r2").await, at(Some(1), 3));
    server.stop().await;
}

#[tokio::test]
async fn begins_a_day_at_midnight_in_korea() {
    let server = GameServer::start("rbms_browse_days").await;
    let midnight = noon(0, 0) - DAY / 2;
    let first_day = midnight - 29 * DAY;
    for (number, end) in (0..).zip([
        first_day - 3 * MINUTE,
        first_day + 4 * MINUTE,
        midnight - 1,
        midnight,
        midnight + DAY - 1,
        midnight + DAY,
    ]) {
        sqlx::query!(
            "INSERT INTO rbms_score (id, account_id, chart_sha256, ranked, played_at) VALUES (?, 'rbms-user-free', '', ?, ?)",
            number,
            number % 2 == 0,
            end
        )
        .execute(server.database())
        .await
        .unwrap();
    }
    let days = async |now| {
        let days = server
            .rbms()
            .player_play_days("rbms-user-free", Timestamp::from_millis(now).unwrap())
            .await;
        written(days.unwrap())
    };
    for now in [midnight, now().millis(), midnight + DAY - 1] {
        let days = days(now).await;
        assert_eq!(days["days"].as_array().unwrap().len(), 30);
        assert_eq!(days["days"][0], json!({ "date": "2026-10-07", "plays": 1, "play_ms": 7 * MINUTE }));
        assert_eq!(days["days"][28], json!({ "date": "2026-11-04", "plays": 1, "play_ms": 2 * MINUTE }));
        assert_eq!(
            days["days"][29],
            json!({ "date": "2026-11-05", "plays": 2, "play_ms": 1 + 2 * MINUTE })
        );
        assert_eq!((&days["total_plays"], &days["total_ms"]), (&json!(4), &json!(11 * MINUTE + 1)));
    }
    assert_eq!(
        days(midnight - 1).await["days"][29],
        json!({ "date": "2026-11-04", "plays": 1, "play_ms": 2 * MINUTE })
    );
    assert_eq!(
        days(midnight + DAY).await["days"][29],
        json!({ "date": "2026-11-06", "plays": 1, "play_ms": 1 })
    );
    server.stop().await;
}
