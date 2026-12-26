use serde_json::{Value, json};
use sqlx::{query, raw_sql};

use super::*;
use crate::{
    golden,
    javascript::json,
    rbms::{
        browse::testing::{impatient, seed_crowd},
        table::TableEntry,
        testing::GameServer,
    },
};

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn small<T: TryFrom<i64, Error: std::fmt::Debug>>(value: &Value) -> T {
    T::try_from(value.as_i64().unwrap()).unwrap()
}

/// Lists the charts of the tables of a golden case, and when the newest one was copied.
fn read_tables(tables: &Value) -> (Vec<Table>, i64) {
    let tables = tables.as_array().unwrap();
    let fetched_at = tables.iter().map(|table| table["fetchedAt"].as_i64().unwrap()).max();
    let tables = tables.iter().map(|table| {
        let entries = table["charts"].as_array().unwrap().iter().map(|chart| TableEntry {
            md5: text(&chart[0]),
            level: text(&chart[1]),
            title: text(&chart[2]),
            artist: "작곡가".to_owned(),
            ..TableEntry::default()
        });
        Table::for_tests(&text(&table["id"]), &text(&table["symbol"]), entries.collect())
    });
    (tables.collect(), fetched_at.unwrap_or_default())
}

fn read_best(best: &Value) -> (String, Best) {
    let read = Best {
        md5: text(&best[1]),
        clear: small(&best[2]),
        assist_grade: small(&best[3]),
        ex_score: small(&best[4]),
        total_notes: small(&best[5]),
        minbp: small(&best[6]),
        scratch_auto: best[7].as_bool().unwrap(),
        updated_at: small(&best[8]),
    };
    (text(&best[0]), read)
}

#[test]
fn rates_players_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/player-rating.json")) {
        let (tables, fetched_at) = read_tables(&input["tables"]);
        let charts = index(&tables);
        let bests: Vec<_> = input["bests"].as_array().unwrap().iter().map(read_best).collect();
        for (position, account) in ["a", "b"].into_iter().enumerate() {
            let own = bests.iter().filter(|(owner, _)| owner == account);
            let own: Vec<Best> = own.map(|(_, best)| best.clone()).collect();
            let rated = || Rated::new(&charts, &own, fetched_at);
            let rating = json!(PlayerRating::from(rated()));
            assert_eq!(json::to_string(&rating), json::to_string(&output["ratings"][position]));
            let folders = json!(rated().into_folders());
            assert_eq!(folders, output["folders"][position]);
        }
        let points = points_of_all(&charts, bests);
        assert_eq!(points.len(), output["points"].as_object().unwrap().len());
        for (account, points) in points {
            let expected = &output["points"][&account];
            assert_eq!(
                (Some(points.total), Some(points.normal)),
                (expected["total"].as_f64(), expected["normal"].as_f64())
            );
        }
    }
}

#[test]
fn rates_plays_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/play-rating.json")) {
        let best = Best {
            md5: String::new(),
            clear: small(&input["clear"]),
            assist_grade: small(&input["assistGrade"]),
            ex_score: small(&input["exScore"]),
            total_notes: small(&input["totalNotes"]),
            minbp: 0,
            scratch_auto: input["scratchAuto"].as_bool().unwrap(),
            updated_at: 0,
        };
        let points = json!(best.points(input["value"].as_f64().unwrap()));
        assert_eq!(json::to_string(&points), json::to_string(&output), "{input}");
    }
}

#[tokio::test]
async fn forgets_points_that_are_still_being_calculated() {
    let ratings = Ratings::default();
    let of = |total: f64| HashMap::from([("a".to_owned(), RankPoints { total, normal: total })]);
    let (finish, finished) = tokio::sync::oneshot::channel::<()>();
    let (begin, begun) = tokio::sync::oneshot::channel::<()>();
    let slow = ratings.everybody(async {
        begin.send(()).unwrap();
        finished.await.unwrap();
        Ok(of(1.0))
    });
    let meanwhile = async {
        begun.await.unwrap();
        ratings.forget();
        assert_eq!(ratings.everybody(async { Ok(of(2.0)) }).await.unwrap(), of(2.0));
        finish.send(()).unwrap();
    };
    // Whoever asks after the old points were forgotten must not wait for them either.
    let both = async { tokio::join!(slow, meanwhile) };
    let (slow, ()) = tokio::time::timeout(Duration::from_secs(5), both).await.unwrap();
    assert_eq!(slow.unwrap(), of(1.0));
    // Whether the new points are still kept is up to the cache, but the old ones are never given again.
    assert_ne!(ratings.everybody(async { Ok(of(2.0)) }).await.unwrap(), of(1.0));
    let known = async || ratings.everybody(async { panic!("the points are known") }).await;

    // New points are kept after every time that the old ones were forgotten.
    for total in [5.0, 6.0, 7.0] {
        ratings.forget();
        assert_eq!(ratings.everybody(async { Ok(of(total)) }).await.unwrap(), of(total));
        assert_eq!(known().await.unwrap(), of(total));
    }
}

/// Stores a play of a chart of the bundled table with 900 notes, and makes it the best one if there is a lamp for that.
async fn play(server: &GameServer, account: &str, level: &str, play: (i32, bool, i32), best: Option<(i8, i8)>) {
    let (ex_score, scratch_auto, number) = play;
    let table = server.rbms().bundled_table().unwrap();
    let md5 = &table.entries.iter().find(|entry| entry.level == level).unwrap().md5;
    let (sha256, id) = (md5.repeat(2), format!("sc_{account}_{number}"));
    let chart = query!("INSERT IGNORE INTO rbms_chart (sha256, md5, notes) VALUES (?, ?, 900)", sha256, md5);
    chart.execute(server.database()).await.unwrap();
    query!(
        "INSERT INTO rbms_score (id, account_id, chart_sha256, ex_score, notes, scratch_auto, played_at) VALUES (?, ?, ?, ?, 900, ?, ?)",
        id,
        account,
        sha256,
        ex_score,
        scratch_auto,
        number
    )
    .execute(server.database())
    .await
    .unwrap();
    if let Some((clear, grade)) = best {
        query!(
            "REPLACE INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, assist_grade, ex_score, minbp, scratch_auto)
             VALUES (?, ?, ?, ?, ?, ?, 10, ?)",
            sha256,
            account,
            id,
            clear,
            grade,
            ex_score,
            scratch_auto
        )
        .execute(server.database())
        .await
        .unwrap();
    }
}

const AA: i32 = 1400;
const AAA: i32 = 1600;
const HARD: Option<(i8, i8)> = Some((6, 0));
const EASY: Option<(i8, i8)> = Some((4, 0));

#[tokio::test]
async fn rates_what_is_stored() {
    let server = GameServer::start("rbms_rating").await;
    let rbms = server.rbms();
    let total = async |account: &str| rbms.rank_points_of(&[account]).await.unwrap().get(account).copied();
    let points = |total: f64, normal: f64| Some(RankPoints { total, normal });
    assert_eq!(total("rbms-user-owner").await, None);
    assert!(rbms.rank_points().await.unwrap().is_empty());
    assert!(rbms.rating_folders("rbms-user-owner").await.unwrap().is_empty());

    play(&server, "rbms-user-owner", "12", (AAA, false, 1), HARD).await;
    play(&server, "rbms-user-owner", "13", (AA, false, 2), EASY).await;
    play(&server, "rbms-user-admin", "12", (AA, true, 3), Some((3, 1))).await;
    play(&server, "rbms-user-free", "12", (AA, false, 4), Some((1, 0))).await;
    // The points of everybody stay for a minute, unless somebody who knows better says otherwise.
    assert!(rbms.rank_points().await.unwrap().is_empty());
    rbms.forget_rank_points();
    let everybody = rbms.rank_points().await.unwrap();
    for (account, expected) in [
        ("rbms-user-owner", points(28.0, 28.0)),
        ("rbms-user-admin", points(11.0, 0.0)),
        ("rbms-user-free", points(0.0, 0.0)),
    ] {
        assert_eq!(total(account).await, expected, "{account}");
        assert_eq!(everybody.get(account).copied(), expected, "{account}");
    }
    assert_eq!(rbms.rank_points_of(&["rbms-user-owner", "nobody"]).await.unwrap().len(), 1);
    assert!(rbms.rank_points_of(&[]).await.unwrap().is_empty());

    let folders = rbms.rating_folders("rbms-user-owner").await.unwrap();
    let names: Vec<_> = folders.iter().map(|folder| (folder.id, folder.name.as_str())).collect();
    assert_eq!(names, [("rating_counted", "RATING 28.00"), ("rating_candidates", "RATING UP")]);
    let notes: Vec<_> = folders[0].items.iter().map(|item| item.note.as_str()).collect();
    assert_eq!(notes, ["15.00", "13.00"]);
    let answer = server
        .send(&crate::rbms::testing::Request::get("/auth/me").session("hub-owner"))
        .await;
    assert_eq!(
        (&answer.body["rank_points"], &answer.body["extra"]["normal_rank_points"]),
        (&json!(28), &json!(28))
    );
    server.stop().await;
}

#[tokio::test]
async fn takes_the_lamp_and_the_points_from_different_plays() {
    let server = GameServer::start("rbms_rating_mixed").await;
    let account = "rbms-user-free";
    let total = async || server.rbms().rank_points_of(&[account]).await.unwrap()[account].total;
    play(&server, account, "12", (AA, false, 1), HARD).await;
    assert_eq!(total().await.to_bits(), 13.0_f64.to_bits());
    play(&server, account, "12", (AAA, false, 2), None).await;
    assert_eq!(total().await.to_bits(), 15.0_f64.to_bits());
    let stamp = async || server.rbms().rating_folders(account).await.unwrap()[0].updated_at;
    let before = stamp().await;
    // A play that does not count changes nothing.
    raw_sql("UPDATE rbms_score SET ranked = FALSE WHERE id = 'sc_rbms-user-free_2'")
        .execute(server.database())
        .await
        .unwrap();
    assert_eq!(total().await.to_bits(), 13.0_f64.to_bits());
    play(&server, account, "12", (AA, false, 3), Some((7, 0))).await;
    assert_eq!(total().await.to_bits(), 14.0_f64.to_bits());
    raw_sql("UPDATE rbms_chart_best SET updated_at = updated_at + INTERVAL 1 MINUTE")
        .execute(server.database())
        .await
        .unwrap();
    assert!(stamp().await > before);
    server.stop().await;
}

#[tokio::test]
async fn has_more_time_for_everybody() {
    let server = GameServer::start("rbms_rating_patience").await;
    seed_crowd(server.database()).await;
    let database = impatient(&server).await;
    let ids: Vec<_> = (0..20).map(|number| format!("crowd{number}")).collect();
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    assert!(read_bests(&database, Some(&ids)).await.is_err());
    assert_eq!(read_bests(&database, None).await.unwrap().len(), 20_000);
    database.close().await;
    server.stop().await;
}
