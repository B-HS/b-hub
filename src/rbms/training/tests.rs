use std::{cell::Cell, time::Duration};

use serde_json::{Value, json};
use strum::IntoEnumIterator;

use super::*;
use crate::{
    golden,
    javascript::json::to_string,
    rbms::{ai::testing::assert_original, extract::parse, testing::GameServer},
};

const OWNER: &str = "rbms-user-owner";
const FREE: &str = "rbms-user-free";
const PROFILES: &str = include_str!("../../../tools/compare/golden/rbms/analysis-weakness-profile.json");
const CONTRACT: &str = include_str!("../synthesis/contract/basic-160.spec.json");

fn contract_spec() -> Value {
    serde_json::from_str::<Value>(CONTRACT).unwrap()["spec"].take()
}

#[test]
fn tells_the_service_the_same_as_the_original() {
    let profiles: Vec<_> = golden::cases(PROFILES)
        .into_iter()
        .map(|(_, output)| output["profile"].clone())
        .collect();
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/training-plan-digest.json")) {
        let mut profile = profiles[usize::try_from(input["profile"].as_u64().unwrap()).unwrap()].clone();
        for (name, part) in input["changes"].as_object().unwrap() {
            profile[name] = part.clone();
        }
        let profile: WeaknessProfile = serde_json::from_value(profile).unwrap();
        let request: ChartRequest = serde_json::from_value(input["request"].clone()).unwrap();
        let history = input["history"].as_array().unwrap().iter();
        let previous: Vec<_> = history
            .map(|chart| PreviousChart {
                created_at: chart["created_at"].as_i64().unwrap(),
                focus_keys: serde_json::from_value(chart["focus_keys"].clone()).unwrap(),
                kinds: serde_json::from_value(chart["kinds"].clone()).unwrap(),
                result_delta: chart["result_delta"].as_f64(),
            })
            .collect();
        let digest = profile_digest(&profile).unwrap();
        let planned = can_train(&profile, request.focus_key).then(|| {
            let input = plan_input(&profile, &digest, &previous, request, input["frontier"].as_str());
            assert_eq!(json!(input.allowed_keys), input.digest["allowed"]["keys"]);
            to_string(&input.digest)
        });
        assert_eq!(json!(planned), output, "{input}");
    }
}

#[test]
fn accepts_the_plans_that_the_original_accepts() {
    let keys = ["tag:trill", "tag:jack", "warmup"].map(str::to_owned);
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/training-plan-refine.json")) {
        let refined = refine(serde_json::from_value(input.clone()).unwrap(), &keys);
        assert_eq!(to_string(&json!(refined)), to_string(&output), "{input}");
    }
}

#[test]
fn reads_requests_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/training-request.json")) {
        let request: Result<ChartRequest> = parse(input.to_string().as_bytes());
        let key = request.ok().map(ChartRequest::subject_key);
        assert_eq!(json!(key), output, "{input}");
    }
}

#[test]
fn describes_charts_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/training-folder-note.json")) {
        let mut spec = contract_spec();
        let section = spec["sections"][0].clone();
        let sections = input.as_array().unwrap().iter().map(|changes| {
            let mut section = section.clone();
            for name in ["focus_key", "intent"] {
                section[name] = changes[name].clone();
            }
            section
        });
        spec["sections"] = sections.collect();
        let spec: Spec = serde_json::from_value(spec).unwrap();
        let described = json!({ "note": folder_note(&spec), "focus_keys": focus_keys(&spec) });
        assert_eq!(described, output, "{input}");
    }
}

#[test]
fn asks_the_service_like_the_original() {
    for language in Language::iter() {
        assert_original::<Plan>(&feature(language), language);
    }
}

#[tokio::test]
async fn tries_again_only_while_there_is_no_room() {
    let count = async |failures: usize, code: Code| {
        let attempts = Cell::new(0);
        let result = insist(|| {
            attempts.set(attempts.get() + 1);
            let result = if attempts.get() > failures { Ok(()) } else { Err(code.into()) };
            async { result }
        });
        (result.await.is_ok(), attempts.get())
    };
    assert_eq!(count(0, Code::ServiceUnavailable).await, (true, 1));
    assert_eq!(count(ATTEMPTS - 1, Code::ServiceUnavailable).await, (true, ATTEMPTS));
    assert_eq!(count(ATTEMPTS, Code::ServiceUnavailable).await, (false, ATTEMPTS));
    assert_eq!(count(1, Code::InternalError).await, (false, 1));
}

fn chart(number: usize) -> StoredChart {
    StoredChart {
        id: format!("tc_{number:032x}"),
        md5: format!("{number:032x}"),
        sha256: format!("{number:064x}"),
        title: "R-BMS Training".to_owned(),
        play_level: 9,
        bpm: 160,
        note_count: 300,
        length_ms: 58_000,
        created_at: 1_793_750_400_000 + i64::try_from(number).unwrap(),
        spec: serde_json::from_value(contract_spec()).unwrap(),
        texts: Texts {
            description: "d".to_owned(),
            advice: "a".to_owned(),
        },
        snapshot: Snapshot {
            profile_version: 1,
            fingerprint: "f".repeat(64),
            computed_at: 1,
            targets: [("tag:trill".to_owned(), target())].into_iter().collect(),
        },
    }
}

fn target() -> Target {
    serde_json::from_value(json!({ "value": 12.0, "unit": "nps", "notes": 1, "charts": 2, "evidence": "strong" })).unwrap()
}

async fn store(server: &GameServer, account_id: &str, number: usize) -> bool {
    let origin = Origin {
        request: r#"{"description":"d","advice":"a"}"#,
        provider: "anthropic",
        model: "claude-test",
        bms: b"#TITLE test",
    };
    server.rbms().store_chart(account_id, &chart(number), &origin).await.unwrap()
}

#[tokio::test]
async fn keeps_no_more_charts_when_many_are_stored_at_once() {
    let server = GameServer::start("rbms_training_limit").await;
    for number in 1..MAX_CHARTS - 1 {
        assert!(store(&server, OWNER, number).await);
    }
    let stored = futures_util::future::join_all((100..112).map(|number| store(&server, OWNER, number))).await;
    assert_eq!(stored.into_iter().filter(|is_stored| *is_stored).count(), 2);
    assert_eq!(server.rbms().count_charts(OWNER).await.unwrap(), MAX_CHARTS);
    assert!(store(&server, FREE, 200).await);
    server.stop().await;
}

#[tokio::test]
async fn reads_a_chart_the_way_it_was_stored() {
    let server = GameServer::start("rbms_training_store").await;
    let rbms = server.rbms();
    for number in [1, 2] {
        store(&server, OWNER, number).await;
    }
    let charts = rbms.stored_charts(OWNER, MAX_CHARTS).await.unwrap();
    let expected = chart(2);
    assert_eq!(
        charts.iter().map(|chart| &*chart.id).collect::<Vec<_>>(),
        [&*expected.id, &*chart(1).id]
    );
    assert_eq!((&charts[0].spec, &charts[0].texts.advice), (&expected.spec, &expected.texts.advice));
    assert_eq!(charts[0].snapshot.targets, expected.snapshot.targets);
    assert_eq!(rbms.chart_bytes(&expected.id).await.unwrap().unwrap(), b"#TITLE test");
    // A whole number is stored without a point, as the original does.
    let value = "SELECT JSON_TYPE(JSON_EXTRACT(profile_snapshot, '$.targets.\"tag:trill\".value')) FROM rbms_training_chart LIMIT 1";
    let value: String = sqlx::query_scalar(value).fetch_one(server.database()).await.unwrap();
    assert_eq!(value, "INTEGER");

    assert!(rbms.stored_chart(FREE, &expected.id).await.unwrap().is_none());
    assert!(!rbms.delete_chart(FREE, &expected.id).await.unwrap());
    assert!(rbms.delete_chart(OWNER, &expected.id).await.unwrap());
    assert!(rbms.chart_bytes(&expected.id).await.unwrap().is_none());
    server.stop().await;
}

#[tokio::test]
async fn keeps_the_folder_that_was_linked_first() {
    let server = GameServer::start("rbms_training_folder").await;
    let rbms = server.rbms();
    let first = rbms.create_folder(OWNER, "a", "").await.unwrap();
    let second = rbms.create_folder(OWNER, "b", "").await.unwrap();
    assert_eq!(rbms.link_folder(OWNER, &first, 1).await.unwrap(), first);
    assert_eq!(rbms.link_folder(OWNER, &second, 1).await.unwrap(), first);
    assert!(rbms.remove_folder(OWNER, &first).await.unwrap());
    assert_eq!(rbms.linked_folder(OWNER).await.unwrap(), None);

    // Two folders that are created at once become one.
    let created = futures_util::future::join_all((0..2).map(|_| rbms.fill_training_folder(FREE, Language::En))).await;
    assert!(created.into_iter().all(|filled| filled.is_ok()));
    assert_eq!(rbms.folders(FREE).await.unwrap().len(), 1);
    server.stop().await;
}

/// Waits until a statement waits for what the test has locked.
async fn wait_for_lock(server: &GameServer) {
    let waiting = async || {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM performance_schema.data_locks WHERE OBJECT_SCHEMA = DATABASE() AND LOCK_STATUS = 'WAITING'",
        );
        count.fetch_one(server.database()).await.unwrap() > 0
    };
    let waited = async {
        while !waiting().await {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), waited).await.unwrap();
}

async fn charts_in_folder(server: &GameServer) -> Vec<String> {
    let folder_id = server.rbms().linked_folder(OWNER).await.unwrap().unwrap();
    let folder = server.rbms().folder(OWNER, &folder_id, None).await.unwrap().unwrap();
    folder.items.into_iter().map(|item| item.md5).collect()
}

#[tokio::test]
async fn leaves_no_deleted_chart_in_a_folder_that_is_filled_meanwhile() {
    let server = GameServer::start("rbms_training_deleted").await;
    let rbms = server.rbms();
    let (deleted, kept) = (chart(1), chart(2));
    store(&server, OWNER, 1).await;
    rbms.fill_training_folder(OWNER, Language::En).await.unwrap();
    store(&server, OWNER, 2).await;

    // The chart is out of the folder and about to be deleted when the folder is filled.
    let mut lock = server.database().begin().await.unwrap();
    let held = sqlx::query("SELECT id FROM rbms_training_chart WHERE id = ? FOR SHARE").bind(&deleted.id);
    held.execute(&mut *lock).await.unwrap();
    let filled = async {
        wait_for_lock(&server).await;
        assert_eq!(charts_in_folder(&server).await, [""; 0]);
        rbms.fill_training_folder(OWNER, Language::En).await.unwrap();
        assert_eq!(charts_in_folder(&server).await, [&*kept.md5, &*deleted.md5]);
        lock.rollback().await.unwrap();
    };
    let (removed, ()) = tokio::join!(rbms.remove_training_chart(OWNER, &deleted.id), filled);
    assert!(removed.unwrap().removed);
    assert_eq!(charts_in_folder(&server).await, [&*kept.md5]);

    // The chart is deleted after its row was read to fill the folder.
    store(&server, OWNER, 3).await;
    let mut lock = server.database().begin().await.unwrap();
    let held = sqlx::query("SELECT id FROM rbms_account WHERE id = ? FOR UPDATE").bind(OWNER);
    held.execute(&mut *lock).await.unwrap();
    let removed = async {
        wait_for_lock(&server).await;
        rbms.remove_training_chart(OWNER, &chart(3).id).await.unwrap();
        lock.rollback().await.unwrap();
    };
    let (filled, ()) = tokio::join!(rbms.fill_training_folder(OWNER, Language::En), removed);
    filled.unwrap();
    assert_eq!(charts_in_folder(&server).await, [&*kept.md5]);
    server.stop().await;
}

#[tokio::test]
async fn removes_a_second_folder_even_if_there_is_no_room_at_first() {
    let server = GameServer::start("rbms_training_second_folder").await;
    let rbms = server.rbms();
    let first = rbms.create_folder(OWNER, "a", "").await.unwrap();
    rbms.link_folder(OWNER, &first, 1).await.unwrap();

    let mut lock = server.database().begin().await.unwrap();
    let held = sqlx::query("SELECT folder_id FROM rbms_training_folder WHERE account_id = ? FOR UPDATE").bind(OWNER);
    held.execute(&mut *lock).await.unwrap();
    let crowd = async {
        wait_for_lock(&server).await;
        let places = tokio::join!(rbms.room.folder_change(), rbms.room.folder_change());
        assert!(places.0.is_ok() && places.1.is_ok());
        assert_eq!(rbms.folders(OWNER).await.unwrap().len(), 2);
        lock.rollback().await.unwrap();
        // Longer than anybody waits for a place.
        tokio::time::sleep(Duration::from_secs(4)).await;
        drop(places);
    };
    let (linked, ()) = tokio::join!(rbms.create_training_folder(OWNER, Language::En), crowd);
    assert_eq!(linked.unwrap(), first);
    let folders = rbms.folders(OWNER).await.unwrap();
    assert_eq!(folders.iter().map(|folder| &*folder.id).collect::<Vec<_>>(), [&*first]);
    server.stop().await;
}
