use serde_json::{Value, json};

use super::{
    definition::{CourseChart, bundled, canonical_constraints, course_hash, long_note_type},
    input::CourseSubmission,
    submit::{CourseRun, standing, take_extra},
    table::{TableSource, read_table},
};
use crate::{
    golden,
    javascript::json,
    rbms::{
        Account, Code, Rbms, RbmsConfig,
        dan::DanSystem,
        error::Result,
        extract::parse,
        score::{
            play::{Gauge, Lamp},
            policy::{BuildTrust, Verdict},
        },
        testing::GameServer,
    },
    time::Timestamp,
};

/// How JavaScript writes a value, for comparing it with what the original returned.
fn written(value: &Value) -> String {
    json::to_sorted_string(value)
}

fn read(body: &Value) -> Result<CourseSubmission> {
    parse(body.to_string().as_bytes())
}

#[test]
fn gives_courses_the_ids_of_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/course-hash.json")) {
        let charts = input["charts"].as_array().unwrap().iter().map(|chart| CourseChart {
            md5: chart["md5"].as_str().unwrap().to_owned(),
            sha256: chart["sha256"].as_str().unwrap().to_owned(),
            title: "does not count".to_owned(),
        });
        let charts: Vec<_> = charts.collect();
        assert_eq!(course_hash(input["name"].as_str().unwrap(), &charts), output, "{input}");
    }
}

#[test]
fn reads_conditions_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/course-constraint.json")) {
        let names = input.as_array().unwrap().iter().map(|name| name.as_str().unwrap());
        let tokens = canonical_constraints(names);
        let lntype = long_note_type(&tokens).unwrap_or_default();
        assert_eq!(json!({ "tokens": tokens, "lntype": lntype }), output, "{input}");
    }
}

#[test]
fn knows_which_courses_earn_a_dan() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/dan-of-course.json")) {
        let index = usize::try_from(input[2].as_u64().unwrap()).unwrap();
        let dan = DanSystem::dan_of(input[0].as_str().unwrap(), input[1].as_str().unwrap(), index);
        assert_eq!(json!(dan), output, "{input}");
    }
}

#[test]
fn comes_with_the_courses_of_the_original() {
    let [(_, output)] = &golden::cases(include_str!("../../../tools/compare/golden/rbms/bundled-courses.json"))[..] else {
        panic!("there is one file");
    };
    let courses = bundled().unwrap();
    assert_eq!(courses.groups.iter().map(|group| group.courses.len()).collect::<Vec<_>>(), [22, 22]);
    assert_eq!(written(&json!(courses)), written(output));
}

#[test]
fn reads_the_courses_of_tables_like_the_original() {
    let (header_sha256, data_sha256) = ("a".repeat(64), "b".repeat(64));
    let source = TableSource {
        id: "stella-st",
        name: "Stella",
        source_name: "Stella source",
        maker: "maker",
        page_url: "https://example.test/st",
        header_url: "https://example.test/st/header.json",
        data_url: "https://example.test/st/score.json",
        header_sha256: &header_sha256,
        data_sha256: &data_sha256,
        fetched_at: 1_760_000_000_000,
        keys: 7,
        position: 2,
    };
    let md5 = |seed: &str| hex::encode(<md5::Md5 as md5::Digest>::digest(seed));
    let long_title = "\u{1f600}".repeat(300);
    let entries = [
        (md5("a").to_uppercase(), "First title"),
        (md5("a"), "Another title"),
        (md5("b"), long_title.as_str()),
    ];
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/table-courses.json")) {
        let entries = entries.iter().map(|(md5, title)| (md5.as_str(), *title));
        let read = read_table(&source, Some(&input), entries);
        assert_eq!(written(&json!(read)), written(&output), "{input}");
    }
    assert!(read_table(&source, None, []).groups[0].courses.is_empty());
}

#[test]
fn long_lists_are_refused_without_being_kept() {
    let judge = json!({ "pgreat": 0, "great": 0, "good": 0, "bad": 0, "poor": 0, "miss": 0, "fast": 0, "slow": 0, "combobreak": 0 });
    let stage = json!({ "gauge": "Class", "random": "Off", "lntype": 0 });
    for (name, item, max) in [("charts", json!({}), 64), ("stages", stage, 64), ("assist", json!("a"), 16)] {
        let body = |count: usize| {
            let run =
                json!({ "course_hash": "a", "player": { "id": "a" }, "clear": "Hard", "ex_score": 0, "judge": judge, "played_at": 0 });
            let mut run = run.as_object().unwrap().clone();
            run.insert(name.to_owned(), vec![item.clone(); count].into());
            Value::from(run)
        };
        assert!(read(&body(max)).is_ok(), "{name}");
        for count in [max + 1, 5000] {
            let error = read(&body(count)).unwrap_err();
            assert_eq!((error.code(), error.field()), (Code::ValidationError, Some(name)));
            let kept: CourseSubmission = serde_json::from_value(body(count)).unwrap();
            assert_eq!(kept.charts.len().max(kept.stages.len()).max(kept.assist.len()), max + 1, "{name}");
        }
        // A mistake behind the last one that may be there is still what is told.
        let mut wrong = body(max + 10);
        wrong[name][max + 5] = json!(1);
        assert_eq!(read(&wrong).unwrap_err().field(), Some(format!("{name}.{}", max + 5).as_str()));
    }
}

/// Everything that is stored of a run, by the names of the original.
fn row(submission: &CourseSubmission, run: &CourseRun) -> Value {
    let standing = standing(submission);
    let judge = json!(submission.judge);
    let mut row = json!({
        "id": run.id,
        "userId": run.account_id,
        "courseHash": run.course_hash,
        "clear": standing.clear,
        "emptyPoor": judge["empty_poor"],
        "exScore": standing.ex_score,
        "maxExScore": submission.max_ex_score,
        "maxCombo": submission.max_combo,
        "gaugeValue": run.gauge_value,
        "minbp": standing.minbp,
        "trophy": submission.trophy,
        "scratchAuto": run.is_scratch_auto,
        "ranked": run.is_ranked,
        "playedAt": run.played_at,
        "gauge": run.gauge.map(Gauge::id),
        "courseGauge": run.course_gauge,
        "stages": run.stages,
        "extra": serde_json::from_str::<Value>(&take_extra(&mut submission.clone(), run)).unwrap(),
    });
    let same = "epg lpg egr lgr egd lgd ebd lbd epr lpr ems lms pgreat great good bad poor miss fast slow combobreak";
    for name in same.split(' ') {
        row[name] = judge[name].clone();
    }
    row
}

/// What the server makes of a body, like the original describes it.
fn assess(input: &Value) -> Value {
    let trust = match input["trust"].as_str().unwrap() {
        "trusted" => BuildTrust::Trusted,
        "unknown" => BuildTrust::Unknown,
        _ => BuildTrust::Untrusted,
    };
    let submission = match read(&input["body"]) {
        Ok(submission) => submission,
        Err(error) => return json!({ "refused": error.field() }),
    };
    if let Err(error) = submission.check_counts() {
        return json!({ "failure": { "field": error.field(), "reason": error.reason() } });
    }
    let run = CourseRun::new(
        "cs_1".to_owned(),
        "user-1",
        &submission,
        trust,
        input["required"].as_bool().unwrap(),
    );
    json!({
        "row": row(&submission, &run),
        "response": {
            "accepted": true,
            "rank": run.is_ranked.then_some(1),
            "previous_best": null,
            "message": Verdict { is_ranked: run.is_ranked, flags: run.flags.clone() }.message(),
            "ranked": run.is_ranked,
            "flags": run.flags,
            "is_new_best": run.is_ranked,
            "score_id": "cs_1",
        },
        "rankedWithoutAssist": run.is_ranked_without_assist,
        "assistGrade": standing(&submission).assist_grade,
    })
}

#[test]
fn makes_of_runs_what_the_original_makes_of_them() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/course-run.json")) {
        assert_eq!(written(&assess(&input)), written(&output), "{input}");
    }
}

fn play() -> Value {
    json!({
        "course_hash": "a-course", "player": { "id": "owner" }, "clear": "Normal", "ex_score": 0, "played_at": 1_000_000,
        "judge": { "pgreat": 0, "great": 0, "good": 0, "bad": 0, "poor": 0, "miss": 0, "fast": 0, "slow": 0, "combobreak": 0 },
    })
}

#[test]
fn accepts_what_the_game_sends() {
    for contract in [
        include_str!("../../../contract/rbms/client-requests/course-normal.json"),
        include_str!("../../../contract/rbms/client-requests/course-scratch-auto.json"),
    ] {
        let submission: CourseSubmission = parse(contract.as_bytes()).unwrap();
        submission.check_counts().unwrap();
        assert_eq!(submission.stages.len(), submission.charts.len());
    }
}

#[tokio::test]
async fn checks_a_run_in_the_order_of_the_original() {
    let server = GameServer::start("rbms_course_order").await;
    let strict = RbmsConfig {
        is_build_hash_required: true,
        ..RbmsConfig::default()
    };
    let strict = Rbms::new(server.rbms().services.clone(), strict);
    let account = Account {
        id: "id".to_owned(),
        login_id: "owner".to_owned(),
        name: String::new(),
        rank: String::new(),
    };
    let now = Timestamp::now().millis();
    let mut body = play();
    body["played_at"] = json!(now + 4 * 60 * 1000);
    assert!(server.rbms().check_course(&account, &read(&body).unwrap()).is_ok());
    // Each of these is only noticed once those after it are no longer wrong.
    for (name, wrong, code, field) in [
        ("ex_score", json!(1), Code::ValidationError, Some("ex_score")),
        ("client_build_sha256", json!(""), Code::ValidationError, Some("client_build_sha256")),
        ("played_at", json!(now + 6 * 60 * 1000), Code::ValidationError, Some("played_at")),
        ("player", json!({ "id": "Owner" }), Code::Forbidden, None),
        ("api_version", json!(2), Code::IrApiVersionUnsupported, None),
    ] {
        body[name] = wrong;
        let error = strict.check_course(&account, &read(&body).unwrap()).unwrap_err();
        let field = if name == "ex_score" { Some("client_build_sha256") } else { field };
        assert_eq!((error.code(), error.field()), (code, field), "{name}");
    }
    server.stop().await;
}

#[test]
fn refuses_names_that_the_database_cannot_store() {
    let mut body = play();
    for (length, is_accepted) in [(65_535, true), (65_536, false)] {
        body["extra"] = json!({ "a": [{ "x".repeat(length): 1 }] });
        assert_eq!(read(&body).is_ok(), is_accepted, "{length}");
    }
}

#[test]
fn orders_lamps_like_the_original() {
    assert_eq!(Lamp::from_id(2), Lamp::AssistEasy);
    assert_eq!(Lamp::from_id(11), Lamp::NoPlay);
    assert!(Lamp::Easy > Lamp::LightAssistEasy);
    assert_eq!(Gauge::from_id(6), Gauge::Class);
}
