use std::{collections::HashMap, fmt::Debug};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use strum::IntoEnumIterator;

use super::{coach, compare, gauge_advice, judge_habit, report, score::PlayScore};
use crate::{
    golden,
    rbms::{
        ai::{ChartTags, Language, LevelProgress, LevelSummary, testing::assert_original, weakness_profile::profile_digest},
        analysis::{to_json, weakness_key::WeaknessKey, weakness_profile::WeaknessProfile},
        extract::parse,
        testing::read,
        trace::{AnalyzedPlay, RivalPlay, RivalSegment, RivalSegments, TracedPlay},
    },
};

const PROFILES: &str = include_str!("../../../../tools/compare/golden/rbms/analysis-weakness-profile.json");
const SUMMARIES: &str = include_str!("../../../../tools/compare/golden/rbms/analysis-trace-summary.json");

macro_rules! golden {
    ($name:literal) => {
        golden::cases(include_str!(concat!("../../../../tools/compare/golden/rbms/ai-", $name, ".json")))
    };
}

/// The runs and profiles that other files of the original have.
struct Known {
    summaries: Vec<Value>,
    profiles: Vec<Value>,
}

/// What a score says about a play. The original names it like this.
#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Score {
    score_id: String,
    chart_md5: Option<String>,
    played_at: i64,
    clear: i8,
    ex_score: i32,
    minbp: i32,
    gauge: i8,
    random: String,
    scratch_auto: bool,
}

impl Default for Score {
    fn default() -> Self {
        Self {
            score_id: "sc_other".to_owned(),
            chart_md5: Some("a".repeat(32)),
            played_at: 1000,
            clear: 4,
            ex_score: 500,
            minbp: 9,
            gauge: 2,
            random: "Off".to_owned(),
            scratch_auto: false,
        }
    }
}

fn convert<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

/// The same value with numbers as JavaScript writes them.
fn shown(value: &impl Serialize) -> Value {
    serde_json::from_str(&to_json(value).unwrap()).unwrap()
}

fn text(value: &Value) -> String {
    crate::javascript::json::to_string(value)
}

impl Known {
    fn read() -> Self {
        let outputs = |file: &str| golden::cases(file).into_iter().map(|(_, output)| output);
        Self {
            summaries: outputs(SUMMARIES).collect(),
            profiles: outputs(PROFILES).map(|output| output["profile"].clone()).collect(),
        }
    }

    fn play(&self, play: &Value) -> AnalyzedPlay {
        let mut summary = self.summaries[usize::try_from(play["run"].as_u64().unwrap()).unwrap()].clone();
        for change in play["changes"].as_array().into_iter().flatten() {
            let place = change[0].as_array().unwrap().iter();
            let place: Vec<_> = place.map(|name| text(name).trim_matches('"').to_owned()).collect();
            *summary.pointer_mut(&format!("/{}", place.join("/"))).unwrap() = change[1].clone();
        }
        let score: Score = play.get("score").map_or_default(convert);
        AnalyzedPlay {
            play: TracedPlay {
                trace_id: String::new(),
                score_id: score.score_id,
                chart_sha256: "d".repeat(64),
                chart_md5: score.chart_md5,
                played_at: score.played_at,
                clear: score.clear,
                ex_score: score.ex_score,
                max_ex_score: 800,
                minbp: score.minbp,
                gauge: score.gauge,
                random: score.random,
                scratch_auto: score.scratch_auto,
                judge_rate: 100,
                assist: 0,
                autoplay: false,
                auto_offset: false,
                constant: false,
                green_number: None,
                is_training: false,
            },
            summary: serde_json::from_value(summary).unwrap(),
        }
    }

    fn plays(&self, plays: &Value) -> Vec<AnalyzedPlay> {
        plays.as_array().unwrap().iter().map(|play| self.play(play)).collect()
    }

    fn profile(&self, input: &Value) -> WeaknessProfile {
        let index = input["profile"].as_u64().or_else(|| input.as_u64()).unwrap();
        let mut profile = self.profiles[usize::try_from(index).unwrap()].clone();
        for (name, part) in input["changes"].as_object().into_iter().flatten() {
            profile[name] = part.clone();
        }
        serde_json::from_value(profile).unwrap()
    }
}

/// Compares what is kept of an answer. The input is what the model wrote.
fn assert_refined<T: DeserializeOwned + Serialize + Debug>(cases: Vec<(Value, Value)>, refine: impl Fn(T, &Value) -> Option<T>) {
    for (input, output) in cases {
        let refined = refine(convert(&input["output"]), &input);
        assert_eq!(json!(refined), output, "{input}");
    }
}

fn names(value: &Value) -> std::collections::BTreeSet<String> {
    convert(value)
}

#[test]
fn asks_like_the_original() {
    for language in Language::iter() {
        assert_original::<report::Reading>(&report::feature(language), language);
        assert_original::<coach::Coaching>(&coach::feature(language), language);
        assert_original::<compare::Explanation>(&compare::feature(language), language);
        assert_original::<judge_habit::HabitReading>(&judge_habit::feature(language), language);
        assert_original::<gauge_advice::Advice>(&gauge_advice::feature(language), language);
    }
}

fn read_level(level: &Value) -> LevelProgress {
    let count = |name: &str| u32::try_from(level[name].as_u64().unwrap()).unwrap();
    LevelProgress {
        key: convert(&level["key"]),
        level: convert(&level["level"]),
        charts: count("charts"),
        played: count("played"),
        cleared: count("cleared"),
        hard_or_better: count("hard_or_better"),
        clear_rate: level["clear_rate"].as_f64().unwrap(),
    }
}

#[test]
fn reports_like_the_original() {
    let known = Known::read();
    for (input, output) in golden!("report") {
        let plays = known.plays(&input["plays"]);
        let mut made = report::Report::of(&plays, 3, 4);
        let shares = input["shares"].as_object().into_iter().flatten();
        let tags: HashMap<_, _> = shares
            .map(|(md5, shares)| {
                let tags = ChartTags {
                    shares: convert(shares),
                    is_stale: false,
                };
                (md5.clone(), tags)
            })
            .collect();
        made.preferred = report::preferences(&report::known_charts(&plays), &tags);
        let mut original = output["report"].clone();
        original["plays"]["stale"] = 3.into();
        original["plays"]["failed"] = 4.into();
        assert_eq!(shown(&made), original, "{input}");

        let levels = LevelSummary {
            levels: input["levels"].as_array().into_iter().flatten().map(read_level).collect(),
            frontier: output["frontier"].as_u64().map(|frontier| usize::try_from(frontier).unwrap()),
        };
        let profile = profile_digest(&known.profile(&input["profile"])).unwrap();
        assert_eq!(text(&made.digest(&levels, &profile)), output["digest"], "{input}");
    }
    assert_refined(golden!("report-refine"), |reading, input| {
        report::refine(reading, &report::Known::of(&input["digest"]))
    });
}

#[test]
fn coaches_like_the_original() {
    let known = Known::read();
    for (input, output) in golden!("coach") {
        let score: PlayScore = convert(&input["score"]);
        assert_eq!(shown(&coach::PlayView::from(&score)), output["play"], "{input}");
        let weaknesses: Vec<WeaknessKey> = input.get("weaknesses").map_or_default(convert);
        let analysis = coach::Analysis::of(known.play(&input["play"]), &weaknesses);
        assert_eq!(shown(&analysis), output["analysis"], "{input}");
        let digest = analysis.map(|analysis| text(&analysis.digest(&score)));
        assert_eq!(json!(digest), output["digest"], "{input}");
    }
    assert_refined(golden!("coach-refine"), |coaching, input| {
        coach::refine(coaching, &names(&input["problems"]))
    });
    let digest = json!({ "problems": [{ "segment_id": "s03" }, { "segment_id": "s01" }] });
    assert_eq!(coach::problems_of(&digest), names(&json!(["s01", "s03"])));
}

/// What a rival shows of a play.
fn share(play: AnalyzedPlay) -> RivalSegments {
    let AnalyzedPlay { play, summary } = play;
    let segments = summary.metrics.unwrap().segments.into_iter().map(|segment| RivalSegment {
        id: segment.id,
        chart_notes: segment.chart_notes,
        notes: segment.notes,
        ex_score: segment.ex_score,
        bp: segment.bp,
    });
    RivalSegments::Shown(Box::new(RivalPlay {
        score_id: play.score_id,
        played_at: play.played_at,
        ex_score: play.ex_score,
        clear: play.clear,
        random: summary.random,
        scratch_auto: summary.scratch_auto,
        lntype: summary.lntype,
        run_end: summary.run_end,
        segments: segments.collect(),
    }))
}

#[test]
fn compares_like_the_original() {
    let known = Known::read();
    for (input, output) in golden!("compare") {
        let score: PlayScore = convert(&input["score"]);
        let base = input["base"].is_object().then(|| known.play(&input["base"]));
        let rivals: Vec<compare::Rival> = input.get("rivals").map_or_default(convert);
        let public: Option<compare::PublicBest> = input.get("publicBest").map(convert);
        let is_rival = input["query"]["against"] == "rival";
        let target = if is_rival {
            match rivals.iter().find(|rival| input["query"]["rival"] == rival.login_id) {
                None => compare::Target::missing(compare::Obstacle::NotARival),
                Some(rival) => {
                    let shared = match input.get("shared") {
                        Some(play) if play.is_object() => share(known.play(play)),
                        Some(shared) if shared == "missing" => RivalSegments::Missing,
                        _ => RivalSegments::Hidden,
                    };
                    compare::Target::of_rival(rival, shared, public)
                }
            }
        } else {
            let best = input.get("best").map(|play| known.play(play));
            let target = best.and_then(|best| compare::Target::of_play("me", &best));
            target.unwrap_or_else(|| compare::Target::of_own_best("me", &score, public))
        };
        let against = if is_rival {
            compare::Opponent::Rival
        } else {
            compare::Opponent::Best
        };
        let made = compare::Comparison::of(&score, "me", base.as_ref(), against, target, rivals);
        assert_eq!(shown(&made.view), output["view"], "{input}");
        let question = made
            .question
            .map(|question| json!({ "subject": question.subject_key, "digest": text(&question.digest) }));
        assert_eq!(json!(question), output["question"], "{input}");
    }
    assert_refined(golden!("compare-refine"), |explanation, input| {
        compare::refine(explanation, &names(&input["gaps"]))
    });
}

#[tokio::test]
async fn reads_with_whom_to_compare_like_the_original() {
    for (input, output) in golden!("compare-query") {
        match parse::<compare::CompareQuery>(input.to_string().as_bytes()) {
            Ok(query) => {
                assert_eq!(json!(query.against), output["against"], "{input}");
                assert_eq!(query.rival.as_deref(), output["rival"].as_str(), "{input}");
            }
            Err(error) => {
                let answer = read(error).await;
                assert_eq!(answer.body["error"]["details"]["field"], output["field"], "{input}");
            }
        }
    }
}

#[test]
fn advises_like_the_original() {
    let known = Known::read();
    for (input, output) in golden!("gauge") {
        let level_of = |md5: &str| Ok(input["levels"][md5].as_str().map(str::to_owned));
        let usage = gauge_advice::GaugeUsage::of(&known.plays(&input["plays"]), 3, 4, level_of).unwrap();
        let mut original = output["advice"].clone();
        original["plays"]["stale"] = 3.into();
        original["plays"]["failed"] = 4.into();
        assert_eq!(shown(&usage), original, "{input}");
        let drops = gauge_advice::DropContexts::from(&known.profile(&input["profile"]));
        assert_eq!(shown(&drops), output["drops"], "{input}");
        assert_eq!(text(&usage.digest(&drops).unwrap()), output["digest"], "{input}");

        let scores = input["scores"].as_array().into_iter().flatten();
        let scores: Vec<(i8, i8)> = scores.map(|score| (convert(&score["gauge"]), convert(&score["clear"]))).collect();
        assert_eq!(shown(&gauge_advice::summarize_scores(&scores)), output["scores"], "{input}");
    }
    let known = gauge_advice::Known {
        gauges: vec!["hard", "normal", "easy"],
        options: vec!["mirror"],
    };
    assert_refined(golden!("gauge-refine"), |advice, _| gauge_advice::refine(advice, &known));
}

#[test]
fn finds_habits_like_the_original() {
    let known = Known::read();
    for (input, output) in golden!("habit") {
        let habit = judge_habit::Habit::of(&convert::<Vec<judge_habit::TimedPlay>>(&input["plays"]));
        assert_eq!(shown(&habit), output["habit"], "{input}");
        let profile = judge_habit::ProfileTiming::from(&known.profile(&input["profile"]));
        assert_eq!(shown(&profile), output["timing"], "{input}");
        assert_eq!(text(&habit.digest(&profile).unwrap()), output["digest"], "{input}");
    }
    assert_refined(golden!("habit-refine"), |reading, input| {
        let directions = [
            judge_habit::Direction::Earlier,
            judge_habit::Direction::Later,
            judge_habit::Direction::Keep,
        ];
        let direction = directions
            .into_iter()
            .find(|direction| json!(direction) == input["direction"])
            .unwrap();
        judge_habit::refine(reading, &names(&json!(["timing.offset"])), direction)
    });
}

#[test]
fn reads_the_offset_only_from_numbers() {
    let (offset, version) = (json!(-12.5), json!(4));
    assert_eq!(judge_habit::read_offset(Some(&offset), Some(&version)), (Some(-12.5), Some(4.0)));
    assert_eq!(judge_habit::read_offset(None, Some(&version)), (None, Some(4.0)));
    for wrong in [Value::Null, json!("4"), json!([])] {
        assert_eq!(judge_habit::read_offset(Some(&offset), Some(&wrong)), (None, None), "{wrong}");
        assert_eq!(judge_habit::read_offset(Some(&wrong), None), (None, None), "{wrong}");
    }
}
