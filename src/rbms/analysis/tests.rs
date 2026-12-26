//! Compares every result with that of the original. `tools/compare/src/apps/rbms/analysis-golden.ts` tells how those were written.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    chart_features::{ChartPattern, compute_chart_features, read_chart_feature_extras},
    gauge::GreenNumber,
    local_density::{DensityContext, local_densities},
    pattern_tags::classify_pattern,
    play_metrics::{TrainingSpan, summarize_timing},
    profile_stats::{
        Cluster, CurvePoint, Monotone, benjamini_hochberg, cluster_robust_test, first_crossing, isotonic_regression, log_gamma,
        regularized_incomplete_beta, two_sided_t_p_value,
    },
    sample::{TagPlay, aggregate_tag_evidence, timing_evidence, wilson_interval},
    to_json,
    trace_analysis::{Trace, TraceNotes, TraceSummary, analyze_trace},
    training_kinds::training_kinds,
    weakness_key::WeaknessKey,
    weakness_profile::{ProfilePlay, ProfileWindow, compute_weakness_profile, measure_profile_keys},
};
use crate::golden;

const TRACE_SUMMARIES: &str = include_str!("../../../tools/compare/golden/rbms/analysis-trace-summary.json");

/// The inputs, each with the text that the original wrote for its result.
fn cases(file: &str) -> Vec<(Value, &str)> {
    const SEPARATOR: &str = ",\"output\":";
    let texts = file.lines().filter_map(|line| {
        let line = line.trim().trim_end_matches(',');
        line.strip_prefix("{\"input\":")?.rsplit_once(SEPARATOR)?.1.strip_suffix('}')
    });
    let cases: Vec<_> = golden::cases(file).into_iter().map(|(input, _)| input).zip(texts).collect();
    assert_eq!(cases.len(), golden::cases(file).len());
    cases
}

fn read<T: for<'de> Deserialize<'de>>(value: &Value) -> T {
    T::deserialize(value).unwrap()
}

/// Compares the texts letter by letter, and shows the place of the first difference.
fn assert_same_text<T: Serialize>(result: &T, expected: &str, name: &str) {
    let text = to_json(result).unwrap();
    let at = text.bytes().zip(expected.bytes()).take_while(|(left, right)| left == right).count();
    let part = |text: &str| String::from_utf8_lossy(&text.as_bytes()[at.saturating_sub(200)..text.len().min(at + 100)]).into_owned();
    assert!(
        text == expected,
        "{name} differs at {at}\n   {}\nnot {}",
        part(&text),
        part(expected)
    );
}

#[test]
fn describes_charts_like_the_original() {
    for (index, (input, output)) in cases(include_str!("../../../tools/compare/golden/rbms/analysis-chart-features.json"))
        .into_iter()
        .enumerate()
    {
        let chart: ChartPattern = read(&input);
        let pattern = chart.to_pattern();
        let name_of = |tag| serde_json::to_value(tag).unwrap().as_str().unwrap().to_owned();
        let tags = classify_pattern(&pattern).into_iter();
        let densities = local_densities(&pattern.notes).into_iter().map(|density| {
            let context = match density.context {
                DensityContext::Burst => "burst",
                DensityContext::Sustained => "sustained",
                DensityContext::Mixed => "mixed",
            };
            json!([density.nps2, density.nps8, context])
        });
        let result = json!({
            "features": compute_chart_features(&chart),
            "tags": tags.map(|tags| tags.iter().map(name_of).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>(),
            "densities": densities.collect::<Vec<_>>(),
        });
        assert_same_text(&result, output, &format!("chart {index}"));
    }
}

/// Writes every integer with a point, as in `3.0`.
fn with_points(value: &Value) -> Value {
    match value {
        Value::Number(number) => json!(number.as_f64()),
        Value::Array(values) => values.iter().map(with_points).collect(),
        Value::Object(fields) => fields.iter().map(|(name, value)| (name.clone(), with_points(value))).collect(),
        _ => value.clone(),
    }
}

#[test]
fn reads_integers_that_are_written_with_a_point() {
    for (index, (input, output)) in cases(TRACE_SUMMARIES).into_iter().enumerate() {
        let input = json!({
            "trace": with_points(&input["trace"]),
            "pattern": with_points(&input["pattern"]),
            "training": input["training"],
            "chart_sha256": input["chart_sha256"],
        });
        assert_same_text(&summarize(&input), output, &format!("run {index}"));
    }
}

#[test]
fn refuses_numbers_that_are_no_integers() {
    let (input, _) = cases(TRACE_SUMMARIES).swap_remove(0);
    for path in [
        "/play_time_ms",
        "/notes/time_us/0",
        "/notes/lane/0",
        "/gauge/interval_ms",
        "/tempo/0/t_us",
    ] {
        for refused in [json!(1.5), json!(9_007_199_254_740_992_i64), json!("1")] {
            let mut trace = input["trace"].clone();
            *trace.pointer_mut(path).unwrap() = refused;
            assert!(Trace::deserialize(&trace).is_err(), "{path}");
        }
    }
}

/// Reading all notes again for every drop takes longer than the limit.
#[test]
fn summarizes_many_drops_quickly() {
    const NOTES: usize = 80_000;
    const SAMPLES: usize = 172_800;
    const LIMIT: Duration = Duration::from_secs(20);
    let (input, _) = cases(TRACE_SUMMARIES).swap_remove(0);
    let mut trace: Trace = read(&input["trace"]);
    trace.failed_at_ms = None;
    trace.notes = TraceNotes {
        time_us: (0..NOTES).map(|at| i64::try_from(at).unwrap() * 1000).collect(),
        lane: (0..NOTES).map(|at| u8::try_from(at % 7).unwrap()).collect(),
        kind: vec![0; NOTES],
        state: vec![5; NOTES],
        err_us: vec![0; NOTES],
    };
    trace.gauge.selected = 0;
    trace.gauge.series = vec![(0..SAMPLES).map(|at| if at % 2 == 0 { 100.0 } else { 0.0 }).collect()];
    let start = Instant::now();
    let metrics = analyze_trace(&trace, "", None, None).metrics.unwrap();
    assert!(start.elapsed() < LIMIT, "it took {:?}", start.elapsed());
    assert_eq!(metrics.gauge_drop_contexts.len(), SAMPLES / 2);
    assert_eq!(metrics.gauge_drop_notes, 80_000);
}

fn summarize(input: &Value) -> TraceSummary {
    let trace: Trace = read(&input["trace"]);
    let pattern: Option<ChartPattern> = read(&input["pattern"]);
    let training: Option<Vec<TrainingSpan>> = read(&input["training"]);
    let sha256 = input["chart_sha256"].as_str().or(input["trace"]["chart"]["sha256"].as_str());
    analyze_trace(&trace, sha256.unwrap(), pattern.as_ref(), training.as_deref())
}

#[test]
fn summarizes_runs_like_the_original() {
    for (index, (input, output)) in cases(TRACE_SUMMARIES).into_iter().enumerate() {
        let summary = summarize(&input);
        assert_same_text(&summary, output, &format!("run {index}"));
        assert_eq!(
            serde_json::from_str::<TraceSummary>(output).unwrap(),
            summary,
            "run {index} is read as it was written"
        );
    }
}

/// The plays of a profile, which name the run they are of and the figures that are not its own.
fn plays_of(input: &Value, summaries: &[Value]) -> Vec<ProfilePlay> {
    let plays = input["plays"].as_array().unwrap().iter().map(|play| {
        let mut play = play.clone();
        let mut summary = summaries[usize::try_from(play["run"].as_u64().unwrap()).unwrap()].clone();
        if let Some(is_auto) = play.get("scratch_auto") {
            summary["scratch_auto"] = is_auto.clone();
        }
        for (name, figures) in play["metrics"].as_object().into_iter().flatten() {
            summary["metrics"][name] = figures.clone();
        }
        play["summary"] = summary;
        read(&play)
    });
    plays.collect()
}

#[test]
fn profiles_players_like_the_original() {
    let summaries: Vec<_> = golden::cases(TRACE_SUMMARIES).into_iter().map(|(_, output)| output).collect();
    for (index, (input, output)) in cases(include_str!("../../../tools/compare/golden/rbms/analysis-weakness-profile.json"))
        .into_iter()
        .enumerate()
    {
        let plays = plays_of(&input, &summaries);
        let window: ProfileWindow = read(&input["window"]);
        let keys: Vec<_> = input["keys"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let samples: Vec<_> = plays
            .iter()
            .filter_map(|play| {
                let metrics = play.summary.metrics.as_ref()?;
                Some(TagPlay {
                    is_scratch_auto: play.summary.scratch_auto,
                    overall: &metrics.overall,
                    by_tag: &metrics.by_tag,
                })
            })
            .collect();
        let result = json!({
            "profile": compute_weakness_profile(&plays, &window),
            "measured": measure_profile_keys(&plays, &window, &keys),
            "evidence": aggregate_tag_evidence(&samples),
        });
        assert_same_text(&result, output, &format!("profile {index}"));
    }
}

#[test]
fn reads_weakness_keys_like_the_original() {
    for (input, output) in cases(include_str!("../../../tools/compare/golden/rbms/analysis-weakness-key.json")) {
        let text = input.as_str().unwrap();
        let key: Option<WeaknessKey> = text.parse().ok();
        assert!(key.is_none_or(|key| key.to_string() == text));
        let result = key.map(|key| {
            json!({
                "kind": key.kind(),
                "tags": key.tags(),
                "arg": key.argument(),
                "is_folder_selectable": key.kind().is_folder_selectable(),
                "training_kinds": training_kinds(key),
            })
        });
        assert_same_text(&result, output, text);
    }
}

fn numbers(value: &Value) -> Vec<f64> {
    read(value)
}

/// The last digits of logarithms differ from machine to machine.
fn assert_close(result: &Value, expected: &Value, name: &str) {
    match (result, expected) {
        (Value::Number(result), Value::Number(expected)) => {
            let [result, expected] = [result, expected].map(|number| number.as_f64().unwrap());
            assert!(
                (result - expected).abs() <= 1e-12 * expected.abs(),
                "{name}: {result} is not {expected}"
            );
        }
        (Value::Array(results), Value::Array(all)) if results.len() == all.len() => {
            for (result, expected) in results.iter().zip(all) {
                assert_close(result, expected, name);
            }
        }
        (Value::Object(results), Value::Object(all)) if results.keys().eq(all.keys()) => {
            for (result, expected) in results.values().zip(all.values()) {
                assert_close(result, expected, name);
            }
        }
        _ => assert_eq!(result, expected, "{name}"),
    }
}

#[test]
fn calculates_like_the_original() {
    for (case, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/analysis-statistics.json")) {
        let input = &case["input"];
        let number = |index: usize| input[index].as_f64().unwrap();
        let direction = || match input[2].as_str() {
            Some("increasing") => Monotone::Increasing,
            _ => Monotone::Decreasing,
        };
        let result = match case["name"].as_str().unwrap() {
            "logGamma" => json!(log_gamma(number(0))),
            "regularizedIncompleteBeta" => json!(regularized_incomplete_beta(number(0), number(1), number(2))),
            "twoSidedTPValue" => json!(two_sided_t_p_value(number(0), number(1))),
            "benjaminiHochberg" => benjamini_hochberg(&numbers(&input[0]), number(1))
                .into_iter()
                .map(|correction| json!({ "passed": correction.has_passed, "threshold": correction.threshold }))
                .collect(),
            "isotonicRegression" => json!(isotonic_regression(&numbers(&input[0]), &numbers(&input[1]), direction())),
            "firstCrossingOf" => {
                let points: Vec<_> = input[0]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|point| [&point["x"], &point["y"]])
                    .collect();
                let points: Vec<_> = points
                    .into_iter()
                    .map(|point| point.map(|number| number.as_f64().unwrap()))
                    .map(|[x, y]| CurvePoint { x, y })
                    .collect();
                json!(first_crossing(&points, number(1), direction()).map(|crossing| json!({ "index": crossing.index, "x": crossing.x })))
            }
            "clusterRobustTest" => {
                let clusters: Vec<_> = input[0]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|cluster| [&cluster["value"], &cluster["weight"]])
                    .collect();
                let clusters: Vec<_> = clusters
                    .into_iter()
                    .map(|cluster| cluster.map(|number| number.as_f64().unwrap()))
                    .map(|[value, weight]| Cluster { value, weight })
                    .collect();
                let test = cluster_robust_test(&clusters);
                json!({ "estimate": test.estimate, "se": test.standard_error, "t": test.t, "df": test.df, "pValue": test.p_value })
            }
            name => panic!("{name} is not compared"),
        };
        assert_close(&result, &output, &case.to_string());
    }
}

#[test]
fn rounds_and_grades_like_the_original() {
    for (case, output) in cases(include_str!("../../../tools/compare/golden/rbms/analysis-values.json")) {
        let input = &case["input"];
        let number = |index: usize| input[index].as_f64().unwrap();
        let integer = |value: &Value| value.as_i64().unwrap();
        let result = match case["name"].as_str().unwrap() {
            "roundToDecimals" => json!(super::number::round_to_decimals(
                number(0),
                i32::try_from(integer(&input[1])).unwrap()
            )),
            "wilsonInterval" => json!(wilson_interval(number(0), number(1))),
            "timingEvidence" => json!(timing_evidence(integer(&input[0]["plays"]), integer(&input[0]["notes"]))),
            "describeGreenNumber" => json!(GreenNumber::estimate(number(0))),
            "summarizeTiming" => json!(summarize_timing(read::<Vec<i64>>(&input[0]))),
            "readChartFeatureExtras" => json!(
                read_chart_feature_extras(&input[0])
                    .map(|extras| json!({ "nps": extras.nps, "combos": extras.combos, "bpmMainBand": extras.bpm_main_band }))
            ),
            name => panic!("{name} is not compared"),
        };
        assert_same_text(&result, output, &case.to_string());
    }
}
