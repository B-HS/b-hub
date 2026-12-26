//! What the features have in common, compared with the original.

use std::{sync::mpsc::channel, time::Duration};

use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;

use super::{
    table_progress::LevelSummary,
    weakness_profile::{fingerprint_of, profile_digest, window_start},
};
use crate::{
    domain::Domain,
    golden,
    heavy::{self, Lane},
    javascript::json,
    rbms::{
        analysis::{to_json, weakness_profile::WeaknessProfile},
        error::Code,
        rating::lamp_name,
        score::play::Lamp,
        table::{Table, TableEntry, TableRecord, TableRecords},
        testing::{GameServer, Request},
        trace::PlaysFingerprint,
    },
    time::Timestamp,
};

const OWNER: &str = "rbms-user-owner";
const FREE: &str = "rbms-user-free";
const ADMIN: &str = "rbms-user-admin";
const PROFILES: &str = include_str!("../../../tools/compare/golden/rbms/analysis-weakness-profile.json");
const SUMMARIES: &str = include_str!("../../../tools/compare/golden/rbms/analysis-trace-summary.json");
const DAY_MS: i64 = 86_400_000;

async fn run(server: &GameServer, sql: &str) {
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(server.database()).await.unwrap();
}

#[test]
fn finds_the_next_level_like_the_original() {
    #[derive(Deserialize)]
    struct Input {
        levels: Vec<String>,
        entries: Vec<TableEntry>,
        lamps: std::collections::BTreeMap<String, Lamp>,
    }

    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-table-progress.json")) {
        let Input { levels, entries, lamps } = serde_json::from_value(input.clone()).unwrap();
        let mut table = Table::for_tests("table", "★", entries);
        table.levels = levels;
        let records = lamps.into_iter().map(|(md5, lamp)| {
            let record = TableRecord {
                clear: lamp_name(lamp.id()),
                assist_grade: 0,
                ex_score: 0,
                minbp: 0,
                max_combo: 0,
                total_notes: 0,
                played_at: 0,
                scratch_auto: false,
            };
            (md5, record)
        });
        let records = TableRecords {
            table_id: table.id.clone(),
            records: records.collect(),
        };
        let summary = LevelSummary::of(&table, &records);
        assert_eq!(serde_json::to_string(&summary.levels).unwrap(), output["levels"], "{input}");
        assert_eq!(json!(summary.frontier), output["frontier"], "{input}");
    }
}

#[test]
fn names_the_input_of_a_profile_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-profile-fingerprint.json")) {
        let plays = &input["plays"];
        let plays = PlaysFingerprint {
            analyses: plays["analyses"].as_i64().unwrap(),
            latest_computed_at: plays["latestComputedAt"].as_i64(),
            latest_played_at: plays["latestPlayedAt"].as_i64(),
            training_charts: plays["trainingCharts"].as_i64().unwrap(),
        };
        let since = window_start(Timestamp::from_millis(input["now"].as_i64().unwrap()).unwrap());
        assert_eq!(json!(since.millis()), output["since"], "{input}");
        assert_eq!(fingerprint_of(&plays, since), output["fingerprint"], "{input}");
    }
}

#[test]
fn tells_the_ai_the_same_of_a_profile() {
    let profiles: Vec<_> = golden::cases(PROFILES)
        .into_iter()
        .map(|(_, output)| output["profile"].clone())
        .collect();
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-profile-digest.json")) {
        let mut profile = profiles[usize::try_from(input["profile"].as_u64().unwrap()).unwrap()].clone();
        for (name, part) in input["changes"].as_object().unwrap() {
            profile[name] = part.clone();
        }
        // This is also how a stored profile is read.
        let read: WeaknessProfile = serde_json::from_value(profile.clone()).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&to_json(&read).unwrap()).unwrap(), profile);
        assert_eq!(json::to_string(&profile_digest(&read).unwrap()), output, "{input}");
    }
}

/// The plays and the profile of a case of the original, for which the plays are stored as those of an account.
async fn store_case(server: &GameServer, account_id: &str, case: usize) -> Value {
    let summaries: Vec<_> = golden::cases(SUMMARIES).into_iter().map(|(_, output)| output).collect();
    let (input, mut output) = golden::cases(PROFILES).swap_remove(case);
    for (number, play) in input["plays"].as_array().unwrap().iter().enumerate() {
        let id = format!("{account_id}-{number}");
        let sha256 = play["chart_sha256"].as_str();
        let played_at = play["played_at"].as_i64();
        sqlx::query("INSERT INTO rbms_score (id, account_id, chart_sha256, mode, played_at) VALUES (?, ?, ?, 'BEAT_7K', ?)")
            .bind(&id)
            .bind(account_id)
            .bind(sha256)
            .bind(played_at)
            .execute(server.database())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO rbms_play_trace (id, score_id, account_id, chart_sha256, played_at, format_version, data, created_at)
             VALUES (?, ?, ?, ?, ?, 1, 'not gzip', 0)",
        )
        .bind(&id)
        .bind(&id)
        .bind(account_id)
        .bind(sha256)
        .bind(played_at)
        .execute(server.database())
        .await
        .unwrap();
        let summary = &summaries[usize::try_from(play["run"].as_u64().unwrap()).unwrap()];
        sqlx::query(
            "INSERT INTO rbms_play_analysis (trace_id, analysis_version, summary, pattern_join, computed_at) VALUES (?, 3, ?, 'absent', 5)",
        )
        .bind(&id)
        .bind(summary.to_string())
        .execute(server.database())
        .await
        .unwrap();
        if play["is_training"] == true {
            add_training_chart(server, account_id, &id, sha256.unwrap()).await;
        }
    }
    // Nothing is left out here.
    output["profile"]["window"]["stale"] = 0.into();
    output
}

async fn add_training_chart(server: &GameServer, account_id: &str, id: &str, sha256: &str) {
    sqlx::query(
        "INSERT INTO rbms_training_chart (id, account_id, md5, sha256, title, play_level, bpm, note_count, length_ms, generator_version, spec,
             request, profile_snapshot, bms, provider, model, created_at)
         VALUES (LEFT(SHA2(?, 256), 36), ?, LEFT(SHA2(?, 256), 32), ?, '', 1, 150, 1, 1, 1, '{}', '{}', '{}', '', 'openai', 'test', 0)",
    )
    .bind(id)
    .bind(account_id)
    .bind(id)
    .bind(sha256)
    .execute(server.database())
    .await
    .unwrap();
}

fn value(profile: &WeaknessProfile) -> Value {
    serde_json::from_str(&to_json(profile).unwrap()).unwrap()
}

/// The moment at which the original made its profiles.
fn now() -> Timestamp {
    Timestamp::from_millis(1_793_750_400_000).unwrap()
}

fn later(millis: i64) -> Timestamp {
    Timestamp::from_millis(now().millis() + millis).unwrap()
}

#[tokio::test]
async fn profiles_stored_plays_like_the_original() {
    let server = GameServer::start("rbms_ai_profiles").await;
    let rbms = server.rbms();
    for (account_id, case) in [(OWNER, 0), (FREE, 2), (ADMIN, 7)] {
        let original = store_case(&server, account_id, case).await;
        let current = rbms.weakness_profile_at(account_id, now()).await.unwrap();
        assert_eq!(value(&current.profile), original["profile"], "{account_id}");
        // The second one comes from the database, which has put the names into another order.
        let kept = rbms.weakness_profile_at(account_id, later(1)).await.unwrap();
        assert_eq!((kept.computed_at, &kept.fingerprint), (now().millis(), &current.fingerprint));
        assert_eq!(kept.profile, current.profile);
        assert_eq!(profile_digest(&kept.profile).unwrap(), profile_digest(&current.profile).unwrap());

        let keys: Vec<&str> = original["measured"].as_object().unwrap().keys().map(String::as_str).collect();
        let since = window_start(now()).millis();
        let measured = rbms.measure_weaknesses_at(account_id, since, &keys, now()).await.unwrap();
        assert_eq!(to_json(&measured).unwrap(), json::to_string(&original["measured"]), "{account_id}");
        let measured = rbms.measure_weaknesses(account_id, later(1).millis(), &keys).await.unwrap();
        assert_eq!(measured.iter().count(), keys.len());
        assert!(measured.iter().all(|(_, measurement)| measurement.is_none()));
    }
    server.stop().await;
}

#[tokio::test]
async fn keeps_a_profile_until_something_changes() {
    let server = GameServer::start("rbms_ai_profile_kept").await;
    let rbms = server.rbms();
    let made_at = async |millis: i64| rbms.weakness_profile_at(OWNER, later(millis)).await.unwrap().computed_at - now().millis();
    let window = async |millis: i64| rbms.weakness_profile_at(OWNER, later(millis)).await.unwrap().profile.window;

    // Nobody has played, which is worth keeping too.
    assert_eq!((window(0).await.plays, made_at(1).await), (0, 0));
    store_case(&server, OWNER, 0).await;
    assert_eq!((made_at(2).await, made_at(3).await), (2, 2));
    assert_eq!(rbms.weakness_profile_at(FREE, now()).await.unwrap().profile.window.plays, 0);

    for (at, damage) in [
        (10, "profile_version = 2"),
        (20, "data = '{\"cells\":\"broken\"}'"),
        (30, "fingerprint = 'old'"),
    ] {
        run(
            &server,
            &format!("UPDATE rbms_play_profile SET {damage} WHERE account_id = '{OWNER}'"),
        )
        .await;
        assert_eq!((made_at(at).await, made_at(at + 1).await), (at, at), "{damage}");
    }
    assert_eq!((made_at(DAY_MS).await, made_at(DAY_MS + 1).await), (DAY_MS, DAY_MS));

    // Neither a play of the game itself nor one from before the window counts.
    let newest = format!("{OWNER}-0");
    run(&server, &format!("UPDATE rbms_score SET autoplay = TRUE WHERE id = '{newest}'")).await;
    assert_eq!(window(40).await.plays, 13);
    let long_ago = window_start(now()).millis() - 1;
    run(
        &server,
        &format!("UPDATE rbms_play_trace SET played_at = {long_ago} WHERE id = '{OWNER}-1'"),
    )
    .await;
    assert_eq!(window(50).await.plays, 12);
    let sha256: String = sqlx::query_scalar("SELECT chart_sha256 FROM rbms_play_trace WHERE id = ?")
        .bind(format!("{OWNER}-2"))
        .fetch_one(server.database())
        .await
        .unwrap();
    // What is a training chart to somebody else is an ordinary one here.
    add_training_chart(&server, FREE, "other", &sha256).await;
    assert_eq!(made_at(60).await, 50);
    add_training_chart(&server, OWNER, "own", &sha256).await;
    assert_eq!((window(70).await.training_plays, made_at(71).await), (1, 70));
    server.stop().await;
}

#[tokio::test]
async fn does_not_keep_a_profile_that_lacks_plays() {
    let server = GameServer::start("rbms_ai_profile_stale").await;
    let rbms = server.rbms();
    store_case(&server, OWNER, 0).await;
    run(&server, "UPDATE rbms_play_analysis SET analysis_version = 2").await;
    let kept = async || {
        let kept = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM rbms_play_profile");
        kept.fetch_one(server.database()).await.unwrap()
    };
    // Only ten are looked at again, and none of these can be read.
    let first = rbms.weakness_profile_at(OWNER, now()).await.unwrap();
    assert_eq!((first.profile.window.stale, first.profile.window.plays, kept().await), (4, 0, 0));
    let second = rbms.weakness_profile_at(OWNER, now()).await.unwrap();
    assert_eq!((second.profile.window.stale, kept().await), (0, 1));
    assert_ne!(first.fingerprint, second.fingerprint);
    // The fingerprint is that of what the analysis has left behind.
    assert_eq!(rbms.weakness_profile_at(OWNER, later(1)).await.unwrap().computed_at, now().millis());
    server.stop().await;
}

#[tokio::test]
async fn reads_the_latest_plays_as_long_as_there_is_room() {
    let server = GameServer::start("rbms_ai_profile_room").await;
    let rbms = server.rbms();
    store_case(&server, OWNER, 2).await;
    for copy in 1..4 {
        run(
            &server,
            &format!(
                "INSERT INTO rbms_score (id, account_id, chart_sha256, mode, played_at)
                     SELECT CONCAT('{copy}-', id), account_id, chart_sha256, mode, played_at - {copy} * 1000 FROM rbms_score WHERE id LIKE '{OWNER}-%';
                 INSERT INTO rbms_play_trace (id, score_id, account_id, chart_sha256, played_at, format_version, data, created_at)
                     SELECT CONCAT('{copy}-', id), CONCAT('{copy}-', id), account_id, chart_sha256, played_at - {copy} * 1000, 1, data, 0
                     FROM rbms_play_trace WHERE id LIKE '{OWNER}-%';
                 INSERT INTO rbms_play_analysis (trace_id, analysis_version, summary, pattern_join, computed_at)
                     SELECT CONCAT('{copy}-', trace_id), 3, summary, 'absent', 5 FROM rbms_play_analysis WHERE trace_id LIKE '{OWNER}-%'"
            ),
        )
        .await;
    }
    let mut places = Vec::new();
    while let Ok(place) = rbms.room.plays(&format!("reader-{}", places.len())).await {
        places.push(place);
    }
    let refused = rbms.weakness_profile_at(OWNER, now()).await.unwrap_err();
    assert_eq!(refused.code(), Code::ServiceUnavailable);
    let taken = places.len();
    drop(places);
    assert_eq!(rbms.weakness_profile_at(OWNER, now()).await.unwrap().profile.window.plays, 300);

    // One that was kept needs no room, and every read has given its place back.
    let mut places = Vec::new();
    for number in 0..taken {
        places.push(rbms.room.plays(&format!("reader-{number}")).await.unwrap());
    }
    assert_eq!(rbms.weakness_profile_at(OWNER, now()).await.unwrap().profile.window.plays, 300);
    server.stop().await;
}

#[tokio::test]
async fn keeps_a_profile_without_the_plays_that_are_too_large() {
    let server = GameServer::start("rbms_ai_profile_large").await;
    let rbms = server.rbms();
    store_case(&server, OWNER, 0).await;
    // Twelve of these fit into what one read takes.
    run(
        &server,
        "UPDATE rbms_play_analysis SET summary = JSON_SET(summary, '$.padding', REPEAT('a', 2000000))",
    )
    .await;
    let found = rbms.plays_since(OWNER, 0, 300).await.unwrap();
    let ids: Vec<_> = found.plays.iter().map(|play| play.play.trace_id.clone()).collect();
    assert_eq!((ids.len(), found.oversized, found.stale, found.repeated), (12, 2, 0, 0));
    drop(found);
    let latest = sqlx::query_scalar::<_, String>("SELECT id FROM rbms_play_trace ORDER BY played_at DESC, id DESC LIMIT 12");
    assert_eq!(ids, latest.fetch_all(server.database()).await.unwrap());

    let first = rbms.weakness_profile_at(OWNER, now()).await.unwrap();
    assert_eq!((first.profile.window.plays, first.profile.window.stale), (12, 2));
    let second = rbms.weakness_profile_at(OWNER, later(1)).await.unwrap();
    assert_eq!((second.computed_at, second.profile), (now().millis(), first.profile));
    server.stop().await;
}

#[tokio::test]
async fn makes_a_profile_once_for_all_who_ask_at_once() {
    let server = GameServer::start("rbms_ai_profile_once").await;
    let rbms = server.rbms();
    store_case(&server, OWNER, 2).await;
    let asked = (0..12).map(|millis| rbms.weakness_profile_at(OWNER, later(millis)));
    let made = futures_util::future::join_all(asked).await;
    let first = made[0].as_ref().unwrap();
    for current in &made {
        let current = current.as_ref().unwrap();
        assert_eq!((current.computed_at, &current.fingerprint), (first.computed_at, &first.fingerprint));
    }
    server.stop().await;
}

/// The profile waits for a turn while another play is stored.
#[tokio::test]
#[ignore = "takes the turns of all other tests, so it has to run alone"]
async fn counts_a_play_that_came_while_the_profile_was_made() {
    let server = GameServer::start("rbms_ai_profile_meanwhile").await;
    let rbms = server.rbms();
    store_case(&server, OWNER, 0).await;
    let newest = format!("{OWNER}-0");
    run(
        &server,
        &format!(
            "CREATE TABLE later_play SELECT * FROM rbms_play_analysis WHERE trace_id = '{newest}';
             DELETE FROM rbms_play_analysis WHERE trace_id = '{newest}';
             UPDATE rbms_score SET autoplay = TRUE WHERE id = '{newest}'"
        ),
    )
    .await;

    let mut finish = Vec::new();
    for _ in 1..std::thread::available_parallelism().unwrap().get().max(2) {
        let (sender, finished) = channel::<()>();
        let (started, has_started) = tokio::sync::oneshot::channel();
        tokio::spawn(heavy::run(Domain::Rbms, Lane::Shared, move || {
            started.send(()).unwrap();
            let _ = finished.recv();
        }));
        has_started.await.unwrap();
        finish.push(sender);
    }
    let store = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        run(
            &server,
            &format!(
                "INSERT INTO rbms_play_analysis SELECT * FROM later_play;
                 UPDATE rbms_score SET autoplay = FALSE WHERE id = '{newest}'"
            ),
        )
        .await;
        drop(finish);
    };
    let (first, ()) = tokio::join!(rbms.weakness_profile_at(OWNER, now()), store);
    assert_eq!(first.unwrap().profile.window.plays, 13);
    let second = rbms.weakness_profile_at(OWNER, later(1)).await.unwrap();
    assert_eq!((second.profile.window.plays, second.computed_at), (14, later(1).millis()));
    server.stop().await;
}

#[tokio::test]
async fn reads_the_table_that_comes_with_the_server() {
    let server = GameServer::start("rbms_ai_table").await;
    let rbms = server.rbms();
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-level-label.json")) {
        assert_eq!(json!(rbms.level_label(input.as_str().unwrap()).unwrap()), output, "{input}");
    }

    let table = rbms.bundled_table().unwrap();
    let before = rbms.level_summary(OWNER).await.unwrap();
    assert_eq!((before.levels.len(), before.frontier), (table.levels.len(), Some(0)));
    assert!(before.levels.iter().all(|level| level.played == 0 && level.charts > 0));
    let third = &table.levels[2];
    let charts = table.entries.iter().filter(|entry| entry.level == *third);
    let mut size = 0;
    for (number, entry) in charts.enumerate() {
        let sha256 = format!("{number:064x}");
        // The better one of two results counts, and nobody else's.
        run(
            &server,
            &format!(
                "INSERT INTO rbms_chart (sha256, md5) VALUES ('{sha256}', '{md5}');
                 INSERT INTO rbms_score (id, account_id, chart_sha256, played_at) VALUES ('level-{number}', '{OWNER}', '{sha256}', 1);
                 INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, scratch_auto) VALUES
                     ('{sha256}', '{OWNER}', 'level-{number}', {lamp}, FALSE), ('{sha256}', '{OWNER}', 'level-{number}', 1, TRUE),
                     ('{sha256}', '{FREE}', 'level-{number}', 10, FALSE)",
                md5 = entry.md5,
                lamp = [2, 6, 0][number % 3],
            ),
        )
        .await;
        size += 1;
    }
    let after = rbms.level_summary(OWNER).await.unwrap();
    let level = &after.levels[2];
    assert_eq!(
        (&level.level, level.charts, level.played, level.cleared),
        (third, size, size, size - size / 3)
    );
    assert_eq!((level.hard_or_better, after.frontier), (size.div_ceil(3), Some(3)));
    assert_eq!(after.levels[3], before.levels[3]);
    server.stop().await;
}

#[tokio::test]
async fn reads_the_tags_of_charts() {
    let server = GameServer::start("rbms_ai_tags").await;
    let (pattern, output) = golden::cases(include_str!("../../../tools/compare/golden/rbms/analysis-chart-features.json")).swap_remove(0);
    let md5 = pattern["md5"].as_str().unwrap();
    let request = Request::put(&format!("/admin/chart-patterns/{md5}")).token("hub-admin");
    let answer = server.send(&request.json(pattern.clone())).await;
    assert_eq!(answer.status, 201, "{}", answer.body);
    let original = output["features"]["tags"].as_object().unwrap();
    let assert_tags = async |is_stale: bool| {
        let tags = server.rbms().chart_tags(&["unknown", md5, md5]).await.unwrap();
        assert_eq!((tags.len(), tags[md5].is_stale), (1, is_stale));
        assert_eq!(tags[md5].shares.iter().count(), original.len());
        for (tag, share) in original {
            assert_eq!(tags[md5].shares.get(tag.as_str()).copied(), share["ratio"].as_f64(), "{tag}");
        }
    };
    assert_tags(false).await;
    // The features of an older version stay when the pattern cannot be read.
    run(&server, "UPDATE rbms_chart_pattern SET features_version = 1, data = 'not gzip'").await;
    assert_tags(true).await;
    assert!(server.rbms().chart_tags(&[]).await.unwrap().is_empty());
    server.stop().await;
}
