//! What the original server decided about the same input.

use axum::{extract::FromRequestParts, http::Request};
use futures_util::FutureExt;
use garde::Validate;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use url::form_urlencoded;

use super::{
    input::{BestQuery, HistoryQuery, RankingQuery, ScoreSubmission},
    play::assist_grade,
    policy::{BuildTrust, Verdict, chart_shape, find_contradiction},
};
use crate::{
    extract::ValidQuery,
    golden,
    rbms::{
        build::{BlockedCharts, Build},
        error::RbmsError,
        extract::parse,
        replay::{NewReplay, ReplayQuery},
        rival::NewRivals,
        setting::NewSetting,
    },
};

/// The field that is refused, if any.
fn refused(error: Option<RbmsError>) -> Value {
    error.map_or(Value::Null, |error| error.field().into())
}

fn body<T: DeserializeOwned + Validate<Context = ()>>(body: &Value) -> Value {
    refused(parse::<T>(body.to_string().as_bytes()).err())
}

fn query<T: DeserializeOwned + Validate<Context = ()> + Send>(parameters: &Value) -> Value {
    let parameters = parameters.as_object().unwrap().iter();
    let parameters = parameters.map(|(name, value)| (name, value.as_str().unwrap()));
    let query = form_urlencoded::Serializer::new(String::new()).extend_pairs(parameters).finish();
    let (mut parts, ()) = Request::get(format!("/?{query}")).body(()).unwrap().into_parts();
    let read = ValidQuery::<T>::from_request_parts(&mut parts, &()).now_or_never().unwrap();
    refused(read.err().map(RbmsError::from))
}

/// Replaces one place of a body, or removes it if there is no value.
pub fn change(body: &mut Value, path: &[Value], value: Option<&Value>) {
    let [place, rest @ ..] = path else {
        *body = value.unwrap().clone();
        return;
    };
    match (body, value) {
        (Value::Object(fields), None) if rest.is_empty() => drop(fields.shift_remove(place.as_str().unwrap())),
        (Value::Array(items), None) if rest.is_empty() => drop(items.remove(index(place))),
        (Value::Object(fields), _) => change(fields.entry(place.as_str().unwrap()).or_insert(Value::Null), rest, value),
        (Value::Array(items), _) => change(&mut items[index(place)], rest, value),
        (body, _) => panic!("{body} has no {place}"),
    }
}

fn index(place: &Value) -> usize {
    usize::try_from(place.as_u64().unwrap()).unwrap()
}

#[test]
fn refuses_what_the_original_refuses() {
    for file in [
        include_str!("../../../tools/compare/golden/rbms/play-score-input.json"),
        include_str!("../../../tools/compare/golden/rbms/play-replay-input.json"),
        include_str!("../../../tools/compare/golden/rbms/play-setting-input.json"),
        include_str!("../../../tools/compare/golden/rbms/play-build-input.json"),
        include_str!("../../../tools/compare/golden/rbms/play-blocklist-input.json"),
        include_str!("../../../tools/compare/golden/rbms/play-player-input.json"),
    ] {
        let mut whole = Value::Null;
        for (input, output) in golden::cases(file) {
            let path = input["path"].as_array().unwrap();
            if path.is_empty() {
                whole = input["value"].clone();
            }
            let mut changed = whole.clone();
            change(&mut changed, path, input.get("value"));
            let refused = match input["schema"].as_str().unwrap() {
                "scoreSubmissionSchema" => body::<ScoreSubmission>(&changed),
                "rankingQuerySchema" => query::<RankingQuery>(&changed),
                "bestQuerySchema" => query::<BestQuery>(&changed),
                "playerScoresQuerySchema" => query::<HistoryQuery>(&changed),
                "replayUploadSchema" => body::<NewReplay>(&changed),
                "replayListQuerySchema" => query::<ReplayQuery>(&changed),
                "settingPutSchema" => body::<NewSetting>(&changed),
                "clientBuildSchema" => body::<Build>(&changed),
                "chartBlocklistRegisterSchema" => body::<BlockedCharts>(&changed),
                "rivalPutSchema" => body::<NewRivals>(&changed),
                schema => panic!("unknown schema {schema}"),
            };
            assert_eq!(refused, output, "{input}");
        }
    }
}

/// A run to which other fields are added.
fn submission(fields: &Value, judge: &Value, options: &Value) -> ScoreSubmission {
    let mut whole = json!({
        "chart": {}, "player": { "id": "tester" }, "mode": "BEAT_7K", "clear": "Normal", "ex_score": 0, "played_at": 0,
        "judge": { "pgreat": 0, "great": 0, "good": 0, "bad": 0, "poor": 0, "miss": 0, "fast": 0, "slow": 0, "combobreak": 0 },
        "options": { "gauge": "Normal", "random": "Off", "scratch_auto": false, "lntype": 0, "input_device": "keyboard", "assist": [] },
    });
    for (part, fields) in [("judge", judge), ("options", options)] {
        whole[part]
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().cloned().unwrap_or_default());
    }
    whole
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().cloned().unwrap_or_default());
    parse(whole.to_string().as_bytes()).unwrap_or_else(|_| panic!("{whole}"))
}

#[test]
fn finds_the_contradictions_that_the_original_finds() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/play-contradiction.json")) {
        let mut fields: Map<_, _> = input.as_object().unwrap().clone();
        let judge = fields.shift_remove("judge").unwrap();
        let found = find_contradiction(&submission(&fields.into(), &judge, &Value::Null));
        assert_eq!(found.is_some(), !output.is_null(), "{input}");
        if let Some(found) = found {
            assert_eq!(found.field(), output["field"].as_str(), "{input}");
            assert!(
                format!("{found:?}").contains(output["reason"].as_str().unwrap()),
                "{input}: {found:?}"
            );
        }
    }
}

#[test]
fn ranks_the_runs_that_the_original_ranks() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/play-verdict.json")) {
        let rule = input["rule"].as_str().unwrap_or_default();
        let trust = match input["trust"].as_str() {
            None | Some("trusted") => BuildTrust::Trusted,
            Some("unknown") => BuildTrust::Unknown,
            _ => BuildTrust::Untrusted,
        };
        let run = submission(&Value::Null, &Value::Null, &input["options"]);
        let verdict = Verdict::of_score(&run.options, rule, trust, input["isBuildRequired"] == true);
        let found = json!({ "ranked": verdict.is_ranked, "flags": verdict.flags, "message": verdict.message() });
        assert_eq!(found, output, "{input}");
    }
}

#[test]
fn grades_assisted_clears_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/play-assist-grade.json")) {
        let id = |name: &str| i8::try_from(input[name].as_i64().unwrap()).unwrap();
        assert_eq!(json!(assist_grade(id("clear"), id("gauge"))), output, "{input}");
    }
}

#[test]
fn takes_a_battle_for_the_chart_it_was_made_of() {
    let shape = |mode, notes, tags: &[&str]| {
        let tags: Vec<_> = tags.iter().map(ToString::to_string).collect();
        let (mode, notes) = chart_shape(mode, notes, &tags);
        (mode.to_owned(), notes)
    };
    assert_eq!(shape("BEAT_14K", 2000, &["BATTLE"]), ("BEAT_7K".to_owned(), 1000));
    assert_eq!(shape("BEAT_10K", 2001, &["AUTO_SCRATCH", "BATTLE"]), ("BEAT_5K".to_owned(), 1001));
    assert_eq!(shape("BEAT_14K", 2000, &[]), ("BEAT_14K".to_owned(), 2000));
    assert_eq!(shape("BEAT_7K", 2000, &["BATTLE"]), ("BEAT_7K".to_owned(), 2000));
}
