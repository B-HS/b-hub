//! What the original server decided about the same input.

use garde::Validate;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{
    analysis::{Failure, StoredTrace, summarize},
    check::{TracedScore, find_mismatch},
    input::{NewSharing, TraceBatch, TraceUpload},
    list::MAX_NOTES,
    pattern::{PatternBatch, PatternUpload, read_pattern},
    stored::{compress, hash},
};
use crate::{
    golden,
    rbms::{
        analysis::{
            chart_features::compute_chart_features,
            trace_analysis::{Trace, analyze_trace},
        },
        extract::parse,
        score::tests::change,
    },
};

macro_rules! contract {
    ($($name:literal),+ $(,)?) => {
        [$(($name, include_str!(concat!("../../../contract/rbms/", $name, ".json")))),+]
    };
}

const CONTRACT: [(&str, &str); 14] = contract![
    "client-requests/trace-abandoned",
    "client-requests/trace-bad",
    "client-requests/trace-charge-note",
    "client-requests/trace-empty-poor-exceeds-poor",
    "client-requests/trace-failed",
    "client-requests/trace-hell-charge-note",
    "client-requests/trace-long-note",
    "client-requests/trace-normal",
    "client-requests/trace-popn-9k",
    "client-requests/trace-random",
    "client-requests/trace-scratch-auto",
    "training-chart/basic-160.pattern",
    "training-chart/scratch-mix.pattern",
    "training-chart/soflan-ln.pattern",
];

fn contract(name: &str) -> &'static str {
    CONTRACT.iter().find(|(other, _)| *other == name).unwrap().1
}

fn trace(name: &str) -> Value {
    serde_json::from_str(contract(&format!("client-requests/trace-{name}"))).unwrap()
}

/// The field that is refused, if any.
fn refused<T: DeserializeOwned + Validate<Context = ()>>(body: &Value) -> Value {
    let refusal = parse::<T>(body.to_string().as_bytes()).err();
    refusal.map_or(Value::Null, |error| error.field().into())
}

#[test]
fn refuses_what_the_original_refuses() {
    for file in [
        include_str!("../../../tools/compare/golden/rbms/trace-input.json"),
        include_str!("../../../tools/compare/golden/rbms/trace-sharing-input.json"),
        include_str!("../../../tools/compare/golden/rbms/chart-pattern-input.json"),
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
                "traceUploadSchema" => refused::<TraceUpload>(&changed),
                "traceRecomputeSchema" => refused::<TraceBatch>(&changed),
                "aiShareSettingPutSchema" => refused::<NewSharing>(&changed),
                "chartPatternDocumentSchema" => refused::<PatternUpload>(&changed),
                "chartPatternRecomputeSchema" => refused::<PatternBatch>(&changed),
                schema => panic!("unknown schema {schema}"),
            };
            assert_eq!(refused, output, "{input}");
        }
    }
}

#[test]
fn ends_a_list_that_is_too_long() {
    let mut body = trace("normal");
    let columns = |length: usize| {
        let zeros = vec![0; length];
        json!({ "time_us": zeros, "lane": zeros, "kind": zeros, "state": zeros, "err_us": zeros })
    };
    body["notes"] = columns(MAX_NOTES);
    assert_eq!(refused::<TraceUpload>(&body), Value::Null);
    body["notes"] = columns(MAX_NOTES + 1);
    assert_eq!(refused::<TraceUpload>(&body), "notes.time_us");
    body["notes"] = columns(0);
    body["gauge"]["series"] = json!([vec![0; 172_800]]);
    assert_eq!(refused::<TraceUpload>(&body), Value::Null);
    body["gauge"]["series"] = json!([[], vec![0; 172_801]]);
    assert_eq!(refused::<TraceUpload>(&body), "gauge.series.1");
}

#[test]
fn finds_the_mismatches_that_the_original_finds() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/trace-mismatch.json")) {
        let mut body = trace(input["trace"].as_str().unwrap());
        let changes = input["changes"].as_object().into_iter().flatten();
        for (name, value) in changes {
            body[name] = value.clone();
        }
        let upload: TraceUpload = parse(body.to_string().as_bytes()).unwrap();
        let score: TracedScore = serde_json::from_value(input["score"].clone()).unwrap();
        let path_hash = input["path_hash"].as_str().unwrap_or(&upload.chart.md5);
        let mismatch = find_mismatch(&upload, path_hash, &score);
        let found = mismatch.map(|mismatch| json!({ "field": mismatch.field, "reason": mismatch.reason }));
        assert_eq!(json!(found), output, "{input}");
    }
}

/// Whoever sends such a trace only harms themselves: it is stored, and marked once somebody wants to read it.
#[test]
fn survives_a_trace_that_cannot_be_analyzed() {
    let trace = |change: &dyn Fn(&mut Trace)| {
        let mut trace = parse::<TraceUpload>(trace("normal").to_string().as_bytes()).unwrap().into_trace();
        change(&mut trace);
        summarize(&trace, "", None, None).map(|(_, text)| text.len())
    };
    assert!(trace(&|_| ()).is_ok_and(|size| size < 20_000));
    // This is refused before, but a stored trace is not checked again.
    let refused = trace(&|trace| trace.gauge.interval_ms = 0);
    assert!(matches!(refused, Err(Failure::Broken(_))), "{refused:?}");
    for (samples, reason) in [(20_000, "too large"), (20_001, "too long")] {
        let refused = trace(&|trace| {
            trace.gauge.selected = 0;
            trace.gauge.series = vec![(0..samples).map(|at| if at % 2 == 0 { 100.0 } else { 0.0 }).collect()];
        });
        assert!(refused.is_err_and(|failure| failure.to_string().contains(reason)), "{samples}");
    }
}

fn describe<T: Serialize>(document: &T) -> Value {
    json!({ "size": compress(document).unwrap().text_size, "sha256": hash(document).unwrap() })
}

#[test]
fn stores_the_text_that_the_original_stores() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/trace-text.json")) {
        let body = input["text"].as_str().unwrap_or_else(|| contract(input["file"].as_str().unwrap()));
        let stored = match input["schema"].as_str().unwrap() {
            "traceUploadSchema" => describe(&parse::<TraceUpload>(body.as_bytes()).unwrap()),
            _ => describe(&parse::<PatternUpload>(body.as_bytes()).unwrap()),
        };
        assert_eq!(stored, output, "{input}");
    }
}

/// A trace is analyzed once when it comes and maybe again from what was stored.
#[test]
fn analyzes_a_stored_trace_like_a_new_one() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/trace-summary.json")) {
        let body = trace(input.as_str().unwrap()).to_string();
        let upload: TraceUpload = parse(body.as_bytes()).unwrap();
        let (sha256, md5) = (upload.chart.sha256.clone(), upload.chart.md5.clone());
        let stored = StoredTrace::read(&compress(&upload).unwrap().data).unwrap();
        assert_eq!(stored.md5, md5);
        for trace in [stored.trace, upload.into_trace()] {
            let summary = analyze_trace(&trace, &sha256, None, None);
            let text = super::stored::to_text(&summary, usize::MAX).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), output, "{input}");
        }
    }
}

#[test]
fn finds_the_same_features_in_a_stored_layout() {
    for name in ["basic-160", "scratch-mix", "soflan-ln"] {
        let body = contract(&format!("training-chart/{name}.pattern"));
        let upload: PatternUpload = parse(body.as_bytes()).unwrap();
        let stored = read_pattern(&compress(&upload).unwrap().data).unwrap();
        assert_eq!(compute_chart_features(&stored), compute_chart_features(&upload.chart_pattern()));
    }
    assert!(read_pattern(b"not compressed").is_none());
}
