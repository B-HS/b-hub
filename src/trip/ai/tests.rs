use std::io::{Read, pipe};

use axum::response::IntoResponse;
use serde_json::{Map, Value, json};
use tracing::subscriber::with_default;

use super::{
    Assistant, Decision, Effort, JobKind, NewJob, NewKey, Provider, conversation,
    failure::Failure,
    proposal::read_answer,
    provider::{Question, ask, models},
    testing::StandIn,
    word,
};
use crate::{
    golden,
    outbound::Outbound,
    testing::read_failure,
    trip::{
        TripError,
        input::{Checked, Fields, Input},
    },
};

const KEY: &str = "compare-api-key";

/// What the original noted about a call: what it asked, and what came of it.
async fn noted(stand_in: &StandIn, outcome: Result<Value, Failure>) -> Value {
    let mut noted = json!({ "requests": stand_in.take_asked() });
    match outcome {
        Ok(value) => noted["value"] = value,
        Err(failure) => {
            let (status, code, message) = read_failure(TripError::from(failure).into_response()).await;
            noted["code"] = json!(code);
            noted["message"] = json!(message);
            noted["status"] = json!(status);
        }
    }
    noted
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap()
}

fn status(answer: &Value) -> u16 {
    answer["status"].as_u64().unwrap().try_into().unwrap()
}

#[tokio::test]
async fn asks_and_understands_like_the_original() {
    let stand_in = StandIn::start().await;
    let outbound = Outbound::new(Some(stand_in.url.clone()));
    for (input, expected) in golden::cases(include_str!("../../../tools/compare/golden/trip/ai-answer.json")) {
        stand_in.answer_next(status(&input["answer"]), text(&input["answer"], "body"));
        let question = Question {
            provider: text(&input, "provider").parse().unwrap(),
            key: KEY,
            model: text(&input, "model"),
            effort: input["reasoningEffort"].as_str().map(|effort| effort.parse().unwrap()),
            prompt: text(&input, "prompt"),
        };
        let outcome = ask(&outbound, &question).await.map(|answer| serde_json::to_value(answer).unwrap());
        assert_eq!(noted(&stand_in, outcome).await, expected, "{input}");
    }
}

#[tokio::test]
async fn lists_the_same_models_as_the_original() {
    let stand_in = StandIn::start().await;
    let outbound = Outbound::new(Some(stand_in.url.clone()));
    for (input, expected) in golden::cases(include_str!("../../../tools/compare/golden/trip/ai-models.json")) {
        for listed in input["answers"].as_array().unwrap() {
            stand_in.list_next(status(listed), text(listed, "body"));
        }
        let outcome = models(&outbound, text(&input, "provider").parse().unwrap(), KEY).await;
        let outcome = outcome.map(|models| serde_json::to_value(models).unwrap());
        assert_eq!(noted(&stand_in, outcome).await, expected, "{input}");
    }
}

#[tokio::test]
async fn does_not_reach_a_service_that_is_down() {
    let outbound = Outbound::new(Some("http://127.0.0.1:1".parse().unwrap()));
    let outcome = models(&outbound, Provider::OpenAi, KEY).await;
    assert_eq!(outcome.unwrap_err(), Failure::ProviderUnavailable);
}

#[test]
fn says_that_the_key_of_the_server_cannot_be_used() {
    let valid = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
    for (setting, is_reported) in [(None, false), (Some(valid), false), (Some("too short"), true)] {
        let (mut written, log) = pipe().unwrap();
        let subscriber = tracing_subscriber::fmt().with_writer(move || log.try_clone().unwrap()).finish();
        with_default(subscriber, || Assistant::new(setting));
        let mut lines = String::new();
        written.read_to_string(&mut lines).unwrap();
        assert_eq!(lines.contains("TRIP_APP_ENCRYPTION_KEY"), is_reported, "{lines}");
        assert!(!lines.contains("too short"));
    }
}

/// Unlike the others, this file also has cases for which the original threw an error.
#[test]
fn reads_proposals_like_the_original() {
    let file: Value = serde_json::from_str(include_str!("../../../tools/compare/golden/trip/ai-proposal.json")).unwrap();
    for case in file["cases"].as_array().unwrap() {
        let outcome = match read_answer(JobKind::Proposal, case["input"].as_str().unwrap()) {
            Ok(changes) => json!({ "input": case["input"], "output": changes }),
            Err(failure) => json!({ "input": case["input"], "error": TripError::from(failure).message() }),
        };
        assert_eq!(outcome, *case);
    }
    assert_eq!(read_answer(JobKind::Question, "답"), Ok(None));
    assert_eq!(read_answer(JobKind::Question, " "), Err(Failure::JobFailed));
}

#[test]
fn cuts_texts_between_characters() {
    let title = format!("{}\u{1F600}", "x".repeat(199));
    let answer = json!({ "changes": [{ "operation": "add", "dayIndex": 0, "timeLabel": "1", "title": title, "kindId": "kind" }] });
    let changes = read_answer(JobKind::Proposal, &answer.to_string()).unwrap();
    assert_eq!(serde_json::to_value(changes).unwrap()[0]["title"], "x".repeat(199));
}

fn read_form(schema: &str, value: &Value) -> Checked<Value> {
    match schema {
        "aiJobInputSchema" => {
            let job = NewJob::read(value)?;
            let mut fields = Map::new();
            fields.insert("tripId".to_owned(), json!(job.trip_id));
            fields.insert("provider".to_owned(), json!(job.provider));
            fields.insert("model".to_owned(), json!(job.model));
            fields.insert("prompt".to_owned(), json!(job.prompt));
            fields.insert("kind".to_owned(), json!(job.kind));
            fields.extend(job.conversation_id.map(|id| ("conversationId".to_owned(), json!(id))));
            fields.extend(job.effort.map(|effort: Effort| ("reasoningEffort".to_owned(), json!(effort))));
            Ok(fields.into())
        }
        "aiKeyInputSchema" => {
            let provider: Provider = word(Fields::of(value)?, "provider")?;
            Ok(json!({ "provider": provider, "key": NewKey::read(value)?.0 }))
        }
        "aiProposalDecisionSchema" => {
            let decision = match Decision::read(value)? {
                Decision::Approve => "approve",
                Decision::Reject => "reject",
            };
            Ok(json!({ "proposalId": value["proposalId"], "decision": decision }))
        }
        _ => panic!("{schema} is unknown"),
    }
}

#[test]
fn reads_forms_like_the_original() {
    for (input, mut expected) in golden::cases(include_str!("../../../tools/compare/golden/trip/ai-forms.json")) {
        // An effort that is empty is the same as one that is missing.
        if let Some(Value::Object(fields)) = expected.get_mut("value") {
            fields.retain(|name, value| name != "reasoningEffort" || !value.is_null());
        }
        let outcome = match read_form(text(&input, "schema"), &input["value"]) {
            Ok(value) => json!({ "value": value }),
            Err(issue) => json!({ "issue": issue.0 }),
        };
        // The form of a decision also names its proposal, which is a part of the address here.
        assert_eq!(outcome, expected, "{input}");
    }
}

#[test]
fn reads_what_the_original_stored_about_failures() {
    assert_eq!(Failure::stored("Failed query: insert into trip_ai_message"), Failure::JobFailed);
    for failure in [
        Failure::KeyRequired,
        Failure::KeyRejected,
        Failure::ModelNotFound,
        Failure::ProviderUnavailable,
        Failure::ProviderTimeout,
        Failure::ProposalUnreadable,
        Failure::JobFailed,
    ] {
        assert_eq!(Failure::stored(failure.code()), failure);
    }
}

#[test]
fn names_writers_and_kinds_like_the_original() {
    assert_eq!(
        json!([conversation::Writer::User, conversation::Writer::Assistant]),
        json!(["user", "assistant"])
    );
    assert_eq!(json!([JobKind::Question, JobKind::Proposal]), json!(["question", "proposal"]));
}
